//! What a bot offers: the commands under its messages, and the ones listed
//! while a `/` is typed (`Commands.svelte` and the line above the composer
//! in `Chat.svelte`). Each button shows what it types, in the look of the
//! web client's line of formats (`.typed`), and what is on it is what is
//! said: a press sends exactly that, as an ordinary message.

use std::time::{Duration, Instant};

use rune::{Cursor, El, el, row, text};

use super::chat::MsgRow;
use super::i18n::{t, tp};
use super::parts::Reach as _;
use super::theme::{RADIUS, RADIUS_S, S1, S2, TEXT_S, Theme};
use super::{Client, Tx};

/// Most of them in the line above the composer.
const MAX_LISTED: usize = 12;
/// A second press within this is part of a double click, not another one.
const ONE_PRESS: Duration = Duration::from_millis(600);

/// The commands to list for a draft that starts with `/`: those that go on
/// from what is typed, from the newest message on, each once. `offered`
/// are the lists in the channel, newest first.
fn for_draft(draft: &str, offered: impl IntoIterator<Item = Vec<String>>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if !draft.starts_with('/') || draft.chars().count() > schatter_proto::MAX_COMMAND_LEN {
        return out;
    }
    let typed = draft.to_lowercase();
    for command in offered.into_iter().flatten() {
        if command != draft && command.to_lowercase().starts_with(&typed) && !out.contains(&command)
        {
            out.push(command);
            if out.len() >= MAX_LISTED {
                break;
            }
        }
    }
    out
}

/// `.typed`: a quiet button that shows what it types, the sign standing
/// back from the word. `ground` is what it stands on when pointed at.
fn typed(key: String, command: &str, ground: rune::Color, th: &Theme) -> El {
    let word = command.strip_prefix('/').unwrap_or(command).to_owned();
    row()
        .key(key)
        .role("button")
        .reachable()
        .label(command.to_owned())
        .center_y()
        .px(S2)
        .py(2.0)
        .radius(RADIUS_S)
        .cursor(Cursor::Pointer)
        .hover_fill(ground)
        .hover_group()
        .child(text("/").font(TEXT_S.mono()).color(th.text_3).nowrap())
        .child(
            text(word)
                .font(TEXT_S)
                .color(th.text_2)
                .group_color(th.text)
                .wrap()
                .shrink(),
        )
}

/// Under a bot's message: its commands. They cannot be pressed where one
/// may not write.
pub(super) fn under(m: &MsgRow, th: &Theme) -> El {
    let strip = row()
        .key(format!("chat-cmds-{}", m.id))
        .role("group")
        .label(tp("chat.commandsOf", &[("name", &m.name)]))
        .flex_wrap()
        .gap(S1)
        .padding(S1)
        .radius(RADIUS)
        .fill(th.fill)
        .children(m.cmds.iter().enumerate().map(|(n, command)| {
            let button = typed(format!("chat-cmd-{}-{n}", m.id), command, th.fill_hover, th);
            if !m.can_say {
                return button.disabled(true).opacity(0.5).cursor(Cursor::Default);
            }
            let command = command.clone();
            button.on_press_tx(move |s: &mut Client, tx| s.say_command(&command, tx))
        }));
    // As wide as what is in it, not as the message.
    row()
        .w_full()
        .py(S1)
        .child(strip.shrink())
        .child(el().grow(1.0))
}

impl Client {
    /// A press on a bot's button: exactly what is on it, said by us in the
    /// channel. What stands in the line, and what it replies to, stays.
    fn say_command(&mut self, command: &str, tx: &mut Tx) {
        let now = Instant::now();
        if self
            .more
            .pressed
            .is_some_and(|at| now.duration_since(at) < ONE_PRESS)
        {
            return;
        }
        let Some((key, channel)) = self.rows_for.clone() else {
            return;
        };
        if self.say_now(&key, &channel, command.to_owned(), None, tx) {
            self.more.pressed = Some(now);
            self.trace(|| format!("command {command}"));
            self.rebuild();
        }
    }

    /// The commands of the bots here that go on from what is typed. None
    /// while a message is edited or an ephemeral one is written.
    fn listed_commands(&self, key: &str, channel: &str) -> Vec<String> {
        let draft = &self.composer.text;
        if !draft.starts_with('/') || self.eph || self.editing.is_some() {
            return Vec::new();
        }
        let Some(s) = self.server(key) else {
            return Vec::new();
        };
        let Some((state, log)) = s
            .state
            .as_ref()
            .and_then(|st| st.log(channel).map(|l| (st, l)))
        else {
            return Vec::new();
        };
        for_draft(
            draft,
            log.messages
                .iter()
                .rev()
                .filter(|m| !s.blocked.contains(&m.author))
                .map(|m| state.commands_of(m)),
        )
    }

    /// The line of them above what is written, if there is one: a press
    /// writes the command down, and sending it is a step of its own.
    pub(super) fn command_line(&self, key: &str, channel: &str) -> Option<El> {
        let th = &self.th;
        let listed = self.listed_commands(key, channel);
        if listed.is_empty() {
            return None;
        }
        Some(
            row()
                .key("chat-command-line")
                .role("toolbar")
                .label(t("chat.commands"))
                .w_full()
                .flex_wrap()
                .gap(S1)
                .px(S2)
                .pt(S2)
                .pb(S1)
                .corners([RADIUS, RADIUS, 0.0, 0.0])
                .fill(th.fill_hover)
                .children(listed.into_iter().enumerate().map(|(n, command)| {
                    typed(format!("chat-command-{n}"), &command, th.fill, th)
                        .preserve_focus_on_press(true)
                        .on_press_tx(move |s: &mut Client, tx| {
                            s.composer.replace_text(command.clone());
                            s.composer.set_caret(command.len());
                            s.composer.focused = true;
                            s.composer_changed(tx);
                            s.trace(|| format!("command written {command}"));
                        })
                })),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As `client/scripts/commands.check.mjs` has it for the web client.
    #[test]
    fn while_typing_the_newest_come_first_and_each_once() {
        let offered = || {
            [
                vec!["/hilfe".to_owned()],
                vec!["/stumm 1h".to_owned(), "/status".to_owned()],
                vec!["/status".to_owned(), "/alt".to_owned()],
            ]
        };
        let listed = |draft: &str| for_draft(draft, offered());
        assert_eq!(listed("/"), ["/hilfe", "/stumm 1h", "/status", "/alt"]);
        assert_eq!(listed("/ST"), ["/stumm 1h", "/status"]);
        // What stands there already is not offered again.
        assert!(listed("/status").is_empty());
        let long = format!("/{}", "a".repeat(4000));
        for none in ["", "status", " /", "/x", &long] {
            assert!(listed(none).is_empty(), "{none:?}");
        }
        let many = (0..40).map(|n| vec![format!("/c{n}")]);
        assert_eq!(for_draft("/", many).len(), MAX_LISTED);
    }

    /// The buttons are named by all of what they say, and those that cannot
    /// be pressed say so.
    #[test]
    fn a_button_is_named_by_what_it_sends() {
        fn view(can_say: &bool, _: &mut rune::Cx<bool>) -> El {
            let th = Theme::new(&super::super::theme::Look::default(), false);
            let m = MsgRow {
                id: "m1".into(),
                name: "Relay".into(),
                cmds: vec!["/status".into(), "/mute 1h".into()],
                can_say: *can_say,
                ..MsgRow::default()
            };
            under(&m, &th)
        }
        for can_say in [true, false] {
            let init: fn() -> bool = if can_say { || true } else { || false };
            let spec = rune::AppSpec::new("commands", (400.0, 200.0), init, view);
            let mut rt =
                rune::App::new(spec).headless_runtime((400.0, 200.0), rune::Env::default());
            rt.frame(0.0);
            let tree = rt.accessibility_json().to_string();
            for name in ["Commands of Relay", "/status", "/mute 1h"] {
                assert!(tree.contains(&format!("\"{name}\"")), "{name}: {tree}");
            }
            assert_eq!(
                tree.contains(r#""states":["disabled"]"#),
                !can_say,
                "{tree}"
            );
        }
    }
}
