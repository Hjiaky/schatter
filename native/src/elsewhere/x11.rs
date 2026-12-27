//! The keyboard of an X server, asked for one key (`QueryKeymap`): the
//! state of all its keys comes back, and the bits of this one are read. No
//! grab, so the program in front gets the key as ever.
//!
//! The key to talk is kept by what it types (`ui::settings::key_name`), so
//! the keyboard's layout says which key that is, and says so again when it
//! changes. The answer is for the layout in use: on a German one `z` is the
//! key between T and U, on an American one the first of the lowest row.

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::ConnectionExt;
use x11rb::rust_connection::RustConnection;

use super::Keyboard;

/// Num Lock, by the modifier every layout has it on.
const NUM_LOCK: u16 = 1 << 4;
/// Caps Lock's keycode (`capslock.rs`): by its place, whatever a layout
/// makes of the key.
const CAPS_LOCK: u8 = 66;

pub struct Keys {
    conn: RustConnection,
    root: u32,
    key: String,
    layout: Layout,
}

/// Whether there is an X server that answers.
pub fn there() -> bool {
    Keys::open("space").is_some_and(|mut k| k.down().is_some())
}

impl Keyboard for Keys {
    fn open(key: &str) -> Option<Self> {
        let (conn, screen) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        let layout = read(&conn)?;
        Some(Self {
            conn,
            root,
            key: key.to_owned(),
            layout,
        })
    }

    fn has(&self) -> bool {
        (0..4).any(|group| !self.layout.codes(&self.key, group, true).is_empty())
    }

    fn down(&mut self) -> Option<bool> {
        // Every client is told of a changed layout, without asking to be.
        let mut changed = false;
        while let Some(event) = self.conn.poll_for_event().ok()? {
            changed |= matches!(event, Event::MappingNotify(_));
        }
        if changed {
            self.layout = read(&self.conn)?;
        }
        // Both are asked before either is waited for: one turn.
        let keys = self.conn.query_keymap().ok()?;
        let state = self.conn.query_pointer(self.root).ok()?;
        let keys = keys.reply().ok()?.keys;
        let state = u16::from(state.reply().ok()?.mask);
        // The layout in use, of up to four, is in the two bits before the last.
        let group = usize::from(state >> 13) & 3;
        Some(
            self.layout
                .codes(&self.key, group, state & NUM_LOCK != 0)
                .into_iter()
                .any(|code| crate::capslock::down(&keys, code)),
        )
    }
}

fn read(conn: &RustConnection) -> Option<Layout> {
    let (first, last) = (conn.setup().min_keycode, conn.setup().max_keycode);
    let count = last.checked_sub(first)?.saturating_add(1);
    let reply = conn.get_keyboard_mapping(first, count).ok()?.reply().ok()?;
    Some(Layout {
        first,
        per_key: usize::from(reply.keysyms_per_keycode),
        syms: reply.keysyms,
    })
}

/// What each key types: `per_key` keysyms for each keycode from `first` on.
struct Layout {
    first: u8,
    per_key: usize,
    syms: Vec<u32>,
}

impl Layout {
    /// The keycodes of a key by its name, in the layout `group` of those
    /// switched between; those of the number pad only with Num Lock on.
    fn codes(&self, key: &str, group: usize, num_lock: bool) -> Vec<u8> {
        if key == crate::capslock::NAME {
            return vec![CAPS_LOCK];
        }
        if self.per_key == 0 {
            return Vec::new();
        }
        self.syms
            .chunks_exact(self.per_key)
            .zip(self.first..=u8::MAX)
            .filter(|(syms, _)| {
                // What it types alone: the first of the pair of its layout,
                // or of the only pair it has. (The core protocol has the
                // third and fourth layout behind the first two's further
                // levels, where it is not said which is which: there any
                // of them counts.)
                let alone = match group {
                    0 => syms.first().copied(),
                    1 => syms.get(2).copied(),
                    _ => syms
                        .get(4..)
                        .and_then(|s| s.iter().find(|s| is(**s, key)).copied()),
                };
                let alone = alone.filter(|s| *s != 0).or(syms.first().copied());
                alone.is_some_and(|s| is(s, key))
                    || (num_lock && syms.iter().any(|s| on_the_pad(*s, key)))
            })
            .map(|(_, code)| code)
            .collect()
    }
}

/// Whether a keysym is that of the key so named.
fn is(sym: u32, key: &str) -> bool {
    let named: &[u32] = match key {
        "space" => &[0x20],
        "enter" => &[0xff0d, 0xff8d],
        "backspace" => &[0xff08],
        "tab" => &[0xff09],
        "escape" => &[0xff1b],
        "delete" => &[0xffff],
        "home" => &[0xff50],
        "left" => &[0xff51],
        "up" => &[0xff52],
        "right" => &[0xff53],
        "down" => &[0xff54],
        "pageup" => &[0xff55],
        "pagedown" => &[0xff56],
        "end" => &[0xff57],
        "insert" => &[0xff63],
        "shiftleft" => &[0xffe1],
        "shiftright" => &[0xffe2],
        "controlleft" => &[0xffe3],
        "controlright" => &[0xffe4],
        "altleft" => &[0xffe9],
        // AltGr is a key of its own on most layouts.
        "altright" => &[0xffea, 0xfe03],
        "superleft" => &[0xffeb],
        "superright" => &[0xffec],
        _ => {
            if let Some(n) = key
                .strip_prefix('f')
                .and_then(|n| n.parse::<u32>().ok())
                .filter(|n| (1..=35).contains(n))
            {
                return sym == 0xffbd + n;
            }
            let mut chars = key.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else {
                return false;
            };
            return typed(sym) == Some(c);
        }
    };
    named.contains(&sym)
}

/// The character a keysym types, small; for an accent that waits for its
/// letter the accent itself (`^` and `´` on a German keyboard).
fn typed(sym: u32) -> Option<char> {
    let c = match sym {
        0xfe50 => '`',
        0xfe51 => '´',
        0xfe52 => '^',
        0xfe53 => '~',
        0xfe57 => '¨',
        0xfe58 => '°',
        0xfe5b => '¸',
        // The pad's own (`on_the_pad`), and what is no character.
        0xff00..=0xffff => return None,
        _ => xkeysym::Keysym::new(sym).key_char()?,
    };
    let mut small = c.to_lowercase();
    let first = small.next()?;
    small.next().is_none().then_some(first)
}

/// Whether a keysym is the number pad's for a digit or a sign.
fn on_the_pad(sym: u32, key: &str) -> bool {
    let c = match sym {
        0xffaa => '*',
        0xffab => '+',
        0xffac => ',',
        0xffad => '-',
        0xffae => '.',
        0xffaf => '/',
        0xffb0..=0xffb9 => char::from(b'0' + (sym - 0xffb0) as u8),
        _ => return false,
    };
    key.chars().eq([c])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A few keys as `xmodmap -pk` has them, four keysyms each: the pair
    /// of the first layout and that of the second.
    fn layout(keys: &[(u8, [u32; 4])]) -> Layout {
        let mut syms = vec![0; 248 * 4];
        for (code, of) in keys {
            let at = usize::from(code - 8) * 4;
            syms[at..at + 4].copy_from_slice(of);
        }
        Layout {
            first: 8,
            per_key: 4,
            syms,
        }
    }

    const PAIRS: &[(u8, [u32; 4])] = &[
        // By keycode, as the evdev rules lay them out: us, then de.
        (10, [0x31, 0x21, 0x31, 0x21]),         // 1 !
        (16, [0x37, 0x26, 0x37, 0x2f]),         // 7 & | 7 /
        (20, [0x2d, 0x5f, 0xdf, 0x3f]),         // - _ | ß ?
        (21, [0x3d, 0x2b, 0xfe51, 0xfe50]),     // = + | ´ `
        (29, [0x79, 0x59, 0x7a, 0x5a]),         // y | z
        (35, [0x5d, 0x7d, 0x2b, 0x2a]),         // ] | +
        (37, [0xffe3, 0, 0xffe3, 0]),           // left Ctrl
        (47, [0x3b, 0x3a, 0xf6, 0xd6]),         // ; | ö
        (49, [0x60, 0x7e, 0xfe52, 0xb0]),       // ` ~ | ^ °
        (52, [0x7a, 0x5a, 0x79, 0x59]),         // z | y
        (65, [0x20, 0, 0x20, 0]),               // space
        (74, [0xffc5, 0, 0, 0]),                // F8
        (79, [0xff95, 0xffb7, 0xff95, 0xffb7]), // 7 on the pad
        (108, [0xffea, 0, 0xfe03, 0]),          // right Alt | AltGr
    ];

    #[test]
    fn a_key_is_the_one_that_types_it_on_the_layout_in_use() {
        let keys = layout(PAIRS);
        let (us, de) = (0, 1);
        for (key, group, code) in [
            ("z", us, 52),
            ("z", de, 29),
            ("y", us, 29),
            ("y", de, 52),
            ("`", us, 49),
            ("^", de, 49),
            ("´", de, 21),
            ("ö", de, 47),
            ("ß", de, 20),
            ("+", de, 35),
            ("-", us, 20),
            ("7", us, 16),
            ("7", de, 16),
            ("space", de, 65),
            ("controlleft", de, 37),
            ("altright", us, 108),
            ("altright", de, 108),
            // One layout's worth of keysyms stands for all of them.
            ("f8", us, 74),
            ("f8", de, 74),
            ("capslock", de, 66),
        ] {
            assert_eq!(keys.codes(key, group, false), [code], "{key} in {group}");
        }
    }

    #[test]
    fn what_no_key_types_alone_is_no_key() {
        let keys = layout(PAIRS);
        for (key, group) in [
            ("`", 1),
            ("ö", 0),
            ("~", 0),
            ("^", 0),
            ("", 0),
            ("f0", 0),
            ("f99", 0),
            ("fn", 0),
            ("nonsense", 1),
        ] {
            assert!(keys.codes(key, group, true).is_empty(), "{key} in {group}");
        }
        let none = Layout {
            first: 8,
            per_key: 0,
            syms: Vec::new(),
        };
        assert!(none.codes("a", 0, false).is_empty());
    }

    #[test]
    fn the_number_pad_types_digits_only_with_num_lock() {
        let keys = layout(PAIRS);
        assert_eq!(keys.codes("7", 0, true), [16, 79]);
        assert_eq!(keys.codes("home", 0, true), [] as [u8; 0]);
    }
}
