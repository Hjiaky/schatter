//! Choosing an emoji for a reaction (`EmojiPicker.svelte`): a search, the
//! ones used last with a few quick ones, and every group.

use std::sync::OnceLock;

use gpui::{
    AnyElement, Context, Entity, Focusable, IntoElement, SharedString, Window, div, prelude::*, px,
};
use schatter_input::{InputEvent, TextInput};
use serde::Deserialize;

use super::Client;
use super::i18n::t;
use super::parts;
use super::theme::*;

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

pub struct Picker {
    pub server: String,
    pub channel: String,
    pub message: String,
    pub search: Entity<TextInput>,
}

impl Picker {
    pub fn new(server: String, channel: String, message: String, cx: &mut Context<Client>) -> Self {
        let search = cx.new(|cx| TextInput::new(cx, t("chat.emoji.search")).with_max_len(40));
        cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        Self {
            server,
            channel,
            message,
            search,
        }
    }
}

impl Client {
    pub(super) fn emoji_view(
        &mut self,
        picker: &Picker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let th = theme(cx).clone();
        let query = picker.search.read(cx).text().to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        let focus = picker.search.read(cx).focus_handle(cx);
        if !focus.is_focused(window) {
            window.focus(&focus);
        }
        let cell = |e: &str, cx: &mut Context<Self>| {
            let emoji = e.to_owned();
            let hover = th.fill;
            // Eight to a row, square.
            div()
                .id(SharedString::from(format!("emoji-{e}")))
                .size(px(41.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(RADIUS_XS)
                .text_size(EMOJI)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(SharedString::from(e.to_owned()))
                .on_click(cx.listener(move |this, _, _, cx| this.picked(emoji.clone(), cx)))
        };
        let mut body = div()
            .id("emoji-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col();
        if words.is_empty() {
            let mut top: Vec<String> = self.prefs.emoji.clone();
            for q in QUICK {
                if !top.iter().any(|e| e == q) {
                    top.push(q.to_owned());
                }
            }
            top.truncate(16);
            body = body.child(
                div()
                    .flex()
                    .flex_wrap()
                    .children(top.iter().map(|e| cell(e, cx))),
            );
            for g in groups() {
                body = body
                    .child(
                        div()
                            .pt(S3)
                            .pb(S1)
                            .text_size(FS_S)
                            .text_color(th.text_3)
                            .child(t(group_key(&g.name))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .children(g.items.iter().map(|(e, _)| cell(e, cx))),
                    );
            }
        } else {
            let found: Vec<&String> = groups()
                .iter()
                .flat_map(|g| g.items.iter())
                .filter(|(_, name)| words.iter().all(|w| name.contains(w)))
                .map(|(e, _)| e)
                .take(120)
                .collect();
            if found.is_empty() {
                body = body.child(parts::hint(t("chat.emoji.none"), cx));
            } else {
                body = body.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .children(found.into_iter().map(|e| cell(e, cx))),
                );
            }
        }
        // `.picker`: a float at the foot of the window, by the composer.
        parts::float(true, cx)
            .w(px(352.))
            .h(px(400.))
            .p(S3)
            .flex()
            .flex_col()
            .gap(S2)
            .child(parts::input_box(true, cx).child(picker.search.clone()))
            .child(body)
            .into_any_element()
    }

    fn picked(&mut self, emoji: String, cx: &mut Context<Self>) {
        let Some(super::Dialog::Emoji(picker)) = self.dialog.take() else {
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
        cx.notify();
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
