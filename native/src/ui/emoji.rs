//! Choosing an emoji for a reaction (`EmojiPicker.svelte`): a search, the
//! ones used last with a few quick ones, and every group.

use std::sync::OnceLock;

use rune::{Cursor, Cx, El, ScrollSpec, TextEdit, Tx, col, el, row, text, text_input};
use serde::Deserialize;

use super::i18n::t;
use super::parts;
use super::theme::*;
use super::{Client, Dialog};

#[derive(Deserialize)]
struct Group {
    name: String,
    items: Vec<(String, String)>,
}

fn groups() -> &'static [Group] {
    static GROUPS: OnceLock<Vec<Group>> = OnceLock::new();
    GROUPS.get_or_init(|| {
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/emoji.json")))
            .unwrap_or_default()
    })
}

/// What an emoji is called in the data; nothing for one that is not in it.
fn name_of(emoji: &str) -> &'static str {
    groups()
        .iter()
        .flat_map(|g| g.items.iter())
        .find(|(e, _)| e == emoji)
        .map_or("", |(_, name)| name.as_str())
}

/// The key of the words for a group, by its name in the data.
fn group_key(name: &str) -> &'static str {
    match name {
        "Smileys & Emotion" => "chat.emoji.group.smileys",
        "People & Body" => "chat.emoji.group.people",
        "Animals & Nature" => "chat.emoji.group.animals",
        "Food & Drink" => "chat.emoji.group.food",
        "Travel & Places" => "chat.emoji.group.travel",
        "Activities" => "chat.emoji.group.activities",
        "Objects" => "chat.emoji.group.objects",
        "Symbols" => "chat.emoji.group.symbols",
        _ => "chat.emoji.group.flags",
    }
}

const QUICK: [&str; 8] = ["👍", "❤️", "😂", "🎉", "😮", "😢", "🙏", "👀"];

pub struct Picker {
    pub server: String,
    pub channel: String,
    pub message: String,
    pub search: TextEdit,
}

impl Picker {
    pub fn new(server: String, channel: String, message: String) -> Self {
        // The search has the keys from the start.
        let mut search = TextEdit::new("");
        search.focused = true;
        Self {
            server,
            channel,
            message,
            search,
        }
    }
}

impl Client {
    pub(super) fn emoji_view(&self, picker: &Picker, _cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let query = picker.search.text.to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        // `place` tells the ones on top from the same ones in their group:
        // a key is one thing in the whole window.
        let cell = |place: &str, e: &str, name: &str| {
            let emoji = e.to_owned();
            // Eight to a row, square.
            el().key(format!("emoji-{place}{e}"))
                .role("button")
                .size(41.0, 41.0)
                .center()
                .radius(RADIUS_XS)
                .cursor(Cursor::Pointer)
                .hover_fill(th.fill)
                .help(name.to_owned())
                .child(text(e).font(text_of(EMOJI)).color(th.text).nowrap())
                .on_press_tx(move |s: &mut Client, tx| s.picked(emoji.clone(), tx))
        };
        let mut body = col()
            .key("emoji-body")
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default());
        if words.is_empty() {
            let mut top: Vec<String> = self.prefs.emoji.clone();
            for q in QUICK {
                if !top.iter().any(|e| e == q) {
                    top.push(q.to_owned());
                }
            }
            top.truncate(16);
            body = body.child(
                row()
                    .flex_wrap()
                    .children(top.iter().map(|e| cell("top-", e, name_of(e)))),
            );
            for g in groups() {
                body = body
                    .child(
                        row()
                            .pt(S3)
                            .pb(S1)
                            .child(parts::small(t(group_key(&g.name)), th.text_3)),
                    )
                    .child(
                        row()
                            .flex_wrap()
                            .children(g.items.iter().map(|(e, name)| cell("", e, name))),
                    );
            }
        } else {
            let found: Vec<&(String, String)> = groups()
                .iter()
                .flat_map(|g| g.items.iter())
                .filter(|(_, name)| words.iter().all(|w| name.contains(w)))
                .take(120)
                .collect();
            if found.is_empty() {
                body = body.child(parts::hint(t("chat.emoji.none"), th));
            } else {
                body = body.child(
                    row()
                        .flex_wrap()
                        .children(found.into_iter().map(|(e, name)| cell("", e, name))),
                );
            }
        }
        // `.picker`: a float at the foot of the window, by the composer.
        parts::float(true, th)
            .w(352.0)
            .h(400.0)
            .padding(S3)
            .gap(S2)
            .child(parts::input(
                text_input(&picker.search, TEXT_M)
                    .key("emoji-search")
                    .single_line()
                    .placeholder(t("chat.emoji.search"), th.text_3)
                    .on_edit(|s: &mut Client| {
                        s.edit(|s| match &mut s.dialog {
                            Some(Dialog::Emoji(p)) => Some(&mut p.search),
                            _ => None,
                        })
                    })
                    .on_input_change(|s: &mut Client, _| {
                        if let Some(Dialog::Emoji(p)) = &mut s.dialog {
                            parts::cap(&mut p.search, 40);
                        }
                    }),
                th,
            ))
            .child(body)
    }

    fn picked(&mut self, emoji: String, _tx: &mut Tx) {
        let Some(Dialog::Emoji(picker)) = self.dialog.take() else {
            return;
        };
        // Picking one already given does nothing.
        let mine = self
            .server(&picker.server)
            .and_then(|s| s.state.as_ref())
            .and_then(|st| st.log(&picker.channel))
            .and_then(|l| l.messages.iter().find(|m| m.id == picker.message))
            .is_some_and(|m| m.reactions.iter().any(|r| r.e == emoji && r.me));
        if !mine {
            self.send(crate::net::Cmd::React {
                server: picker.server.clone(),
                channel: picker.channel.clone(),
                id: picker.message.clone(),
                emoji: emoji.clone(),
                on: true,
            });
        }
        self.prefs.emoji.retain(|e| *e != emoji);
        self.prefs.emoji.insert(0, emoji);
        self.prefs.emoji.truncate(16);
        self.save_prefs();
        self.focused = false;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_emoji_are_there() {
        assert_eq!(super::groups().len(), 9);
        assert!(super::groups().iter().all(|g| !g.items.is_empty()));
    }
}
