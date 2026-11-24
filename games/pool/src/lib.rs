//! Eight-ball for two, as a Schatter game module.
//!
//! Built for `wasm32-unknown-unknown` it exports the game interface the
//! native client's host (`native/crates/game`) calls, and imports only what
//! that host gives a game: drawing, sending to the table, a log line and
//! the end. No allocator, no floats: the table is computed in integers, so
//! that every client that gets the same shots computes the same table.

// Without the standard library where it runs; with it on the machine
// that builds and tests it.
#![cfg_attr(all(target_arch = "wasm32", not(test)), no_std)]

pub mod draw;
pub mod fixed;
pub mod game;
pub mod physics;
pub mod rules;

#[cfg(all(target_arch = "wasm32", not(test)))]
mod abi {
    use core::cell::UnsafeCell;
    use core::mem::MaybeUninit;

    use crate::game::{Game, Host, view};

    /// The version of the interface between a game and its host.
    const ABI: i32 = 1;
    const INBOX: usize = 4096;

    #[link(wasm_import_module = "schatter")]
    unsafe extern "C" {
        fn draw(ptr: *const u8, len: usize);
        fn send(ptr: *const u8, len: usize) -> i32;
        fn log(ptr: *const u8, len: usize);
        fn finish(ptr: *const u8, len: usize);
        fn sound(kind: i32, volume: i32);
    }

    struct Imports;

    impl Host for Imports {
        fn send(&mut self, bytes: &[u8]) -> bool {
            unsafe { send(bytes.as_ptr(), bytes.len()) == 1 }
        }
        fn draw(&mut self, shapes: &[u8]) {
            unsafe { draw(shapes.as_ptr(), shapes.len()) }
        }
        fn log(&mut self, text: &str) {
            unsafe { log(text.as_ptr(), text.len()) }
        }
        fn finish(&mut self, text: &str) {
            unsafe { finish(text.as_ptr(), text.len()) }
        }
        fn sound(&mut self, kind: i32, volume: i32) {
            unsafe { sound(kind, volume) }
        }
    }

    /// The module's state. WebAssembly here has one thread, and the host
    /// calls one export at a time. The game is made at `game_start`, so
    /// that the module carries no image of it (it would be 40 kB of data).
    struct State {
        game: UnsafeCell<MaybeUninit<Game>>,
        started: UnsafeCell<bool>,
        inbox: UnsafeCell<[u8; INBOX]>,
    }
    unsafe impl Sync for State {}

    static STATE: State = State {
        game: UnsafeCell::new(MaybeUninit::uninit()),
        started: UnsafeCell::new(false),
        inbox: UnsafeCell::new([0; INBOX]),
    };

    fn game() -> Option<&'static mut Game> {
        unsafe {
            if *STATE.started.get() {
                Some((*STATE.game.get()).assume_init_mut())
            } else {
                None
            }
        }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn game_abi() -> i32 {
        ABI
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn game_view() -> i32 {
        view()
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn game_start(seats: i32, me: i32) {
        unsafe {
            (*STATE.game.get()).write(Game::new());
            *STATE.started.get() = true;
        }
        if let Some(game) = game() {
            game.start(seats, me);
        }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn game_inbox() -> *mut u8 {
        STATE.inbox.get().cast()
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn game_message(seat: i32, len: i32) {
        let len = usize::try_from(len).unwrap_or(0).min(INBOX);
        let inbox = unsafe { &*STATE.inbox.get() };
        if let Some(game) = game() {
            game.message(seat, &inbox[..len], &mut Imports);
        }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn game_input(kind: i32, x: i32, y: i32, key: i32) {
        if let Some(game) = game() {
            game.input(kind, x, y, key, &mut Imports);
        }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn game_frame(now_ms: i64) -> i32 {
        game().map_or(0, |game| game.frame(now_ms, &mut Imports))
    }

    #[panic_handler]
    fn panic(_: &core::panic::PanicInfo) -> ! {
        core::arch::wasm32::unreachable()
    }
}

#[cfg(test)]
mod tests;
