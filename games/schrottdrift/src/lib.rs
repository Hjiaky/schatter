//! Schrottdrift: a turn-based artillery duel on floating islands of
//! scrap, for two to eight players, as a Schatter game module.
//!
//! Built for `wasm32-unknown-unknown` it exports the game interface the
//! hosts call (`native/crates/game`, `client/src/lib/game`) and imports
//! only what a host gives a game. No allocator, no floats: the arena is
//! computed in integers, so that every client that gets the same commands
//! computes the same arena.

// Without the standard library where it runs; with it on the machine
// that builds and tests it.
#![cfg_attr(all(target_arch = "wasm32", not(test)), no_std)]

pub mod arena;
pub mod data;
pub mod draw;
pub mod fixed;
pub mod game;
pub mod render;
pub mod world;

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
        fn random(ptr: *mut u8, len: usize);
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
        fn random(&mut self, out: &mut [u8]) {
            unsafe { random(out.as_mut_ptr(), out.len()) }
        }
    }

    /// The module's state. WebAssembly here has one thread, and the host
    /// calls one export at a time. The game is valid as the zeros its
    /// memory starts as, so the module carries no image of it and it is
    /// never built on the stack (it is some 400 kB).
    struct State {
        game: UnsafeCell<MaybeUninit<Game>>,
        started: UnsafeCell<bool>,
        inbox: UnsafeCell<[u8; INBOX]>,
    }
    unsafe impl Sync for State {}

    static STATE: State = State {
        game: UnsafeCell::new(MaybeUninit::zeroed()),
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
            if *STATE.started.get() {
                return;
            }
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
