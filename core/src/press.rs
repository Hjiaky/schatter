//! Presses: someone pressed a button, or chose an option, of a bot's panel
//! (feature `press`; `docs/design/bots-proposal.md` §13).
//!
//! **Pressing**, for a client: [`crate::Handle::press`] signs a press of a
//! button (or of an option of a choice, by the option's id) of a message
//! and sends it; the server answers with
//! [`crate::wire::Frame::PressSent`], whose `to` is how many connections
//! of the bot took it (0: it is not connected), or with an `error` that
//! refers to the press's id.
//!
//! **Being pressed**, for a bot: a [`crate::Session`] passes on a
//! [`crate::wire::Frame::Press`] only when the presser's signature holds
//! over exactly the channel, message, button, id and time named (so a
//! server cannot press in anyone's name, nor turn one press into another),
//! when it is of now ([`fresh`]), and the first time it sees it (by
//! presser and id; [`Seen`]). Whether the message is the bot's own and its
//! panel holds that button is asked of what the bot knows:
//! [`crate::State::press`], or [`target`] for a bot that keeps its
//! messages elsewhere. A press that passes both is someone's, for this
//! bot, of now. What the bot then does is its own: it answers by an edit
//! or a message, signed as ever, and it decides who may press what (the
//! press names who pressed).
//!
//! A server may still withhold a press, or hand on one again within its
//! time to another session of the same bot; a bot that must act once for
//! good keeps a [`Seen`] across sessions.

use std::collections::HashMap;

use schatter_proto::PRESS_SLACK_MS;

use crate::panel::{Block, Button, Choosable, Panel};

/// What a press pressed, in the panel it was for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pressed {
    /// A button.
    Button(Button),
    /// An option of a choice: the choice's id and the option chosen.
    Option { choice: String, option: Choosable },
}

impl Pressed {
    /// The id that was pressed: the button's, or the option's.
    pub fn id(&self) -> &str {
        match self {
            Pressed::Button(b) => &b.id,
            Pressed::Option { option, .. } => &option.id,
        }
    }
}

/// What `button` names in `panel`: a button, or an option of a choice. A
/// choice's own id names nothing that can be pressed.
pub fn target(panel: &Panel, button: &str) -> Option<Pressed> {
    panel.blocks.iter().find_map(|block| match block {
        Block::Buttons(items) => items
            .iter()
            .find(|b| b.id == button)
            .map(|b| Pressed::Button(b.clone())),
        Block::Choice(choice) => {
            choice
                .options
                .iter()
                .find(|o| o.id == button)
                .map(|o| Pressed::Option {
                    choice: choice.id.clone(),
                    option: o.clone(),
                })
        }
        _ => None,
    })
}

/// Whether a press made at `ts` (the presser's clock) is of now by
/// `now_ms`: within [`PRESS_SLACK_MS`] either way, as the server holds it.
pub fn fresh(ts: i64, now_ms: i64) -> bool {
    ts.abs_diff(now_ms) <= PRESS_SLACK_MS.unsigned_abs()
}

/// The presses taken, by presser and id, for as long as [`fresh`] could
/// still let a server hand one in again: at most [`Seen::MOST`]; past that
/// the one remembered for the least time is forgotten first.
#[derive(Debug, Default, Clone)]
pub struct Seen {
    /// (presser, id) → when it can no longer be fresh (unix ms).
    ends: HashMap<(String, String), i64>,
}

impl Seen {
    pub const MOST: usize = 4096;
    /// The longest presser or id remembered: a key is 64 bytes, an id 40.
    pub const MAX_ID: usize = 64;

    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the press `id` by `from`, made at `ts`, is taken for the
    /// first time; it is remembered either way. One of another time, or
    /// with a presser or id longer than [`Seen::MAX_ID`], is never taken.
    pub fn first(&mut self, from: &str, id: &str, ts: i64, now_ms: i64) -> bool {
        if from.len() > Self::MAX_ID || id.len() > Self::MAX_ID || !fresh(ts, now_ms) {
            return false;
        }
        self.ends.retain(|_, end| *end >= now_ms);
        let key = (from.to_owned(), id.to_owned());
        if self.ends.contains_key(&key) {
            return false;
        }
        if self.ends.len() >= Self::MOST
            && let Some(soonest) = self
                .ends
                .iter()
                .min_by_key(|(_, end)| **end)
                .map(|(k, _)| k.clone())
        {
            self.ends.remove(&soonest);
        }
        let end = ts.saturating_add(PRESS_SLACK_MS).max(now_ms);
        self.ends.insert(key, end);
        true
    }

    pub fn len(&self) -> usize {
        self.ends.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::Status;

    #[test]
    fn buttons_and_options_are_pressed_and_choices_are_not() {
        let panel = Panel::new()
            .status(Status::Idle, "Ready")
            .buttons([
                Button::new("again", "Again"),
                Button::danger("stop", "Stop"),
            ])
            .choice("size", "Size", [("small", "Small"), ("large", "Large")]);
        assert_eq!(
            target(&panel, "stop"),
            Some(Pressed::Button(Button::danger("stop", "Stop")))
        );
        let Some(Pressed::Option { choice, option }) = target(&panel, "large") else {
            panic!("an option");
        };
        assert_eq!((choice.as_str(), option.id.as_str()), ("size", "large"));
        assert_eq!(target(&panel, "size"), None);
        assert_eq!(target(&panel, "Ready"), None);
        assert_eq!(target(&panel, ""), None);
    }

    #[test]
    fn a_press_is_taken_once_while_it_is_fresh_and_no_more_than_so_many_are_kept() {
        let now = 1_000_000_000;
        let mut seen = Seen::new();
        assert!(seen.first("a", "p1", now, now));
        assert!(!seen.first("a", "p1", now, now));
        assert!(seen.first("b", "p1", now, now));
        assert!(!seen.first("a", "p2", now - PRESS_SLACK_MS - 1, now));
        assert!(!seen.first("a", "p2", now + PRESS_SLACK_MS + 1, now));
        assert!(!seen.first(&"a".repeat(65), "p3", now, now));
        // Once it could be fresh no more, it is forgotten.
        let later = now + 2 * PRESS_SLACK_MS;
        assert!(seen.first("c", "p1", later, later));
        assert_eq!(seen.len(), 1);
        for n in 0..Seen::MOST + 100 {
            seen.first("d", &format!("{n}"), later, later);
        }
        assert_eq!(seen.len(), Seen::MOST);
    }
}
