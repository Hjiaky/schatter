//! Choosing an emoji for a reaction (`EmojiPicker.svelte`): a search, the
//! ones used last with a few quick ones, and every group.

use std::sync::OnceLock;

use rune::{Cursor, Cx, El, ScrollSpec, TextEdit, Tx, col, el, row, text, text_input};
use serde::Deserialize;

use super::i18n::t;
use super::parts::{self, Named, Reach};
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

/// How many of the ones used last and the quick ones stand on top
/// (`slice(0, 16)` of the web picker), and how many a search shows.
const TOP: usize = 16;
const FOUND: usize = 120;

/// The ones on top with no search: those used last, newest first, then the
/// quick ones that are not among them.
fn top(recent: &[String]) -> Vec<String> {
    let mut top: Vec<String> = recent.to_vec();
    for q in QUICK {
        if !top.iter().any(|e| e == q) {
            top.push(q.to_owned());
        }
    }
    top.truncate(TOP);
    top
}

/// What a search finds, as the web picker finds it: the emoji whose name
/// holds every word of `query`, in the order of the list, up to [`FOUND`].
fn search<'a>(groups: &'a [Group], query: &str) -> Vec<&'a (String, String)> {
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    groups
        .iter()
        .flat_map(|g| g.items.iter())
        .filter(|(_, name)| {
            // The names have capitals ("Santa Claus"); the words do not.
            let name = name.to_lowercase();
            words.iter().all(|w| name.contains(w))
        })
        .take(FOUND)
        .collect()
}

pub struct Picker {
    pub server: String,
    pub channel: String,
    pub message: String,
    pub search: TextEdit,
    /// The key of the button it was opened from, which it opens beside.
    pub opener: String,
}

impl Picker {
    pub fn new(server: String, channel: String, message: String, opener: String) -> Self {
        // The search has the keys from the start.
        let mut search = TextEdit::new("");
        search.focused = true;
        Self {
            server,
            channel,
            message,
            search,
            opener,
        }
    }
}

impl Client {
    pub(super) fn emoji_view(&self, picker: &Picker, _cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let searching = picker.search.text.split_whitespace().next().is_some();
        // `place` tells the ones on top from the same ones in their group:
        // a key is one thing in the whole window. `name` is what the web
        // picker puts on the button as its title and its name (the emoji
        // itself, for those on top).
        let cell = |place: &str, e: &str, name: &str| {
            let emoji = e.to_owned();
            // Eight to a row, square.
            el().key(format!("emoji-{place}{e}"))
                .reachable()
                // Its name, also as its tooltip.
                .named(name.to_owned())
                // Told by its ground, as under the pointer.
                .no_focus_ring()
                .focus_fill(th.fill)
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
        if !searching {
            let top = top(&self.prefs.emoji);
            body = body.child(
                row()
                    .flex_wrap()
                    .children(top.iter().map(|e| cell("top-", e, e))),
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
            let found = search(groups(), &picker.search.text);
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
        self.prefs.emoji.truncate(TOP);
        self.save_prefs();
        self.focused = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_emoji_are_there() {
        assert_eq!(groups().len(), 9);
        assert!(groups().iter().all(|g| !g.items.is_empty()));
    }

    #[test]
    fn every_group_has_its_own_words_and_every_emoji_a_name() {
        let mut keys: Vec<&str> = groups().iter().map(|g| group_key(&g.name)).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), groups().len(), "two groups share their words");
        for g in groups() {
            for (e, name) in &g.items {
                assert!(!e.is_empty() && !name.is_empty());
            }
        }
        // Each one is in the list once, so that a key is one thing.
        let mut all: Vec<&str> = groups()
            .iter()
            .flat_map(|g| g.items.iter().map(|(e, _)| e.as_str()))
            .collect();
        let n = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), n);
    }

    #[test]
    fn a_search_finds_what_the_web_picker_finds() {
        let found = |q: &str| -> Vec<String> {
            search(groups(), q)
                .into_iter()
                .map(|(e, _)| e.clone())
                .collect()
        };
        assert!(found("").is_empty());
        assert!(found("   ").is_empty());
        assert!(found("grinning").contains(&"😀".to_owned()));
        // Every word, in any order, in any case.
        assert_eq!(found("FACE grinning"), found("grinning face"));
        assert!(found("grinning face").contains(&"😀".to_owned()));
        assert!(found("thumbs up").contains(&"👍".to_owned()));
        // Names with capitals are found by words without.
        assert!(found("santa").contains(&"🎅".to_owned()));
        assert!(found("GERMANY").contains(&"🇩🇪".to_owned()));
        assert!(found("ok hand").contains(&"👌".to_owned()));
        assert!(found("zzzz no such emoji").is_empty());
        // No more than a screenful, whatever is asked.
        assert_eq!(found("a").len(), FOUND);
        // Odd text asks nothing odd of it.
        for q in [
            "\u{202E}",
            "ß",
            "İ",
            "\0",
            "😀",
            &"a ".repeat(500),
            &"ü".repeat(10_000),
        ] {
            let _ = search(groups(), q);
        }
    }

    #[test]
    fn the_ones_on_top_are_the_ones_used_last_then_the_quick_ones() {
        let quick = |n: usize| {
            QUICK[..n]
                .iter()
                .map(|e| (*e).to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(top(&[]), quick(8));
        // Used last first; a quick one among them is not there twice.
        let got = top(&["🦀".to_owned(), "😂".to_owned()]);
        assert_eq!(&got[..2], ["🦀", "😂"]);
        assert_eq!(got.iter().filter(|e| *e == "😂").count(), 1);
        assert_eq!(got.len(), 9);
        // Never more than sixteen, however much was kept.
        let many: Vec<String> = (0..40).map(|n| format!("x{n}")).collect();
        assert_eq!(top(&many).len(), TOP);
    }
}
