//! When the window asks to be looked at (`client/src/lib/attention.ts`):
//! its title blinks, as a browser tab's does, until it is in front again.
//! Rune has no way to make the taskbar icon blink; the title is what a
//! taskbar shows beside it.

use crate::store::Attention;

/// What may make it blink. `Join`, `Leave` and `Stream` are about the
/// voice channel one is in; `Dm` is a direct message, `Poke` a poke.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Join,
    Dm,
    Poke,
    Stream,
    Leave,
}

/// Whether this event makes the window blink: only while it is not in
/// front, only for a trigger that is switched on, and never for what is
/// muted (a conversation set to notify about nothing).
pub fn should_blink(trigger: Trigger, prefs: &Attention, focused: bool, muted: bool) -> bool {
    if focused || muted {
        return false;
    }
    match trigger {
        Trigger::Join => prefs.join,
        Trigger::Dm => prefs.dm,
        Trigger::Poke => prefs.poke,
        Trigger::Stream => prefs.stream,
        Trigger::Leave => prefs.leave,
    }
}

/// The window's title: how many mentions wait, and in the other half of
/// a blink, what it says instead.
pub fn title(mentions: u32, blinking: bool, alert: &str) -> String {
    if blinking {
        format!("● {alert}")
    } else if mentions > 0 {
        format!("({mentions}) Schatter")
    } else {
        "Schatter".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_blinks_only_in_the_background_for_what_is_switched_on() {
        let d = Attention::default();
        for (trigger, on) in [
            (Trigger::Join, true),
            (Trigger::Dm, true),
            (Trigger::Poke, true),
            (Trigger::Stream, false),
            (Trigger::Leave, false),
        ] {
            assert_eq!(should_blink(trigger, &d, false, false), on, "{trigger:?}");
            // Never in front, never for what is muted.
            assert!(!should_blink(trigger, &d, true, false));
            assert!(!should_blink(trigger, &d, false, true));
        }
        let all = Attention {
            stream: true,
            leave: true,
            ..d
        };
        assert!(should_blink(Trigger::Stream, &all, false, false));
        assert!(should_blink(Trigger::Leave, &all, false, false));
    }

    #[test]
    fn the_title_is_the_web_clients_tab() {
        assert_eq!(title(0, false, "New activity"), "Schatter");
        assert_eq!(title(3, false, "New activity"), "(3) Schatter");
        assert_eq!(title(3, true, "New activity"), "● New activity");
    }
}
