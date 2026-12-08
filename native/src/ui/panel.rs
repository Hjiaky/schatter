//! What a bot shows beyond text, under its message
//! (`docs/design/bots-proposal.md` §4, §12; the web client's
//! `client/src/components/Panel.svelte`). The window draws, the bot names:
//! fields are a well, a status one line with its state, buttons are at the
//! small height, a choice is this window's `.select`. Every label and value
//! is plain text, set as it is: never read for markup, links or mentions,
//! and with no colour or size of its own. A bot's button is never in the
//! accent: the accent says "yours".
//!
//! The panel is the core's ([`schatter_core::State::panel`]): only of a
//! signed message whose author is marked a bot now, and only one that keeps
//! every bound, so it is drawn as it comes, in a few elements, and starts
//! no thread, queue or picture.
//!
//! Without a [`Press`] buttons and choices are drawn and cannot be pressed
//! (presses are step 3 of the roadmap): they are disabled, say so when
//! pointed at, and take no focus.

use rune::{Cursor, El, col, el, row, text};
use schatter_core::panel::{Block, Button, Choice, Field, Panel, Status};

use super::Client;
use super::i18n::t;
use super::parts;
use super::theme::*;

/// What a press does: the message, and the id of the button pressed, the
/// choice whose menu is to open, or the option chosen. Passed in once
/// presses exist; `None` draws a panel that cannot be pressed.
pub type Press = fn(&mut Client, &str, &str);

/// The panel of message `id`, drawn under its text.
pub fn panel(id: &str, p: &Panel, press: Option<Press>, th: &Theme) -> El {
    let mut out = col().key(format!("chat-panel-{id}")).w_full().min_w(0.0);
    for (at, block) in p.blocks.iter().enumerate() {
        let key = format!("chat-panel-{id}-{at}");
        out = out.child(match block {
            Block::Fields(rows) => well(key, rows, th),
            Block::Status { state, text } => status(key, *state, text, th),
            Block::Buttons(items) => buttons(key, id, items, press, th),
            Block::Choice(choice) => menu(key, id, choice, press, th),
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

/// A row of buttons at the small height: a rectangle (a reaction is a
/// pill), the fill of a control, never the accent.
fn buttons(key: String, id: &str, items: &[Button], press: Option<Press>, th: &Theme) -> El {
    let mut out = row().key(key).flex_wrap().gap(S2).my(S2);
    for item in items {
        let colour = match (press.is_some(), item.danger) {
            (false, _) => th.text_3,
            (true, true) => th.danger,
            (true, false) => th.text,
        };
        let mut button = row()
            .key(format!("chat-panel-{id}-b-{}", item.id))
            .role("button")
            .center_y()
            .h(H_SMALL)
            .shrink()
            .min_w(0.0)
            .px(S3)
            .radius(RADIUS_S)
            .fill(th.fill)
            .child(
                text(item.label.clone())
                    .font(TEXT_S)
                    .color(colour)
                    .truncate()
                    .min_w(0.0),
            );
        button = match press {
            Some(press) => {
                let (message, pressed) = (id.to_owned(), item.id.clone());
                button
                    .focusable(true)
                    .hover_fill(th.fill_hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut Client| press(s, &message, &pressed))
            }
            None => button.disabled(true).help(t("chat.panel.notYet")),
        };
        out = out.child(button);
    }
    out
}

/// A choice: its label above this window's `.select`, which rests on an
/// empty line (nothing is chosen until it is pressed). Pressed, it hands the
/// choice's id to `press`, whose caller opens the list.
fn menu(key: String, id: &str, choice: &Choice, press: Option<Press>, th: &Theme) -> El {
    let select = parts::select(format!("chat-panel-{id}-c-{}", choice.id), "", th);
    let select = match press {
        Some(press) => {
            let (message, which) = (id.to_owned(), choice.id.clone());
            select.on_press(move |s: &mut Client| press(s, &message, &which))
        }
        None => select
            .focusable(false)
            .disabled(true)
            .cursor(Cursor::Default)
            .opacity(0.55)
            .help(t("chat.panel.notYet")),
    };
    col()
        .key(key)
        .gap(S1)
        .w_full()
        .max_w(240.0)
        .my(S2)
        .child(parts::small(choice.label.clone(), th.text_3).truncate())
        .child(select)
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
        })
        .collect::<Vec<_>>()
        .join(" ")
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
        assert!(super::super::i18n::exists("chat.panel.notYet"));
    }

    #[test]
    fn a_panel_is_drawn_with_or_without_presses() {
        // Building the elements is all there is to it: no thread, queue or
        // picture comes of it, whatever the panel holds.
        let th = Theme::new(&Look::default(), false);
        let _ = panel("m1", &sample(), None, &th);
        fn press(_: &mut Client, _: &str, _: &str) {}
        let _ = panel("m1", &sample(), Some(press), &th);
    }
}
