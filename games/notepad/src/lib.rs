//! A notepad, as a Schatter app module: one page of plain text for one
//! person, kept on their machine.
//!
//! Built for `wasm32-unknown-unknown` it exports the interface the native
//! client's host (`native/crates/game`) calls, and imports `draw`, `load`
//! and `save`, nothing else. It sends nothing to a table and takes one
//! seat. No allocator, no floats.
//!
//! - `text`: the page (bytes of UTF-8, the caret, the rows) and what is
//!   done to it.
//! - `app`: input, the clock, saving and the frame.
//! - `draw`: the encoding of the shapes.

// Without the standard library where it runs; with it on the machine
// that builds and tests it.
#![cfg_attr(all(target_arch = "wasm32", not(test)), no_std)]

pub mod app;
pub mod draw;
pub mod text;

/// What `game_frame` answers: call again soon (the caret blinks by the
/// clock it is given).
pub const FRAME_AGAIN: i32 = 1;

/// What the module says about itself (`docs/design/apps-proposal.md`
/// §4.3): a custom section the host reads without running anything.
#[cfg(target_arch = "wasm32")]
#[unsafe(link_section = "schatter-app")]
#[used]
pub static ABOUT: [u8; ABOUT_JSON.len()] = ABOUT_JSON;

/// The section's JSON, exactly.
pub const ABOUT_JSON: [u8; 86] =
    *br#"{"v":1,"name":"Notepad","seats":[1,1],"about":"A page of text, kept on this machine."}"#;

#[cfg(all(target_arch = "wasm32", not(test)))]
mod abi {
    use core::cell::UnsafeCell;
    use core::mem::MaybeUninit;

    use crate::app::{App, Host, VIEW_H, VIEW_W};

    /// The version of the interface between a module and its host.
    const ABI: i32 = 1;
    const INBOX: usize = 4096;

    #[link(wasm_import_module = "schatter")]
    unsafe extern "C" {
        fn draw(ptr: *const u8, len: usize);
        fn load(ptr: *mut u8, cap: usize) -> i32;
        fn save(ptr: *const u8, len: usize) -> i32;
    }

    struct Imports;

    impl Host for Imports {
        fn draw(&mut self, shapes: &[u8]) {
            unsafe { draw(shapes.as_ptr(), shapes.len()) }
        }
        fn load(&mut self, into: &mut [u8]) -> i32 {
            unsafe { load(into.as_mut_ptr(), into.len()) }
        }
        fn save(&mut self, bytes: &[u8]) -> i32 {
            unsafe { save(bytes.as_ptr(), bytes.len()) }
        }
    }

    /// The module's state. WebAssembly here has one thread, and the host
    /// calls one export at a time. The app is made at `game_start`, so
    /// that the module carries no image of it.
    struct State {
        app: UnsafeCell<MaybeUninit<App>>,
        started: UnsafeCell<bool>,
        inbox: UnsafeCell<[u8; INBOX]>,
    }
    unsafe impl Sync for State {}

    static STATE: State = State {
        app: UnsafeCell::new(MaybeUninit::uninit()),
        started: UnsafeCell::new(false),
        inbox: UnsafeCell::new([0; INBOX]),
    };

    fn app() -> Option<&'static mut App> {
        unsafe {
            if *STATE.started.get() {
                Some((*STATE.app.get()).assume_init_mut())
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
        VIEW_W << 16 | VIEW_H
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn game_start(_seats: i32, _me: i32) {
        unsafe {
            (*STATE.app.get()).write(App::new());
            *STATE.started.get() = true;
        }
        if let Some(app) = app() {
            app.start(&mut Imports);
        }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn game_inbox() -> *mut u8 {
        STATE.inbox.get().cast()
    }

    /// A notepad sends nothing to a table and hears nothing from one.
    #[unsafe(no_mangle)]
    pub extern "C" fn game_message(_seat: i32, _len: i32) {}

    #[unsafe(no_mangle)]
    pub extern "C" fn game_input(kind: i32, x: i32, y: i32, key: i32) {
        if let Some(app) = app() {
            app.input(kind, x, y, key);
        }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn game_frame(now_ms: i64) -> i32 {
        app().map_or(0, |app| app.frame(now_ms, &mut Imports))
    }

    #[panic_handler]
    fn panic(_: &core::panic::PanicInfo) -> ! {
        core::arch::wasm32::unreachable()
    }
}

#[cfg(test)]
mod tests;
