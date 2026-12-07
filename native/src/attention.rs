//! When the window asks to be looked at (`attention.ts`): which events may
//! do it, whether one does, and what the title says while it does.
//!
//! The web client blinks the taskbar icon in its desktop app and the tab's
//! title in a browser. A window of this program has no way to ask the
//! desktop for the icon, so its title blinks, which a taskbar shows too.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What may make the window blink. `Join`, `Leave` and `Stream` are about
/// the voice channel one is in; `Dm` is a direct message, `Poke` a poke.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Join,
    Dm,
    Poke,
    Stream,
    Leave,
}

impl Trigger {
    /// In the order the settings list them.
    pub const ALL: [Trigger; 5] = [
        Trigger::Join,
        Trigger::Dm,
        Trigger::Poke,
        Trigger::Stream,
        Trigger::Leave,
    ];

    /// The key of the words that say it in the settings.
    pub fn words(self) -> &'static str {
        match self {
            Trigger::Join => "settings.messages.blinkJoin",
            Trigger::Dm => "settings.messages.blinkDm",
            Trigger::Poke => "settings.messages.blinkPoke",
            Trigger::Stream => "settings.messages.blinkStream",
            Trigger::Leave => "settings.messages.blinkLeave",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Trigger::Join => "join",
            Trigger::Dm => "dm",
            Trigger::Poke => "poke",
            Trigger::Stream => "stream",
            Trigger::Leave => "leave",
        }
    }
}

/// Which events blink the window. Someone coming into the call, a direct
/// message and a poke blink; the rest only if asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Attention {
    pub join: bool,
    pub dm: bool,
    pub poke: bool,
    pub stream: bool,
    pub leave: bool,
}

impl Default for Attention {
    fn default() -> Self {
        Self {
            join: true,
            dm: true,
            poke: true,
            stream: false,
            leave: false,
        }
    }
}

impl<'de> Deserialize<'de> for Attention {
    /// The choices as stored, whatever was stored: a switch that is not a
    /// boolean is its default, and so is everything that is not a set of
    /// switches.
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Self::from_value(&Value::deserialize(d)?))
    }
}

impl Attention {
    pub fn from_value(stored: &Value) -> Self {
        let mut prefs = Self::default();
        if let Value::Object(given) = stored {
            for t in Trigger::ALL {
                if let Some(Value::Bool(on)) = given.get(t.name()) {
                    *prefs.switch_mut(t) = *on;
                }
            }
        }
        prefs
    }

    pub fn get(&self, t: Trigger) -> bool {
        match t {
            Trigger::Join => self.join,
            Trigger::Dm => self.dm,
            Trigger::Poke => self.poke,
            Trigger::Stream => self.stream,
            Trigger::Leave => self.leave,
        }
    }

    pub fn switch_mut(&mut self, t: Trigger) -> &mut bool {
        match t {
            Trigger::Join => &mut self.join,
            Trigger::Dm => &mut self.dm,
            Trigger::Poke => &mut self.poke,
            Trigger::Stream => &mut self.stream,
            Trigger::Leave => &mut self.leave,
        }
    }

    /// Whether this event makes the window blink: only while it is not in
    /// front, only for a trigger that is switched on, and never for what is
    /// muted (a conversation set to notify about nothing).
    pub fn should_blink(&self, t: Trigger, focused: bool, muted: bool) -> bool {
        !(focused || muted) && self.get(t)
    }
}

/// How long the title stays in each of its two looks while it blinks.
pub const BLINK: Duration = Duration::from_millis(1000);

/// The window's title: how many mentions wait, and in the other half of a
/// blink, what it says instead.
pub fn title(mentions: usize, blinking: bool, alert: &str) -> String {
    if blinking {
        format!("● {alert}")
    } else if mentions > 0 {
        format!("({mentions}) Schatter")
    } else {
        "Schatter".to_owned()
    }
}

/// Whether a blink that began `since` ago is in its alert half: it begins
/// there, and the two halves take turns.
pub fn alert_half(since: Duration) -> bool {
    (since.as_millis() / BLINK.as_millis()).is_multiple_of(2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_defaults_are_the_web_clients() {
        let d = Attention::default();
        let on: Vec<_> = Trigger::ALL.into_iter().filter(|t| d.get(*t)).collect();
        assert_eq!(on, [Trigger::Join, Trigger::Dm, Trigger::Poke]);
    }

    #[test]
    fn what_is_stored_is_read_as_far_as_it_is_switches() {
        for odd in [
            json!(null),
            json!("on"),
            json!(3),
            json!(true),
            json!([]),
            json!([true]),
        ] {
            assert_eq!(Attention::from_value(&odd), Attention::default(), "{odd}");
        }
        let read = Attention::from_value(
            &json!({"join": false, "leave": true, "stream": "yes", "dm": 0, "nope": true}),
        );
        assert_eq!(
            read,
            Attention {
                join: false,
                dm: true,
                poke: true,
                stream: false,
                leave: true
            }
        );
        // Through the file's own reading too.
        let from_file: Attention = serde_json::from_str(r#"{"poke": false, "join": 7}"#).unwrap();
        assert!(from_file.join && !from_file.poke);
        let to_file = serde_json::to_string(&read).unwrap();
        assert_eq!(serde_json::from_str::<Attention>(&to_file).unwrap(), read);
    }

    #[test]
    fn it_blinks_only_behind_and_only_for_what_is_on() {
        let all = Attention {
            stream: true,
            leave: true,
            ..Attention::default()
        };
        let none = Attention {
            join: false,
            dm: false,
            poke: false,
            ..Attention::default()
        };
        for t in Trigger::ALL {
            assert!(!all.should_blink(t, true, false), "{t:?} in front");
            assert!(all.should_blink(t, false, false), "{t:?} on");
            assert!(!all.should_blink(t, false, true), "{t:?} muted");
            assert!(!none.should_blink(t, false, false), "{t:?} off");
        }
        let d = Attention::default();
        let blinks: Vec<_> = Trigger::ALL
            .into_iter()
            .filter(|t| d.should_blink(*t, false, false))
            .collect();
        assert_eq!(blinks, [Trigger::Join, Trigger::Dm, Trigger::Poke]);
    }

    #[test]
    fn the_title_says_mentions_and_in_the_other_half_the_alert() {
        assert_eq!(title(0, false, "New activity"), "Schatter");
        assert_eq!(title(3, false, "New activity"), "(3) Schatter");
        assert_eq!(title(3, true, "New activity"), "● New activity");
        // It begins with the alert and the halves take turns.
        let half = |ms| alert_half(Duration::from_millis(ms));
        assert!(half(0) && half(999) && !half(1000) && !half(1999) && half(2000));
    }
}
