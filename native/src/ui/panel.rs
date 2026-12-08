//! What a bot shows beyond text, under its message, and pressing it
//! (`docs/design/bots-proposal.md` §4, §12, §13; the web client's
//! `client/src/components/Panel.svelte`). The window draws, the bot names:
//! fields are a well, a status one line with its state, buttons are at the
//! small height, a choice is this window's `.select`. Every label and value
//! is plain text, set as it is: never read for markup, links or mentions,
//! and with no colour or size of its own. A bot's button is never in the
//! accent at rest: the accent says "yours", and marks only the button (or
//! the option) one pressed oneself, while it waits for its answer.
//!
//! The panel is the core's ([`schatter_core::State::panel`]): only of a
//! signed message whose author is marked a bot now, and only one that keeps
//! every bound, so it is drawn as it comes, in a few elements, and starts
//! no thread, queue or picture.
//!
//! Without [`Pressing`] (a server without `press`, one's own message, one
//! on its way out) buttons and choices are drawn and cannot be pressed:
//! disabled, saying so when pointed at, taking no focus. With it, one press
//! at a time for a panel: the one pressed takes the accent and a still dot
//! that says it waits, the others wait with it. What is waiting, and how a
//! press ended, is kept in [`Presses`], within bounds of its own.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use rune::{Cursor, El, col, el, row, text};
use schatter_core::panel::{Block, Button, Choice, Field, Panel, Progress, Status};

use super::Client;
use super::i18n::t;
use super::icons::icon;
use super::parts;
use super::theme::*;

/// What a press on a panel asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    /// A button, or an option of a choice, by its id: pressed.
    Press(String),
    /// The list of a choice: opened, hung from its `.select` in the panel
    /// drawn at `place` (see [`panel`]).
    Open { choice: String, place: String },
}

/// What a press does: the message, and what was asked for.
pub type Press = fn(&mut Client, &str, Act);

/// A panel that can be pressed: what a press does, and the button or
/// option of one's own press that waits for its answer, if one does.
#[derive(Clone, Copy)]
pub struct Pressing<'a> {
    pub press: Press,
    pub waiting: Option<&'a str>,
}

/// The panel of message `id`, drawn under its text, its elements keyed by
/// `place` (the message's id in the list; another where the same message
/// is drawn twice, kept at the top); `said`, how the last
/// press of it ended without an answer; `now`, the second its progress
/// shows ([`Progress::at_time`] by the window's clock, [`shown_at`]).
pub fn panel(
    id: &str,
    place: &str,
    p: &Panel,
    pressing: Option<Pressing<'_>>,
    said: Option<&str>,
    now: Option<u32>,
    th: &Theme,
) -> El {
    let mut out = col().key(format!("chat-panel-{place}")).w_full().min_w(0.0);
    if let Some(said) = said {
        out = out.child(
            row()
                .key(format!("chat-panel-{place}-said"))
                .role("status")
                .center_y()
                .gap(S2)
                .min_h(H_CHIP)
                .child(icon("warning", 14.0, th.text_2))
                .child(parts::small(said.to_owned(), th.text_2).wrap().shrink()),
        );
    }
    for (at, block) in p.blocks.iter().enumerate() {
        let key = format!("chat-panel-{place}-{at}");
        out = out.child(match block {
            Block::Fields(rows) => well(key, rows, th),
            Block::Status { state, text } => status(key, *state, text, th),
            Block::Buttons(items) => buttons(key, id, place, items, pressing, th),
            Block::Choice(choice) => menu(key, id, place, choice, pressing, th),
            Block::Progress(progress) => bar(key, progress, now, th),
        });
    }
    out
}

/// Lines of label and value, in a well a tone under the page.
fn well(key: String, rows: &[Field], th: &Theme) -> El {
    let mut well = col()
        .key(key)
        .gap(S1)
        .w_full()
        .max_w(320.0)
        .my(S2)
        .py(S2)
        .px(S3)
        .radius(RADIUS_S)
        .fill(th.surface_rail)
        .border(1.0, th.ring);
    for row_of in rows {
        well = well.child(
            row()
                .w_full()
                .gap(S4)
                .justify_between()
                .child(parts::small(row_of.label.clone(), th.text_3).nowrap())
                .child(
                    parts::small(row_of.value.clone(), th.text)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        );
    }
    well
}

/// How something stands: a lamp, and the bot's line. The state is said in
/// words to a screen reader and when the lamp is pointed at.
fn status(key: String, state: Status, said: &str, th: &Theme) -> El {
    let lamp = el().size(8.0, 8.0).radius(4.0);
    let lamp = match state {
        Status::Idle => lamp.fill(th.text_3),
        // At work: a ring, still (a panel asks for no frame of its own).
        Status::Busy => lamp.border(1.5, th.text_2),
        Status::Done => lamp.fill(th.accent),
        Status::Failed => lamp.fill(th.danger),
    };
    row()
        .key(key)
        .center_y()
        .gap(S2)
        .min_h(H_CHIP)
        .label(format!("{}: {said}", state_word(state)))
        .child(lamp.help(state_word(state)))
        .child(parts::small(said.to_owned(), th.text_2).wrap().shrink())
}

/// The words for a state, from the web client's locales.
pub fn state_word(state: Status) -> String {
    t(match state {
        Status::Idle => "chat.panel.state.idle",
        Status::Busy => "chat.panel.state.busy",
        Status::Done => "chat.panel.state.done",
        Status::Failed => "chat.panel.state.failed",
    })
}

/// The second the progress of `p` shows at `now_ms`, if it has one.
pub fn shown_at(p: &Panel, now_ms: i64) -> Option<u32> {
    p.progress_block().map(|b| b.at_time(now_ms))
}

/// Whether the progress of `p` still moves at `now_ms`, and so wants the
/// window's clock to draw it again each second.
pub fn moving(p: &Panel, now_ms: i64) -> bool {
    p.progress_block().is_some_and(|b| b.moving(now_ms))
}

/// Seconds as the web client writes them: `m:ss`, or `h:mm:ss` where the
/// longest time shown is an hour or more.
pub fn clock(seconds: u32, longest: u32) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if longest >= 3600 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{}:{s:02}", seconds / 60)
    }
}

/// How far along something is: a thin track, its fill and the two times,
/// in the tone of secondary text, never the accent (which would say
/// "yours"). Held to `at`..`of` whatever second it is given.
fn bar(key: String, p: &Progress, now: Option<u32>, th: &Theme) -> El {
    const WIDTH: f32 = 300.0;
    let of = p.of.max(1);
    let at = now.unwrap_or(p.at).clamp(p.at.min(of), of);
    let times = format!("{} / {}", clock(at, of), clock(of, of));
    let part = f64::from(at) / f64::from(of);
    // At most the track; at least nothing.
    let filled = (part * f64::from(WIDTH)).clamp(0.0, f64::from(WIDTH)) as f32;
    row()
        .key(key)
        .role("progressbar")
        .label(times.clone())
        .center_y()
        .gap(S3)
        .w_full()
        .max_w(420.0)
        .mt(S2)
        .mb(S1)
        .child(
            el().w(WIDTH)
                .shrink()
                .min_w(0.0)
                .h(4.0)
                .radius(2.0)
                .fill(th.fill_hover)
                .clip_rounded(2.0)
                .child(el().w(filled).h(4.0).radius(2.0).fill(th.text_2)),
        )
        .child(parts::small(times, th.text_2).nowrap())
}

/// The dot that says a press of one's own waits: in the accent, still (a
/// panel asks for no frame of its own).
fn waits(th: &Theme) -> El {
    el().size(6.0, 6.0).radius(3.0).fill(th.accent)
}

/// A row of buttons at the small height: a rectangle (a reaction is a
/// pill), the fill of a control, never the accent at rest.
fn buttons(
    key: String,
    id: &str,
    place: &str,
    items: &[Button],
    pressing: Option<Pressing<'_>>,
    th: &Theme,
) -> El {
    let waiting = pressing.and_then(|p| p.waiting);
    let mut out = row().key(key).flex_wrap().gap(S2).my(S2);
    for item in items {
        let mine = waiting == Some(item.id.as_str());
        // Pressable now: someone who may press, and no press waits.
        let open = pressing.is_some() && waiting.is_none();
        let colour = match (open || mine, item.danger) {
            (false, _) => th.text_3,
            (true, true) => th.danger,
            (true, false) => th.text,
        };
        let label = text(item.label.clone())
            .font(TEXT_S)
            .color(colour)
            .truncate()
            .min_w(0.0);
        let mut button = row()
            .key(format!("chat-panel-{place}-b-{}", item.id))
            .role("button")
            .center_y()
            .gap(S2)
            .h(H_SMALL)
            .shrink()
            .min_w(0.0)
            .px(S3)
            .radius(RADIUS_S)
            .fill(th.fill);
        button = if mine {
            // Pressed by oneself, like a reaction of one's own.
            button
                .fill(th.chip_on)
                .border(1.0, th.accent)
                .label(format!("{}: {}", t("chat.panel.waiting"), item.label))
                .help(t("chat.panel.waiting"))
                .child(waits(th))
        } else {
            button
        };
        button = button.child(label);
        button = match pressing {
            Some(p) if open => {
                let (message, pressed, press) = (id.to_owned(), item.id.clone(), p.press);
                button
                    .focusable(true)
                    .hover_fill(th.fill_hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut Client| press(s, &message, Act::Press(pressed.clone())))
            }
            Some(_) if mine => button,
            Some(_) => button.disabled(true),
            None => button.disabled(true).help(t("chat.panel.notYet")),
        };
        out = out.child(button);
    }
    out
}

/// The key of the `.select` of a choice, which its list hangs from.
pub fn choice_key(place: &str, choice: &str) -> String {
    format!("chat-panel-{place}-c-{choice}")
}

/// A choice: its label above this window's `.select`, which rests on an
/// empty line (nothing is chosen until it is pressed). Pressed, it opens
/// its list ([`choice_list`]); an option chosen is pressed, and stays shown
/// in the accent while it waits.
fn menu(
    key: String,
    id: &str,
    place: &str,
    choice: &Choice,
    pressing: Option<Pressing<'_>>,
    th: &Theme,
) -> El {
    let waiting = pressing.and_then(|p| p.waiting);
    let chosen = choice
        .options
        .iter()
        .find(|o| Some(o.id.as_str()) == waiting);
    let select = parts::select(
        choice_key(place, &choice.id),
        chosen.map_or("", |o| o.label.as_str()),
        th,
    );
    let select = match pressing {
        Some(p) if waiting.is_none() => {
            let (message, which, at, press) =
                (id.to_owned(), choice.id.clone(), place.to_owned(), p.press);
            select.on_press(move |s: &mut Client| {
                press(
                    s,
                    &message,
                    Act::Open {
                        choice: which.clone(),
                        place: at.clone(),
                    },
                )
            })
        }
        Some(_) if chosen.is_some() => select
            .focusable(false)
            .cursor(Cursor::Default)
            .fill(th.chip_on)
            .border(1.0, th.accent)
            .help(t("chat.panel.waiting")),
        Some(_) => select
            .focusable(false)
            .disabled(true)
            .cursor(Cursor::Default)
            .opacity(0.55),
        None => select
            .focusable(false)
            .disabled(true)
            .cursor(Cursor::Default)
            .opacity(0.55)
            .help(t("chat.panel.notYet")),
    };
    let mut label = row()
        .center_y()
        .gap(S2)
        .child(parts::small(choice.label.clone(), th.text_3).truncate());
    if chosen.is_some() {
        label = label.child(waits(th));
    }
    col()
        .key(key)
        .gap(S1)
        .w_full()
        .max_w(240.0)
        .my(S2)
        .child(label)
        .child(select)
}

/// The open list of a choice of message `id`, hung from its `.select`: to
/// be put at the root of the window, so that no list scrolling around it
/// cuts it. An option chosen is pressed; Escape or a press elsewhere
/// closes it (`close`).
pub fn choice_list(
    id: &str,
    place: &str,
    choice: &Choice,
    press: Press,
    close: fn(&mut Client),
    th: &Theme,
) -> El {
    let anchor = choice_key(place, &choice.id);
    let options = choice
        .options
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let (message, option) = (id.to_owned(), o.id.clone());
            parts::select_option(format!("{anchor}-{i}"), o.label.clone(), false, th)
                .on_press(move |s: &mut Client| press(s, &message, Act::Press(option.clone())))
        })
        .collect();
    parts::select_list(&anchor, options, th).modal(true, close)
}

/// What a panel holds, in one line for `--trace`: its blocks in order, a
/// status with its state.
pub fn summary(p: &Panel) -> String {
    p.blocks
        .iter()
        .map(|b| match b {
            Block::Fields(rows) => format!("fields={}", rows.len()),
            Block::Status { state, .. } => format!("status={}", state.as_str()),
            Block::Buttons(items) => format!("buttons={}", items.len()),
            Block::Choice(c) => format!("choice={}", c.options.len()),
            Block::Progress(p) => format!(
                "progress={}/{}{}",
                p.at,
                p.of,
                if p.since.is_some() { "+" } else { "" }
            ),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// How long a press waits for its bot before it says that no answer came.
pub const PRESS_WAIT: Duration = Duration::from_secs(15);
/// Presses waiting at once on a server (one a panel), how they ended
/// remembered, and answers kept that came before their press's id did.
pub const MAX_WAITING: usize = 16;
pub const MAX_ENDED: usize = 64;
pub const MAX_EARLY: usize = 16;

/// How a press ended without an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// No connection of the bot took it.
    Offline,
    /// Refused, not sent, or nothing came back in time.
    Silent,
}

/// What the server said of a press, by its id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// `press_sent`: handed to this many connections of the bot.
    Took(u64),
    /// An `error` that refers to it.
    Refused,
}

/// A press of one's own waiting for its bot.
#[derive(Debug, Clone)]
struct Waiting {
    /// The press's id, once the connection's thread has said it.
    id: Option<String>,
    channel: String,
    /// The button, or the option, pressed.
    button: String,
    bot: String,
    since: Instant,
}

/// The presses of one server: at most one waiting a message (a panel),
/// [`MAX_WAITING`] in all, each over by [`PRESS_WAIT`]; how the last
/// [`MAX_ENDED`] ended without an answer, each until its bot says something
/// there. Nothing a server sends adds to them: an answer for a press not
/// waiting is dropped, but for the few whose id is not known yet.
#[derive(Debug, Default)]
pub struct Presses {
    waiting: HashMap<String, Waiting>,
    ended: VecDeque<(String, String, Why)>,
    early: VecDeque<(String, Answer)>,
}

impl Presses {
    /// Takes a press of `button` of the panel of `bot`'s message `msg`:
    /// false when one waits on it already, or too many do.
    pub fn start(
        &mut self,
        channel: &str,
        msg: &str,
        button: &str,
        bot: &str,
        now: Instant,
    ) -> bool {
        if self.waiting.contains_key(msg) || self.waiting.len() >= MAX_WAITING {
            return false;
        }
        self.ended.retain(|(m, _, _)| m != msg);
        self.waiting.insert(
            msg.to_owned(),
            Waiting {
                id: None,
                channel: channel.to_owned(),
                button: button.to_owned(),
                bot: bot.to_owned(),
                since: now,
            },
        );
        true
    }

    /// The press on `msg` went out under `id`. True if that ended it (its
    /// answer came first).
    pub fn sent(&mut self, msg: &str, id: &str) -> bool {
        let Some(w) = self.waiting.get_mut(msg) else {
            return false;
        };
        if w.id.is_some() {
            return false;
        }
        w.id = Some(id.to_owned());
        match self.early.iter().position(|(e, _)| e == id) {
            Some(at) => {
                let answer = self.early.remove(at).map(|(_, a)| a);
                answer.is_some_and(|a| self.answer(id, a))
            }
            None => false,
        }
    }

    /// The press on `msg` could not go out.
    pub fn not_sent(&mut self, msg: &str) -> bool {
        self.end(msg, Some(Why::Silent))
    }

    /// The server's answer to the press `id`. True if a press ended.
    pub fn answer(&mut self, id: &str, answer: Answer) -> bool {
        let Some(msg) = self
            .waiting
            .iter()
            .find(|(_, w)| w.id.as_deref() == Some(id))
            .map(|(m, _)| m.clone())
        else {
            // Only while a press's id is still on its way: kept, a few.
            if self.waiting.values().any(|w| w.id.is_none()) && id.len() <= 64 {
                if self.early.len() >= MAX_EARLY {
                    self.early.pop_front();
                }
                self.early.push_back((id.to_owned(), answer));
            }
            return false;
        };
        match answer {
            // Taken: the bot answers by an edit or a message, or the time runs out.
            Answer::Took(n) if n > 0 => false,
            Answer::Took(_) => self.end(&msg, Some(Why::Offline)),
            Answer::Refused => self.end(&msg, Some(Why::Silent)),
        }
    }

    /// Someone other than oneself said something in `channel`: a new
    /// message by `author`, or an edit of `msg`. A press waiting there on
    /// that message, or on a panel of that author, is answered.
    pub fn said(&mut self, channel: &str, author: Option<&str>, msg: Option<&str>) -> bool {
        let answered: Vec<String> = self
            .waiting
            .iter()
            .filter(|(m, w)| {
                w.channel == channel && (Some(m.as_str()) == msg || Some(w.bot.as_str()) == author)
            })
            .map(|(m, _)| m.clone())
            .collect();
        let mut changed = false;
        for m in answered {
            changed |= self.end(&m, None);
        }
        if let Some(msg) = msg {
            let before = self.ended.len();
            self.ended.retain(|(m, _, _)| m != msg);
            changed |= self.ended.len() != before;
        }
        changed
    }

    /// Presses that waited their time: over, unanswered.
    pub fn tick(&mut self, now: Instant) -> bool {
        let over: Vec<String> = self
            .waiting
            .iter()
            .filter(|(_, w)| now.saturating_duration_since(w.since) >= PRESS_WAIT)
            .map(|(m, _)| m.clone())
            .collect();
        let mut changed = false;
        for m in over {
            changed |= self.end(&m, Some(Why::Silent));
        }
        changed
    }

    /// The button or option of the press waiting on `msg`.
    pub fn waiting_on(&self, msg: &str) -> Option<&str> {
        self.waiting.get(msg).map(|w| w.button.as_str())
    }

    /// How the last press of `msg` ended without an answer: whose panel,
    /// and why.
    pub fn ended_on(&self, msg: &str) -> Option<(&str, Why)> {
        self.ended
            .iter()
            .find(|(m, _, _)| m == msg)
            .map(|(_, bot, why)| (bot.as_str(), *why))
    }

    /// How many wait, how many ends are kept, how many early answers.
    #[cfg(test)]
    pub fn sizes(&self) -> (usize, usize, usize) {
        (self.waiting.len(), self.ended.len(), self.early.len())
    }

    fn end(&mut self, msg: &str, why: Option<Why>) -> bool {
        let Some(w) = self.waiting.remove(msg) else {
            return false;
        };
        self.ended.retain(|(m, _, _)| m != msg);
        if let Some(why) = why {
            if self.ended.len() >= MAX_ENDED {
                self.ended.pop_front();
            }
            self.ended.push_back((msg.to_owned(), w.bot, why));
        }
        if self.waiting.values().all(|w| w.id.is_some()) {
            self.early.clear();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Panel {
        Panel::new()
            .fields([("Asked by", "Olivia"), ("Where", "general")])
            .status(Status::Busy, "Looking")
            .buttons([
                Button::new("again", "Again"),
                Button::danger("stop", "Stop"),
            ])
            .choice("size", "Size", [("s", "Small"), ("l", "Large")])
    }

    #[test]
    fn a_summary_names_every_block_in_order() {
        assert_eq!(
            summary(&sample()),
            "fields=2 status=busy buttons=2 choice=2"
        );
    }

    #[test]
    fn every_state_has_words_of_the_web_client() {
        for state in [Status::Idle, Status::Busy, Status::Done, Status::Failed] {
            let key = format!("chat.panel.state.{}", state.as_str());
            assert!(super::super::i18n::exists(&key), "{key}");
            assert_ne!(state_word(state), key);
        }
        for key in [
            "chat.panel.notYet",
            "chat.panel.waiting",
            "chat.panel.silent",
            "chat.panel.offline",
        ] {
            assert!(super::super::i18n::exists(key), "{key}");
        }
    }

    #[test]
    fn a_panel_is_drawn_pressable_waiting_or_not() {
        // Building the elements is all there is to it: no thread, queue or
        // picture comes of it, whatever the panel holds.
        let th = Theme::new(&Look::default(), false);
        fn press(_: &mut Client, _: &str, _: Act) {}
        fn close(_: &mut Client) {}
        let p = sample();
        let _ = panel("m1", "m1", &p, None, None, None, &th);
        for waiting in [None, Some("again"), Some("l"), Some("gone")] {
            let _ = panel(
                "m1",
                "kept-m1",
                &p,
                Some(Pressing { press, waiting }),
                Some("No answer."),
                Some(3),
                &th,
            );
        }
        let Some(Block::Choice(choice)) = p.blocks.last() else {
            panic!()
        };
        let _ = choice_list("m1", "m1", choice, press, close, &th);
        assert_eq!(choice_key("m1", "size"), "chat-panel-m1-c-size");
    }

    #[test]
    fn a_bar_is_held_to_its_bounds_at_any_clock() {
        let since = 1_765_000_000_000_i64;
        let running = Panel::new().progress(Progress::running(30, 200, since));
        let standing = Panel::new().progress(Progress::new(30, 200));
        // Counted on by the clock, a second at a time.
        assert_eq!(shown_at(&running, since), Some(30));
        assert_eq!(shown_at(&running, since + 999), Some(30));
        assert_eq!(shown_at(&running, since + 1_000), Some(31));
        // Never back before `at`, never past `of`, at absurd clocks.
        for now in [i64::MIN, -1, 0, since - 1, since - 86_400_000] {
            assert_eq!(shown_at(&running, now), Some(30), "{now}");
        }
        for now in [since + 170_000, since + 10_i64.pow(15), i64::MAX] {
            assert_eq!(shown_at(&running, now), Some(200), "{now}");
        }
        // Standing: where it stands, whatever the clock.
        for now in [i64::MIN, since, i64::MAX] {
            assert_eq!(shown_at(&standing, now), Some(30));
            assert!(!moving(&standing, now));
        }
        // Moving only until its end, and not for a start far ahead.
        assert!(moving(&running, since));
        assert!(!moving(&running, i64::MAX));
        assert!(!moving(&running, since - 3_600_000));
        assert!(moving(&running, since - 30_000));
        assert_eq!(shown_at(&sample(), since), None);
        assert!(!moving(&sample(), since));
        // A second out of bounds is drawn held to them.
        let th = Theme::new(&Look::default(), false);
        let wide = Panel::new().progress(Progress::running(0, 86_400, since));
        for now in [None, Some(0), Some(30), Some(200), Some(u32::MAX)] {
            let _ = panel("m", "m", &running, None, None, now, &th);
            let _ = panel("m", "m", &wide, None, None, now, &th);
        }
    }

    #[test]
    fn times_are_written_as_the_web_client_writes_them() {
        assert_eq!(clock(0, 200), "0:00");
        assert_eq!(clock(75, 200), "1:15");
        assert_eq!(clock(599, 3599), "9:59");
        assert_eq!(clock(75, 3600), "0:01:15");
        assert_eq!(clock(86_400, 86_400), "24:00:00");
        assert_eq!(
            summary(&Panel::new().progress(Progress::running(1, 2, 3))),
            "progress=1/2+"
        );
    }

    const BOT: &str = "bot";

    fn waiting(p: &mut Presses, msg: &str, id: &str, now: Instant) {
        assert!(p.start("general", msg, "again", BOT, now));
        assert!(!p.sent(msg, id));
        assert_eq!(p.waiting_on(msg), Some("again"));
    }

    #[test]
    fn a_press_ends_with_the_bots_edit_or_its_next_message() {
        let now = Instant::now();
        let mut p = Presses::default();
        waiting(&mut p, "m1", "p1", now);
        // One at a time for a panel.
        assert!(!p.start("general", "m1", "stop", BOT, now));
        // Taken by a connection of the bot: it still waits.
        assert!(!p.answer("p1", Answer::Took(1)));
        // Someone else's message, or one elsewhere, answers nothing.
        assert!(!p.said("general", Some("olivia"), None));
        assert!(!p.said("other", Some(BOT), None));
        // The bot's edit of it does, and says nothing of how.
        assert!(p.said("general", None, Some("m1")));
        assert_eq!(p.waiting_on("m1"), None);
        assert_eq!(p.ended_on("m1"), None);
        // A new message of the bot there does too.
        waiting(&mut p, "m1", "p2", now);
        assert!(p.said("general", Some(BOT), None));
        assert_eq!(p.sizes(), (0, 0, 0));
    }

    #[test]
    fn a_press_ends_at_once_when_nobody_takes_it_and_after_its_time() {
        let now = Instant::now();
        let mut p = Presses::default();
        waiting(&mut p, "m1", "p1", now);
        assert!(p.answer("p1", Answer::Took(0)));
        assert_eq!(p.ended_on("m1"), Some((BOT, Why::Offline)));
        // Refused.
        waiting(&mut p, "m1", "p2", now);
        assert_eq!(p.ended_on("m1"), None, "a new press forgets the old end");
        assert!(p.answer("p2", Answer::Refused));
        assert_eq!(p.ended_on("m1"), Some((BOT, Why::Silent)));
        // Not sent.
        waiting(&mut p, "m2", "p3", now);
        assert!(p.not_sent("m2"));
        assert_eq!(p.ended_on("m2"), Some((BOT, Why::Silent)));
        // Nothing comes back in time.
        waiting(&mut p, "m3", "p4", now);
        assert!(!p.tick(now + PRESS_WAIT - Duration::from_millis(1)));
        assert!(p.tick(now + PRESS_WAIT));
        assert_eq!(p.ended_on("m3"), Some((BOT, Why::Silent)));
        // The bot says something there: the end is forgotten.
        assert!(p.said("general", None, Some("m3")));
        assert_eq!(p.ended_on("m3"), None);
    }

    #[test]
    fn an_answer_that_comes_before_its_id_is_kept_for_it() {
        let now = Instant::now();
        let mut p = Presses::default();
        assert!(p.start("general", "m1", "again", BOT, now));
        assert!(!p.answer("p1", Answer::Took(0)));
        assert!(p.sent("m1", "p1"), "the early answer ends it");
        assert_eq!(p.ended_on("m1"), Some((BOT, Why::Offline)));
        assert_eq!(p.sizes().2, 0);
    }

    #[test]
    fn nothing_a_server_sends_grows_what_is_kept() {
        let now = Instant::now();
        let mut p = Presses::default();
        // Answers to presses never made, with nothing on its way: dropped.
        for i in 0..10_000 {
            assert!(!p.answer(&format!("x{i}"), Answer::Took(0)));
            assert!(!p.answer(&format!("y{i}"), Answer::Refused));
        }
        assert_eq!(p.sizes(), (0, 0, 0));
        // With one on its way: a few kept, no more.
        assert!(p.start("general", "m0", "again", BOT, now));
        for i in 0..10_000 {
            let _ = p.answer(&format!("x{i}"), Answer::Took(0));
        }
        assert_eq!(p.sizes(), (1, 0, MAX_EARLY));
        assert!(!p.answer(&"z".repeat(10_000), Answer::Refused));
        // At most so many wait, and so many ends are kept.
        for i in 1..1000 {
            let _ = p.start("general", &format!("m{i}"), "again", BOT, now);
        }
        assert_eq!(p.sizes().0, MAX_WAITING);
        let mut q = Presses::default();
        for i in 0..1000 {
            assert!(q.start("general", &format!("m{i}"), "again", BOT, now));
            assert!(q.not_sent(&format!("m{i}")));
        }
        assert_eq!(q.sizes(), (0, MAX_ENDED, 0));
    }
}
