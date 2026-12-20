//! Menus on a right click (or the Menu key, or Shift+F10): a message's,
//! with what its toolbar does, its text and what was selected, the link
//! or the picture it was opened on; a channel's, with what its row's
//! buttons do; and Copy and Select all over a selection elsewhere. They
//! are drawn as the rail's and the share button's are (`menu_view`), and
//! do what the buttons do through the same handlers.

use std::rc::Rc;

use rune::{El, Tx};
use schatter_core::wire::{ChannelKind, Request};

use super::chat::{MsgRow, Row};
use super::dialogs::{ChannelSettings, Confirm, FileBrowser, Then};
use super::i18n::{t, tp};
use super::markup::{Block, Inline};
use super::parts;
use super::theme::*;
use super::{Client, Dialog, Menu, MenuKind, cut};
use crate::fetch::Wanted;
use crate::net::{Cmd, ConnStatus, Key};

/// What a message's menu is about: the message, and what it was opened
/// on besides: the text that was selected (as copying takes it), a link
/// in its text, or one of its pictures (its place among the files).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MessageMenu {
    pub id: String,
    pub selection: Option<String>,
    pub link: Option<String>,
    pub picture: Option<usize>,
}

/// The text a message reads as when it is copied whole (`blocksText` on
/// the web): blocks on lines of their own, marks dropped, mentions as
/// `@Name`, a quote's lines with `> `.
pub fn blocks_text(blocks: &[Block], name_of: &dyn Fn(&str) -> String) -> String {
    fn flat(nodes: &[Inline], name_of: &dyn Fn(&str) -> String, out: &mut String) {
        for n in nodes {
            match n {
                Inline::Text(t) | Inline::Link(t) | Inline::Code(t) => out.push_str(t),
                Inline::Mention(id) => {
                    out.push('@');
                    out.push_str(&name_of(id));
                }
                Inline::Bold(c) | Inline::Italic(c) | Inline::Spoiler(c) => flat(c, name_of, out),
            }
        }
    }
    let mut lines = Vec::new();
    for block in blocks {
        match block {
            Block::Pre(code) => lines.push(code.clone()),
            Block::Paragraph(nodes) => {
                let mut text = String::new();
                flat(nodes, name_of, &mut text);
                lines.push(text);
            }
            Block::Quote(nodes) => {
                let mut text = String::new();
                flat(nodes, name_of, &mut text);
                let quoted: Vec<String> = text
                    .split('\n')
                    .map(|line| {
                        if line.is_empty() {
                            ">".to_owned()
                        } else {
                            format!("> {line}")
                        }
                    })
                    .collect();
                lines.push(quoted.join("\n"));
            }
        }
    }
    lines.join("\n")
}

/// The groups of a menu, with a line between two; empty ones are left out.
fn grouped(groups: Vec<Vec<El>>, th: &Theme) -> Vec<El> {
    let mut out = Vec::new();
    for group in groups.into_iter().filter(|g| !g.is_empty()) {
        if !out.is_empty() {
            out.push(parts::menu_line(th));
        }
        out.extend(group);
    }
    out
}

impl Client {
    /// The message of the list with id `id`.
    pub(super) fn row_msg(&self, id: &str) -> Option<Rc<MsgRow>> {
        self.rows.iter().find_map(|r| match r {
            Row::Msg(m) if m.id == id => Some(m.clone()),
            _ => None,
        })
    }

    /// Opens the menu of a message at `at`, with what is selected, if
    /// anything is. A message on its way out, or one that did not go, has
    /// none: its own buttons say what can be done with it.
    pub(super) fn open_message_menu(&mut self, mut menu: MessageMenu, at: (f32, f32), tx: &Tx) {
        let Some(m) = self.row_msg(&menu.id) else {
            return;
        };
        if m.pending || m.failed.is_some() {
            return;
        }
        menu.selection = tx
            .text_selection()
            .map(|sel| sel.text().to_owned())
            .filter(|t| !t.trim().is_empty());
        self.trace(|| {
            format!(
                "message menu {}{}{}{}",
                menu.id,
                if menu.selection.is_some() {
                    " selection"
                } else {
                    ""
                },
                if menu.link.is_some() { " link" } else { "" },
                if menu.picture.is_some() {
                    " picture"
                } else {
                    ""
                },
            )
        });
        self.menu = Some(Menu {
            at: Some(at),
            kind: MenuKind::Message(Box::new(menu)),
        });
    }

    /// The entries of a message's menu (`MenuKind::Message`): Copy and
    /// Select all over a selection, a link's and a picture's entries,
    /// then what its toolbar does, with Copy text before Edit.
    pub(super) fn message_menu(&self, menu: &MessageMenu) -> Vec<El> {
        let th = &self.th;
        let Some(m) = self.row_msg(&menu.id) else {
            return Vec::new();
        };
        let item = |key: &str, label: String, danger: bool| {
            parts::menu_item(format!("mm-{key}"), None, label, danger, th).px(S2)
        };
        let mut groups: Vec<Vec<El>> = Vec::new();
        if let Some(sel) = &menu.selection {
            let sel = sel.clone();
            let all = format!("msg-text-{}", m.id);
            groups.push(vec![
                item("copy-sel", t("common.copy"), false).on_press_tx(move |s: &mut Client, tx| {
                    s.trace(|| "copied selection".into());
                    tx.copy(sel.clone());
                    s.menu = None;
                }),
                // All of this message's text: each message is a selection
                // of its own (`rich::blocks`).
                item("select-all", t("native.menu.selectAll"), false).on_press_tx(
                    move |s: &mut Client, tx| {
                        tx.select_all_text(all.clone());
                        s.menu = None;
                    },
                ),
            ]);
        }
        if let Some(url) = &menu.link {
            let (open, copy) = (url.clone(), url.clone());
            groups.push(vec![
                item("open-link", t("native.menu.openLink"), false).on_press_tx(
                    move |s: &mut Client, tx| {
                        let _ = tx.open_url(&open);
                        s.menu = None;
                    },
                ),
                item("copy-link", t("native.menu.copyLink"), false).on_press_tx(
                    move |s: &mut Client, tx| {
                        s.trace(|| "copied link".into());
                        tx.copy(copy.clone());
                        s.menu = None;
                    },
                ),
            ]);
        }
        if let Some(f) = menu.picture.and_then(|i| m.files.get(i)) {
            let (hash, name) = (f.hash.clone(), f.name.clone());
            let (hash2, name2, size) = (f.hash.clone(), f.name.clone(), f.size);
            groups.push(vec![
                item("open-pic", t("native.menu.openPicture"), false).on_press_tx(
                    move |s: &mut Client, tx| {
                        s.menu = None;
                        let Some((server, _)) = s.rows_for.clone() else {
                            return;
                        };
                        let (hash, name) = (hash.clone(), name.clone());
                        s.open(Dialog::Picture(Wanted::Original { server, hash, name }), tx);
                    },
                ),
                item("save-pic", t("native.menu.savePicture"), false).on_press_tx(
                    move |s: &mut Client, tx| {
                        s.menu = None;
                        if let Some((server, _)) = s.rows_for.clone() {
                            s.save_file(server, hash2.clone(), name2.clone(), size, tx);
                        }
                    },
                ),
            ]);
        }
        let mut out = Vec::new();
        if m.can_reply {
            let id = m.id.clone();
            out.push(item("reply", t("chat.reply"), false).on_press_tx(
                move |s: &mut Client, tx| {
                    s.menu = None;
                    s.reply_to(id.clone(), tx);
                },
            ));
        }
        if m.can_react {
            let id = m.id.clone();
            out.push(item("react", t("chat.reactionAdd"), false).on_press_tx(
                move |s: &mut Client, tx| {
                    s.menu = None;
                    s.pick_reaction(id.clone(), tx);
                },
            ));
        }
        // Its text, as the web copies a message taken whole; none while it
        // is folded away.
        let name_of = |id: &str| {
            m.names
                .get(id)
                .cloned()
                .unwrap_or_else(|| id.chars().take(8).collect())
        };
        let written = if m.blocked {
            String::new()
        } else {
            blocks_text(&m.blocks, &name_of).trim().to_owned()
        };
        if !written.is_empty() {
            out.push(
                item("copy-text", t("native.menu.copyText"), false).on_press_tx(
                    move |s: &mut Client, tx| {
                        s.trace(|| "copied message".into());
                        tx.copy(written.clone());
                        s.menu = None;
                    },
                ),
            );
        }
        if m.can_edit {
            let id = m.id.clone();
            out.push(item("edit", t("chat.editMessage"), false).on_press_tx(
                move |s: &mut Client, tx| {
                    s.menu = None;
                    s.start_editing(id.clone(), tx);
                },
            ));
        }
        if m.can_delete {
            let (id, mine) = (m.id.clone(), m.mine);
            out.push(item("delete", t("chat.deleteMessage"), true).on_press_tx(
                move |s: &mut Client, tx| {
                    s.menu = None;
                    s.ask_delete_message(id.clone(), mine, tx);
                },
            ));
        }
        groups.push(out);
        grouped(groups, th)
    }

    /// Opens the menu of channel `channel` of server `server` at `at`.
    pub(super) fn open_channel_menu(&mut self, server: &str, channel: &str, at: (f32, f32)) {
        self.trace(|| format!("channel menu {channel}"));
        self.menu = Some(Menu {
            at: Some(at),
            kind: MenuKind::Channel {
                server: server.to_owned(),
                channel: channel.to_owned(),
            },
        });
    }

    /// The entries of a channel's menu (`MenuKind::Channel`): to mark it
    /// read and copy its name, and what its row's buttons do, where they
    /// are.
    pub(super) fn channel_menu(&self, server: &str, channel: &str) -> Vec<El> {
        let th = &self.th;
        let Some(s) = self.server(server) else {
            return Vec::new();
        };
        let Some(c) = s
            .state
            .as_ref()
            .and_then(|st| st.channels.iter().find(|c| c.id == channel))
        else {
            return Vec::new();
        };
        let voice = c.kind == ChannelKind::Voice;
        let unread = (c.read_seq.is_none_or(|r| r < c.last_seq) && c.last_seq > 0)
            || c.mentions > 0
            || s.eph_unseen.contains_key(&c.id);
        // Copied as the web copies it; the question says it as the row does.
        let copied = format!("{}{}", if voice { "" } else { "#" }, c.name);
        let named = cut(&c.name, 64);
        let item = |key: &str, label: String, danger: bool| {
            parts::menu_item(format!("cm-{key}"), None, label, danger, th).px(S2)
        };
        let mut out = Vec::new();
        let (k, id) = (server.to_owned(), channel.to_owned());
        if !voice && unread {
            let (k, id) = (k.clone(), id.clone());
            out.push(item("read", t("native.menu.markRead"), false).on_press(
                move |s: &mut Client| {
                    s.menu = None;
                    s.channel_read(&k, &id);
                },
            ));
        }
        out.push(
            item("copy-name", t("native.menu.copyName"), false).on_press_tx(
                move |s: &mut Client, tx| {
                    s.trace(|| "copied name".into());
                    tx.copy(copied.clone());
                    s.menu = None;
                },
            ),
        );
        let connected = s.status == ConnStatus::Online;
        let can_manage = s.can_manage();
        if connected && !voice && s.has("files") && c.can("manage_messages") {
            let (k, id) = (k.clone(), id.clone());
            out.push(item("files", t("sidebar.menu.files"), false).on_press_tx(
                move |s: &mut Client, tx| {
                    s.menu = None;
                    let d = FileBrowser::new(k.clone(), Some(id.clone()));
                    s.open_files(d, tx);
                },
            ));
        }
        if !voice && can_manage && s.has("acl") {
            let (k, id) = (k.clone(), id.clone());
            out.push(
                item("settings", t("sidebar.user.settings"), false).on_press_tx(
                    move |s: &mut Client, tx| {
                        s.menu = None;
                        let d = ChannelSettings::new(s, k.clone(), id.clone());
                        s.open(Dialog::ChannelSettings(d), tx);
                    },
                ),
            );
        }
        let mut groups = vec![out];
        if can_manage {
            groups.push(vec![item("delete", t("common.delete"), true).on_press_tx(
                move |s: &mut Client, tx| {
                    s.menu = None;
                    s.ask_delete_channel(k.clone(), id.clone(), &named, voice, tx);
                },
            )]);
        }
        grouped(groups, th)
    }

    /// Asks whether channel `channel` (named `n`, as the question says it)
    /// is to go; a voice channel says that those in it are cut off.
    pub(super) fn ask_delete_channel(
        &mut self,
        server: Key,
        channel: String,
        n: &str,
        voice: bool,
        tx: &mut Tx,
    ) {
        let confirm = Confirm {
            title: tp("sidebar.confirm.deleteTitle", &[("name", n)]),
            body: if voice {
                t("sidebar.confirm.deleteVoiceBody")
            } else {
                t("sidebar.confirm.deleteTextBody")
            },
            action: t("common.delete"),
            danger: true,
            then: Then::DeleteChannel { server, channel },
        };
        self.open(Dialog::Confirm(confirm), tx);
    }

    /// Channel `channel` of server `key` is read to its end, from its menu:
    /// whether it was ever opened or not. The server keeps that for the
    /// other devices of this person, where it keeps such marks.
    pub(super) fn channel_read(&mut self, key: &str, channel: &str) {
        self.trace(|| format!("read {channel}"));
        let Some(s) = self.server_mut(key) else {
            return;
        };
        s.eph_unseen.remove(channel);
        let has_read = s.has("read");
        let Some(state) = &mut s.state else { return };
        let Some(c) = state.channels.iter_mut().find(|c| c.id == channel) else {
            return;
        };
        c.mentions = 0;
        let last = c.last_seq;
        if last <= 0 || c.read_seq.is_some_and(|r| r >= last) {
            return;
        }
        c.read_seq = Some(last);
        if has_read {
            self.send(Cmd::Request {
                server: key.to_owned(),
                request: Request::Read {
                    channel: channel.to_owned(),
                    seq: last,
                },
            });
        }
    }

    /// Copy and Select all, for a selection outside the messages.
    pub(super) fn selection_menu(&self, selected: &str, all: &str) -> Vec<El> {
        let th = &self.th;
        let (selected, all) = (selected.to_owned(), all.to_owned());
        vec![
            parts::menu_item("sel-copy", None, t("common.copy"), false, th)
                .px(S2)
                .on_press_tx(move |s: &mut Client, tx| {
                    s.trace(|| "copied selection".into());
                    tx.copy(selected.clone());
                    s.menu = None;
                }),
            parts::menu_item("sel-all", None, t("native.menu.selectAll"), false, th)
                .px(S2)
                .on_press_tx(move |s: &mut Client, tx| {
                    tx.select_all_text(all.clone());
                    s.menu = None;
                }),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_copied_as_it_was_written() {
        let olivia = "a".repeat(64);
        let blocks = super::super::markup::parse(&format!("hi **there** <@{olivia}>\n> a\n>\n> b"));
        let name_of = |id: &str| {
            if id == olivia {
                "Olivia".into()
            } else {
                id.into()
            }
        };
        assert_eq!(
            blocks_text(&blocks, &name_of),
            "hi there @Olivia\n> a\n>\n> b"
        );
    }
}
