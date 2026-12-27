//! Whether Caps Lock is held down, for it to be the key to talk.
//!
//! The window is told of Caps Lock by no event (Rune has no key for it and
//! offers modifiers alone only as `Key::Modifier`), so where the system can
//! be asked, it is asked: the state of the keyboard on X11
//! (`QueryKeymap`), `GetAsyncKeyState` on Windows. Under Wayland no
//! program can ask what a key is doing, only be told by the compositor
//! what it chooses to, and Caps Lock is not among that: there it is no key
//! to talk, and the settings say so. The state is only looked at while the
//! window is in front (`ui.rs`, `poll`); while another program is, it is
//! `elsewhere.rs` that looks, for this key as for every other.

/// The name Caps Lock goes by in `prefs.ptt_key`.
pub const NAME: &str = "capslock";

/// Whether the system can be asked about Caps Lock here.
pub fn available() -> bool {
    static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AVAILABLE.get_or_init(|| held().is_some())
}

/// Whether Caps Lock is down this moment (not whether it is on), or `None`
/// where that cannot be asked.
pub fn held() -> Option<bool> {
    imp::held()
}

/// Whether the key with this X11 keycode is down in what `QueryKeymap`
/// answers (one bit for each of 256 keys, eight to a byte).
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
pub fn down(keys: &[u8; 32], code: u8) -> bool {
    keys[usize::from(code / 8)] & (1 << (code % 8)) != 0
}

#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use std::cell::RefCell;
    use x11rb::protocol::xproto::ConnectionExt;
    use x11rb::rust_connection::RustConnection;

    /// Caps Lock on the keyboards X11 drives through evdev (the key's own
    /// number, 58, and the 8 that X11 adds).
    const CAPS_LOCK: u8 = 66;

    thread_local! {
        /// The connection, kept for the next look; gone where it failed.
        static CONNECTION: RefCell<Option<RustConnection>> = const { RefCell::new(None) };
    }

    pub fn held() -> Option<bool> {
        // A Wayland session is no place to ask: XWayland knows only of the
        // keys pressed while one of its own windows has the keys.
        if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty()) {
            return None;
        }
        CONNECTION.with_borrow_mut(|slot| {
            if slot.is_none() {
                *slot = x11rb::connect(None).ok().map(|(conn, _)| conn);
            }
            let answer = slot.as_ref()?.query_keymap().ok()?.reply().ok();
            match answer {
                Some(reply) => Some(super::down(&reply.keys, CAPS_LOCK)),
                None => {
                    *slot = None;
                    None
                }
            }
        })
    }
}

#[cfg(windows)]
mod imp {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetAsyncKeyState(key: i32) -> i16;
    }

    /// `VK_CAPITAL`.
    const CAPS_LOCK: i32 = 0x14;

    pub fn held() -> Option<bool> {
        // SAFETY: a plain call that reads the keyboard's state.
        let state = unsafe { GetAsyncKeyState(CAPS_LOCK) };
        Some((state as u16) & 0x8000 != 0)
    }
}

#[cfg(not(any(windows, all(unix, not(target_os = "macos")))))]
mod imp {
    pub fn held() -> Option<bool> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::down;

    #[test]
    fn a_key_is_down_by_its_bit_in_the_keymap() {
        let mut keys = [0u8; 32];
        assert!(!down(&keys, 66));
        // Keycode 66: the third bit of the ninth byte.
        keys[8] = 0b100;
        assert!(down(&keys, 66));
        assert!(!down(&keys, 65));
        assert!(!down(&keys, 67));
        // The ends of the map are inside it.
        keys[31] = 0x80;
        assert!(down(&keys, 255));
        assert!(!down(&keys, 0));
    }
}
