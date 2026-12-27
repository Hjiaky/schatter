//! The keyboard on Windows, asked for one key (`GetAsyncKeyState`). No
//! hook and no hot key: the program in front gets the key as ever.
//!
//! What cannot be asked is a key let go, by Windows' own rule: on a locked
//! screen, and while a program with more rights than this one is in front
//! (a game started as an administrator), the answer is that nothing is
//! down.

use super::Keyboard;

type Hkl = isize;

#[link(name = "user32")]
unsafe extern "system" {
    fn GetAsyncKeyState(key: i32) -> i16;
    fn GetForegroundWindow() -> isize;
    fn GetWindowThreadProcessId(window: isize, process: *mut u32) -> u32;
    fn GetKeyboardLayout(thread: u32) -> Hkl;
    fn MapVirtualKeyExW(code: u32, how: u32, layout: Hkl) -> u32;
}

/// `MAPVK_VK_TO_CHAR`: what a key types alone, its letters in capitals; the
/// highest bit marks an accent that waits for its letter.
const TO_CHAR: u32 = 2;

pub struct Keys {
    key: String,
    layout: Hkl,
    codes: Vec<i32>,
}

/// The layout the keys are typed with just now: the one of the program in
/// front, which may be another than this one's.
fn layout() -> Hkl {
    // SAFETY: plain calls that read; a window that is gone meanwhile is
    // thread 0, whose layout is this thread's.
    unsafe {
        GetKeyboardLayout(GetWindowThreadProcessId(
            GetForegroundWindow(),
            std::ptr::null_mut(),
        ))
    }
}

impl Keyboard for Keys {
    fn open(key: &str) -> Option<Self> {
        let layout = layout();
        Some(Self {
            key: key.to_owned(),
            layout,
            codes: codes_in(key, layout),
        })
    }

    fn has(&self) -> bool {
        !self.codes.is_empty()
    }

    fn down(&mut self) -> Option<bool> {
        let layout = layout();
        if layout != self.layout {
            self.layout = layout;
            self.codes = codes_in(&self.key, layout);
        }
        Some(self.codes.iter().any(|code| {
            // SAFETY: a plain call that reads the keyboard's state.
            let state = unsafe { GetAsyncKeyState(*code) };
            (state as u16) & 0x8000 != 0
        }))
    }
}

fn codes_in(key: &str, layout: Hkl) -> Vec<i32> {
    // SAFETY: a plain call that reads a table; a layout that is gone
    // answers 0.
    codes(key, |code| unsafe {
        MapVirtualKeyExW(code, TO_CHAR, layout)
    })
}

/// The virtual keys of a key by its name, on a layout where `types` says
/// what each types.
fn codes(key: &str, types: impl Fn(u32) -> u32) -> Vec<i32> {
    let one = match key {
        "space" => 0x20,
        "enter" => 0x0d,
        "backspace" => 0x08,
        "tab" => 0x09,
        "escape" => 0x1b,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "end" => 0x23,
        "home" => 0x24,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "insert" => 0x2d,
        "delete" => 0x2e,
        "capslock" => 0x14,
        "shiftleft" => 0xa0,
        "shiftright" => 0xa1,
        "controlleft" => 0xa2,
        "controlright" => 0xa3,
        "altleft" => 0xa4,
        "altright" => 0xa5,
        "superleft" => 0x5b,
        "superright" => 0x5c,
        _ => {
            if let Some(n) = key
                .strip_prefix('f')
                .and_then(|n| n.parse::<i32>().ok())
                .filter(|n| (1..=24).contains(n))
            {
                return vec![0x6f + n];
            }
            let mut chars = key.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else {
                return Vec::new();
            };
            // From the first key that types to the last: the letters and
            // digits, the number pad, the signs of a layout.
            return (0x30..=0xfe_u32)
                .filter(|code| {
                    char::from_u32(types(*code) & 0x7fff_ffff)
                        .is_some_and(|t| t != '\0' && t.to_lowercase().eq([c]))
                })
                .map(|code| code as i32)
                .collect();
        }
    };
    vec![one]
}

#[cfg(test)]
mod tests {
    use super::codes;

    const DEAD: u32 = 0x8000_0000;

    /// What `MapVirtualKeyExW` answers on an American keyboard, as far as
    /// the test goes, and on a German one.
    fn us(code: u32) -> u32 {
        match code {
            0x30..=0x39 | 0x41..=0x5a => code,
            0x60..=0x69 => code - 0x30,
            0x6b => '+' as u32,
            0xba => ';' as u32,
            0xbb => '=' as u32,
            0xbd => '-' as u32,
            0xc0 => '`' as u32,
            0xdc => '\\' as u32,
            _ => 0,
        }
    }

    fn de(code: u32) -> u32 {
        match code {
            0xba => 'Ü' as u32,
            0xbb => '+' as u32,
            0xc0 => 'Ö' as u32,
            0xdb => 'ß' as u32,
            0xdc => '^' as u32 | DEAD,
            0xdd => '´' as u32 | DEAD,
            0xbd | 0x30..=0x69 | 0x6b => us(code),
            _ => 0,
        }
    }

    #[test]
    fn a_key_is_the_one_that_types_it_on_the_layout_in_use() {
        assert_eq!(codes("`", us), [0xc0]);
        assert_eq!(codes("^", de), [0xdc]);
        assert_eq!(codes("ö", de), [0xc0]);
        assert_eq!(codes("ß", de), [0xdb]);
        assert_eq!(codes("ü", de), [0xba]);
        // The letters' numbers move with the layout: Windows' own doing.
        assert_eq!(codes("z", us), [0x5a]);
        assert_eq!(codes("z", de), [0x5a]);
        // The number pad has its own keys for the same characters.
        assert_eq!(codes("7", us), [0x37, 0x67]);
        assert_eq!(codes("+", de), [0x6b, 0xbb]);
        for none in ["`", "", "nonsense", "f0", "f25"] {
            assert!(codes(none, de).is_empty(), "{none}");
        }
        assert_eq!(codes("f8", de), [0x77]);
        assert_eq!(codes("controlleft", de), [0xa2]);
        assert_eq!(codes("capslock", us), [0x14]);
    }

    /// Windows' own tables (Wine has them too): the letters are where the
    /// numbers say, on whatever layout this machine has.
    #[test]
    fn the_system_names_its_keys() {
        use super::*;
        let keys = Keys::open("a").unwrap();
        assert_eq!(keys.codes, [0x41]);
        assert!(Keys::open("a").unwrap().down().is_some());
        assert!(!Keys::open("€€").unwrap().has());
    }

    /// A key that no program uses, pressed as if on the keyboard: it is seen
    /// down and up, and a key beside it is not.
    #[test]
    #[ignore = "presses a key: a desktop of its own, or Wine (windows.sh)"]
    fn a_key_pressed_is_seen_down() {
        use super::*;
        #[link(name = "user32")]
        unsafe extern "system" {
            fn keybd_event(key: u8, scan: u8, flags: u32, extra: usize);
        }
        const UP: u32 = 2;
        let press = |flags| {
            // SAFETY: a plain call that puts one key event into the queue.
            unsafe { keybd_event(0x87, 0, flags, 0) };
            std::thread::sleep(std::time::Duration::from_millis(200));
        };
        let mut f24 = Keys::open("f24").unwrap();
        let mut f23 = Keys::open("f23").unwrap();
        assert_eq!(f24.down(), Some(false));
        press(0);
        let seen = (f24.down(), f23.down());
        press(UP);
        assert_eq!(seen, (Some(true), Some(false)));
        assert_eq!(f24.down(), Some(false));
    }
}
