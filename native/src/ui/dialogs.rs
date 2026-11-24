//! What opens over the window (`Dialogs.svelte`, `Moderation.svelte`,
//! `ChannelSettings.svelte`, `FileBrowser.svelte`), the menus, and what
//! stands where a channel would when there is none.

use gpui::{
    AnyElement, Context, Entity, Focusable, IntoElement, MouseButton, SharedString, Window,
    anchored, deferred, div, img, prelude::*, px,
};
use schatter_core::wire::{
    Action, AuditEntry, Ban, ChannelKind, FileEntry, InviteInfo, Request, Role,
};
use schatter_input::{InputEvent, TextInput};

use super::i18n::{t, tn, tp};
use super::icons::icon;
use super::parts::{self, Kind, tip};
use super::theme::*;
use super::{Acting, Client, Dialog, MenuKind, cut, time};
use crate::fetch::{Progress, Wanted};
use crate::net::{Cmd, ConnStatus, Key};

fn input(
    cx: &mut Context<Client>,
    placeholder: impl Into<SharedString>,
    max: usize,
) -> Entity<TextInput> {
    let field = cx.new(|cx| TextInput::new(cx, placeholder).with_max_len(max));
    cx.subscribe(&field, |_, _, _: &InputEvent, cx| cx.notify())
        .detach();
    field
}

fn text_of(field: &Entity<TextInput>, cx: &gpui::App) -> String {
    field.read(cx).text().trim().to_owned()
}

fn boxed(field: &Entity<TextInput>, window: &Window, cx: &gpui::App) -> impl IntoElement {
    let focused = field.read(cx).focus_handle(cx).is_focused(window);
    let f = field.clone();
    parts::input_box(focused, cx)
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            let handle = f.read(cx).focus_handle(cx);
            window.focus(&handle);
        })
        .child(field.clone())
}

// ---------------------------------------------------------------- state

pub struct AddServer {
    pub address: Entity<TextInput>,
    pub invite: Entity<TextInput>,
    pub error: Option<String>,
}

impl AddServer {
    pub fn new(window: &mut Window, cx: &mut Context<Client>) -> Self {
        let address = input(cx, "https://chat.example.org", 300);
        let invite = input(cx, t("sidebar.conn.inviteField"), 300);
        let focus = address.read(cx).focus_handle(cx);
        window.focus(&focus);
        for field in [&address, &invite] {
            cx.subscribe_in(field, window, |this, _, e: &InputEvent, _, cx| {
                if matches!(e, InputEvent::Submit(_)) {
                    this.add_server_go(cx);
                }
            })
            .detach();
        }
        Self {
            address,
            invite,
            error: None,
        }
    }
}

/// What a confirmed question does.
pub enum Then {
    DeleteChannel {
        server: Key,
        channel: String,
    },
    DeleteMessage {
        server: Key,
        channel: String,
        id: String,
    },
    Leave(Key),
    Remove(Key),
    DeleteFile {
        server: Key,
        file: String,
        name: String,
    },
}

pub struct Confirm {
    pub title: String,
    pub body: String,
    pub action: String,
    pub danger: bool,
    pub then: Then,
}

pub struct InviteDialog {
    pub server: Key,
    pub code: Option<String>,
    pub expires: Option<i64>,
    pub uses: Option<u32>,
}

pub struct CreateChannel {
    pub server: Key,
    pub kind: ChannelKind,
    pub name: Entity<TextInput>,
}

impl CreateChannel {
    pub fn new(
        server: Key,
        kind: ChannelKind,
        window: &mut Window,
        cx: &mut Context<Client>,
    ) -> Self {
        let name = input(cx, t("common.name"), 48);
        let focus = name.read(cx).focus_handle(cx);
        window.focus(&focus);
        cx.subscribe_in(&name, window, |this, _, e: &InputEvent, _, cx| {
            if matches!(e, InputEvent::Submit(_)) {
                this.create_channel_go(cx);
            }
        })
        .detach();
        Self { server, kind, name }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ModerateKind {
    Timeout,
    Kick,
    Ban,
}

pub struct Moderate {
    pub server: Key,
    pub user: String,
    pub name: String,
    pub kind: ModerateKind,
    pub reason: Entity<TextInput>,
    /// Seconds; `None`: until lifted.
    pub duration: Option<i64>,
    pub purge: Option<i64>,
    pub block_addr: bool,
    pub joined: Option<String>,
}

impl Moderate {
    pub fn new(
        client: &mut Client,
        server: Key,
        user: String,
        name: String,
        kind: ModerateKind,
        _window: &mut Window,
        cx: &mut Context<Client>,
    ) -> Self {
        if kind == ModerateKind::Ban {
            client.send(Cmd::Request {
                server: server.clone(),
                request: Request::MemberInfo { user: user.clone() },
            });
        }
        Self {
            server,
            user,
            name,
            kind,
            reason: input(cx, "", 200),
            duration: match kind {
                ModerateKind::Timeout => Some(3600),
                _ => None,
            },
            purge: None,
            block_addr: false,
            joined: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ModTab {
    Bans,
    Invites,
    Audit,
}

pub struct Moderation {
    pub server: Key,
    pub tab: ModTab,
    pub bans: Option<Vec<Ban>>,
    pub invites: Option<Vec<InviteInfo>>,
    pub audit: Vec<AuditEntry>,
    pub audit_more: bool,
}

impl Moderation {
    pub fn new(client: &mut Client, server: Key) -> Self {
        client.send(Cmd::Request {
            server: server.clone(),
            request: Request::BansGet,
        });
        Self {
            server,
            tab: ModTab::Bans,
            bans: None,
            invites: None,
            audit: Vec::new(),
            audit_more: false,
        }
    }
}

pub struct Groups {
    pub server: Key,
    pub name: Entity<TextInput>,
    pub colour: usize,
}

const COLOURS: [&str; 8] = [
    "#5b8c5a", "#5a7a8c", "#8c5a7a", "#8c7a5a", "#6a5a8c", "#8c5a5a", "#5a8c84", "#7a8c5a",
];

impl Groups {
    pub fn new(server: Key, _window: &mut Window, cx: &mut Context<Client>) -> Self {
        Self {
            server,
            name: input(cx, t("dialogs.groups.newPlaceholder"), 32),
            colour: 0,
        }
    }
}

pub struct ChannelSettings {
    pub server: Key,
    pub channel: String,
    pub name: Entity<TextInput>,
    pub topic: Entity<TextInput>,
    pub lists: Option<std::collections::BTreeMap<String, Vec<String>>>,
    /// The permission whose list is being changed, and what is chosen.
    pub editing: Option<(String, Vec<String>)>,
}

impl ChannelSettings {
    pub fn new(
        client: &mut Client,
        server: Key,
        channel: String,
        _window: &mut Window,
        cx: &mut Context<Client>,
    ) -> Self {
        let c = client
            .server(&server)
            .and_then(|s| s.state.as_ref())
            .and_then(|st| st.channel(&channel))
            .cloned();
        let name = input(cx, t("common.name"), 48);
        let topic = input(cx, t("dialogs.channel.topic"), 200);
        if let Some(c) = &c {
            name.update(cx, |f, cx| f.set_text(&c.name, cx));
            topic.update(cx, |f, cx| f.set_text(&c.topic, cx));
        }
        client.send(Cmd::Request {
            server: server.clone(),
            request: Request::AclGet {
                channel: channel.clone(),
            },
        });
        Self {
            server,
            channel,
            name,
            topic,
            lists: None,
            editing: None,
        }
    }
}

pub struct ServerSettings {
    pub server: Key,
    pub name: Entity<TextInput>,
    pub slots: [u32; 3],
}

impl ServerSettings {
    pub fn new(
        client: &mut Client,
        server: Key,
        _window: &mut Window,
        cx: &mut Context<Client>,
    ) -> Self {
        let name = input(cx, t("common.name"), 32);
        let s = client.server(&server);
        if let Some(state) = s.and_then(|s| s.state.as_ref()) {
            let n = state.server.name.clone();
            name.update(cx, |f, cx| f.set_text(&n, cx));
        }
        let slots = s.map_or([0; 3], |s| {
            let sl = s.soundboard.slots;
            [sl.member, sl.moderator, sl.admin]
        });
        Self {
            server,
            name,
            slots,
        }
    }
}

pub struct FileBrowser {
    pub server: Key,
    pub channel: Option<String>,
    pub folder: String,
    pub entries: Vec<FileEntry>,
    pub sort: u8,
    /// Folders made here that hold no file yet: they are only here, and
    /// go when left empty, as on the web.
    pub made: Vec<String>,
    /// What is being asked about a file or a folder, and the field for it.
    pub ask: Option<Box<(FileAsk, Entity<TextInput>)>>,
    pub problem: Option<String>,
}

/// What the file browser asks for.
#[derive(Clone)]
pub enum FileAsk {
    Rename(FileEntry),
    /// A new folder in the one open, or one to move the file into.
    Folder(Option<FileEntry>),
    Move(FileEntry),
}

impl FileBrowser {
    pub fn new(server: Key, channel: Option<String>) -> Self {
        Self {
            server,
            channel,
            folder: "/".into(),
            entries: Vec::new(),
            sort: 0,
            made: Vec::new(),
            ask: None,
            problem: None,
        }
    }
}

impl FileBrowser {
    /// Opens a folder; a new one that is still empty is let go of.
    pub fn go(&mut self, folder: String) {
        let old = std::mem::replace(&mut self.folder, folder);
        let holds = |f: &str| {
            self.entries.iter().any(|e| {
                let at = folder_of(&e.folder);
                at == f || at.starts_with(&format!("{f}/"))
            })
        };
        if !holds(&old) && !self.folder.starts_with(&format!("{old}/")) {
            self.made.retain(|m| *m != old);
        }
        self.ask = None;
        self.problem = None;
    }
}

/// The server's rule for a file name: 1 to `max` bytes, not `.` or `..`,
/// no `/`, `\` or control characters (`files.ts`).
fn plain_name(name: &str, max: usize) -> bool {
    (1..=max).contains(&name.len())
        && name != "."
        && name != ".."
        && !name
            .chars()
            .any(|c| c == '/' || c == '\\' || c.is_control())
}

pub fn valid_file_name(name: &str) -> bool {
    plain_name(name, 255)
}

/// `/`, or one to eight names of at most 64 bytes after a leading `/`.
pub fn valid_folder(folder: &str) -> bool {
    let Some(rest) = folder.strip_prefix('/') else {
        return false;
    };
    rest.is_empty() || {
        let names: Vec<&str> = rest.split('/').collect();
        names.len() <= 8 && names.iter().all(|n| plain_name(n, 64))
    }
}

fn join_folder(folder: &str, name: &str) -> String {
    if folder == "/" {
        format!("/{name}")
    } else {
        format!("{folder}/{name}")
    }
}

/// Where a file is, as the server names it in a move or a delete.
fn place_of(e: &FileEntry) -> String {
    let folder = folder_of(&e.folder);
    format!("{}/{}", if folder == "/" { "" } else { &folder }, e.name)
}

// ---------------------------------------------------------- behaviour

impl Client {
    pub(super) fn add_server_go(&mut self, cx: &mut Context<Self>) {
        let Some(Dialog::AddServer(d)) = &mut self.dialog else {
            return;
        };
        let raw = text_of(&d.address, cx);
        let code = text_of(&d.invite, cx);
        // An invite link carries the server's address and the code.
        let (address, from_link) = match raw.split_once('#') {
            Some((a, rest)) => (a.to_owned(), rest.to_owned()),
            None => (raw.clone(), String::new()),
        };
        let address = if address.contains("://") || address.is_empty() {
            address
        } else {
            let local = ["localhost", "127.", "10.", "192.168.", "[::1]"]
                .iter()
                .any(|p| address.starts_with(p));
            format!("{}://{address}", if local { "http" } else { "https" })
        };
        let Ok(key) = crate::store::canonical(&address) else {
            d.error = Some(t("core.add.notAddress"));
            cx.notify();
            return;
        };
        let (invite, claim) = super::split_code(if code.is_empty() { &from_link } else { &code });
        self.send(Cmd::Connect {
            address: key.clone(),
            invite,
            claim,
        });
        self.add_server(key.clone(), String::new());
        self.dialog = None;
        self.go_to(key, cx);
        cx.notify();
    }

    fn confirmed(&mut self, cx: &mut Context<Self>) {
        let Some(Dialog::Confirm(c)) = self.dialog.take() else {
            return;
        };
        match c.then {
            Then::DeleteChannel { server, channel } => {
                self.act(
                    &server,
                    Action::ChannelDelete { id: channel },
                    Acting::Other,
                );
            }
            Then::DeleteMessage {
                server,
                channel,
                id,
            } => {
                self.send(Cmd::Delete {
                    server,
                    channel,
                    id,
                });
            }
            Then::Leave(server) => {
                self.act(&server, Action::Leave, Acting::Leave);
            }
            Then::Remove(server) => self.remove_server(&server, cx),
            Then::DeleteFile { server, file, name } => {
                self.act(&server, Action::FileDelete { file, name }, Acting::Other);
            }
        }
        self.focused = false;
        cx.notify();
    }

    pub(super) fn open_invite(&mut self, server: Key, cx: &mut Context<Self>) {
        let d = InviteDialog {
            server: server.clone(),
            code: None,
            expires: Some(7 * 86400),
            uses: None,
        };
        self.open(Dialog::Invite(d), cx);
        self.make_invite();
    }

    fn make_invite(&mut self) {
        let Some(Dialog::Invite(d)) = &mut self.dialog else {
            return;
        };
        d.code = None;
        let (server, expires, uses) = (d.server.clone(), d.expires, d.uses);
        self.act(
            &server,
            Action::InviteCreate {
                max_uses: uses,
                expires_in: expires,
            },
            Acting::Invite,
        );
    }

    pub(super) fn create_channel_go(&mut self, cx: &mut Context<Self>) {
        let Some(Dialog::CreateChannel(d)) = &self.dialog else {
            return;
        };
        let name = text_of(&d.name, cx);
        if name.is_empty() {
            return;
        }
        let (server, kind) = (d.server.clone(), d.kind);
        self.act(
            &server,
            Action::ChannelCreate {
                name,
                kind,
                view: None,
            },
            Acting::Other,
        );
        self.close(cx);
    }

    /// Asks for a name or a folder in the file browser.
    pub(super) fn files_ask(&mut self, ask: FileAsk, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Files(d)) = &mut self.dialog else {
            return;
        };
        let (placeholder, text) = match &ask {
            FileAsk::Rename(f) => (t("common.name"), f.name.clone()),
            _ => (
                tp("files.nameInside", &[("folder", &cut(&d.folder, 80))]),
                String::new(),
            ),
        };
        let field = cx.new(|cx| {
            let mut field = TextInput::new(cx, placeholder).with_max_len(255);
            field.set_text(&text, cx);
            field
        });
        cx.subscribe_in(&field, window, |this, _, e: &InputEvent, _, cx| {
            if matches!(e, InputEvent::Submit(_)) {
                this.files_ask_go(cx);
            }
            cx.notify();
        })
        .detach();
        if !matches!(ask, FileAsk::Move(_)) {
            window.focus(&field.read(cx).focus_handle(cx));
        }
        d.ask = Some(Box::new((ask, field)));
        d.problem = None;
        self.style_dialog_fields(cx);
        cx.notify();
    }

    /// What was asked for, done: a file renamed or moved, a folder made.
    fn files_ask_go(&mut self, cx: &mut Context<Self>) {
        let Some(Dialog::Files(d)) = &mut self.dialog else {
            return;
        };
        let (Some((ask, field)), Some(_)) = (d.ask.as_deref().cloned(), d.channel.clone()) else {
            return;
        };
        let name = field.read(cx).text().trim().to_owned();
        let server = d.server.clone();
        let action = match ask {
            FileAsk::Rename(f) => {
                if !valid_file_name(&name) {
                    d.problem = Some(t("files.badName"));
                    cx.notify();
                    return;
                }
                (name != f.name).then(|| Action::FileMove {
                    file: f.id.clone(),
                    from: place_of(&f),
                    folder: folder_of(&f.folder),
                    name,
                })
            }
            FileAsk::Folder(file) => {
                let target = join_folder(&d.folder, &name);
                if !valid_file_name(&name) || !valid_folder(&target) {
                    d.problem = Some(t("files.badFolder"));
                    cx.notify();
                    return;
                }
                match file {
                    Some(f) => Some(Action::FileMove {
                        file: f.id.clone(),
                        from: place_of(&f),
                        folder: target,
                        name: f.name.clone(),
                    }),
                    None => {
                        if d.made.len() < 64 && !d.made.contains(&target) {
                            d.made.push(target.clone());
                        }
                        d.go(target);
                        None
                    }
                }
            }
            FileAsk::Move(_) => None,
        };
        if let Some(Dialog::Files(d)) = &mut self.dialog {
            d.ask = None;
            d.problem = None;
        }
        if let Some(action) = action {
            self.act(&server, action, Acting::Other);
        }
        cx.notify();
    }

    /// A file moved into a folder there is.
    fn files_move_to(&mut self, file: FileEntry, target: String, cx: &mut Context<Self>) {
        let Some(Dialog::Files(d)) = &mut self.dialog else {
            return;
        };
        d.ask = None;
        let server = d.server.clone();
        if folder_of(&file.folder) != target {
            self.act(
                &server,
                Action::FileMove {
                    file: file.id.clone(),
                    from: place_of(&file),
                    folder: target,
                    name: file.name.clone(),
                },
                Acting::Other,
            );
        }
        cx.notify();
    }

    fn files_ask_view(
        &mut self,
        ask: &FileAsk,
        field: &Entity<TextInput>,
        folders: &[String],
        d: &FileBrowser,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let th = theme(cx).clone();
        let panel = div()
            .flex()
            .flex_col()
            .gap(S2)
            .p(S3)
            .rounded(RADIUS)
            .bg(th.fill);
        let cancel = parts::small_btn("files-ask-cancel", t("common.cancel"), Kind::Quiet, cx)
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(Dialog::Files(d)) = &mut this.dialog {
                    d.ask = None;
                    d.problem = None;
                }
                cx.notify();
            }));
        if let FileAsk::Move(f) = ask {
            let mut list = div()
                .id("files-move-list")
                .flex()
                .flex_col()
                .max_h(px(200.))
                .overflow_y_scroll();
            for (i, target) in folders.iter().take(500).enumerate() {
                let here = folder_of(&f.folder) == *target;
                let (file, to) = (f.clone(), target.clone());
                list = list.child(
                    parts::menu_item(
                        SharedString::from(format!("files-move-to-{i}")),
                        Some("file"),
                        cut(target, 120),
                        false,
                        cx,
                    )
                    .when(here, |r| r.opacity(0.5))
                    .when(!here, |r| {
                        r.on_click(cx.listener(move |this, _, _, cx| {
                            this.files_move_to(file.clone(), to.clone(), cx)
                        }))
                    }),
                );
            }
            let file = f.clone();
            list = list.child(
                parts::menu_item(
                    "files-move-new",
                    Some("plus"),
                    t("files.newFolderMore"),
                    false,
                    cx,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.files_ask(FileAsk::Folder(Some(file.clone())), window, cx)
                })),
            );
            return panel
                .child(div().child(tp("files.moveTitle", &[("name", &cut(&f.name, 64))])))
                .child(list)
                .child(div().flex().justify_end().child(cancel))
                .into_any_element();
        }
        let label = match ask {
            FileAsk::Rename(_) => t("files.renameTitle"),
            _ => t("files.newFolder"),
        };
        let field_label = match ask {
            FileAsk::Rename(_) => t("common.name"),
            _ => tp("files.nameInside", &[("folder", &cut(&d.folder, 80))]),
        };
        panel
            .child(div().child(label))
            .child(parts::field(field_label, boxed(field, window, cx), cx))
            .children(d.problem.clone().map(|p| parts::error_text(p, cx)))
            .child(
                div().flex().justify_end().gap(S2).child(cancel).child(
                    parts::small_btn("files-prompt-ok", t("files.ok"), Kind::Primary, cx)
                        .on_click(cx.listener(|this, _, _, cx| this.files_ask_go(cx))),
                ),
            )
            .into_any_element()
    }

    fn files_upload_pick(&mut self, cx: &mut Context<Self>) {
        let Some(Dialog::Files(d)) = &self.dialog else {
            return;
        };
        let Some(channel) = d.channel.clone() else {
            return;
        };
        let (server, folder) = (d.server.clone(), d.folder.clone());
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                let _ = this.update(cx, |this, cx| {
                    this.upload_into(server, channel, folder, paths, cx)
                });
            }
        })
        .detach();
    }

    pub(super) fn open_files(&mut self, d: FileBrowser, cx: &mut Context<Self>) {
        let channel = d.channel.clone().or_else(|| {
            self.server(&d.server)?
                .state
                .as_ref()?
                .channels_of(ChannelKind::Text)
                .find(|c| c.can("manage_messages"))
                .map(|c| c.id.clone())
        });
        if let Some(channel) = &channel {
            self.send(Cmd::Request {
                server: d.server.clone(),
                request: Request::FilesList {
                    channel: channel.clone(),
                },
            });
        }
        self.open(Dialog::Files(FileBrowser { channel, ..d }), cx);
    }

    /// Frames that answer what a dialog asked for.
    pub(super) fn dialog_frame(&mut self, key: &str, frame: &schatter_core::wire::Frame) {
        use schatter_core::wire::Frame;
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        match (dialog, frame) {
            (Dialog::Moderation(d), Frame::Bans { bans }) if d.server == key => {
                d.bans = Some(bans.iter().take(1000).cloned().collect());
            }
            (Dialog::Moderation(d), Frame::Invites { invites }) if d.server == key => {
                d.invites = Some(invites.iter().take(1000).cloned().collect());
            }
            (Dialog::Moderation(d), Frame::Audit { entries, more }) if d.server == key => {
                for e in entries.iter().take(200) {
                    if d.audit.len() < 5000 && !d.audit.iter().any(|a| a.seq == e.seq) {
                        d.audit.push(e.clone());
                    }
                }
                d.audit.sort_by_key(|e| std::cmp::Reverse(e.seq));
                d.audit_more = *more;
            }
            (Dialog::Moderation(d), Frame::Acted { .. }) if d.server == key => {
                let request = match d.tab {
                    ModTab::Bans => Request::BansGet,
                    ModTab::Invites => Request::InviteList,
                    ModTab::Audit => return,
                };
                let _ = self.net.send(Cmd::Request {
                    server: key.to_owned(),
                    request,
                });
            }
            (Dialog::ChannelSettings(d), Frame::Acl { channel, lists })
                if d.server == key && d.channel == *channel =>
            {
                d.lists = Some(
                    lists
                        .iter()
                        .take(32)
                        .map(|(k, v)| (k.clone(), v.iter().take(500).cloned().collect()))
                        .collect(),
                );
            }
            (Dialog::ChannelSettings(d), Frame::Acted { .. }) if d.server == key => {
                let _ = self.net.send(Cmd::Request {
                    server: key.to_owned(),
                    request: Request::AclGet {
                        channel: d.channel.clone(),
                    },
                });
            }
            (Dialog::Files(d), Frame::Files { channel, entries })
                if d.server == key && d.channel.as_deref() == Some(channel) =>
            {
                d.entries = entries.iter().take(10_000).cloned().collect();
                let listed: Vec<String> = d.entries.iter().take(20).map(place_of).collect();
                self.trace(|| format!("files {}", listed.join(" ")));
            }
            (Dialog::Files(d), Frame::Message { m })
                if d.server == key
                    && d.channel.as_deref() == Some(m.channel.as_str())
                    && m.meta
                        .as_deref()
                        .is_some_and(|meta| meta.contains("\"files\"")) =>
            {
                let _ = self.net.send(Cmd::Request {
                    server: key.to_owned(),
                    request: Request::FilesList {
                        channel: m.channel.clone(),
                    },
                });
            }
            (
                Dialog::Files(d),
                Frame::FileChanged { channel, .. } | Frame::Deleted { channel, .. },
            ) if d.server == key && d.channel.as_deref() == Some(channel) => {
                let _ = self.net.send(Cmd::Request {
                    server: key.to_owned(),
                    request: Request::FilesList {
                        channel: channel.clone(),
                    },
                });
            }
            (Dialog::Moderate(d), Frame::MemberInfo { info })
                if d.server == key && info.user == d.user =>
            {
                d.joined = Some(match &info.invited_by {
                    Some(by) => {
                        let name = self
                            .servers
                            .iter()
                            .find(|s| s.key == key)
                            .and_then(|s| s.state.as_ref())
                            .map(|st| st.name_of(by))
                            .unwrap_or_default();
                        tp("dialogs.moderate.viaInviteBy", &[("name", &cut(&name, 32))])
                    }
                    None if info.invite.is_some() => t("dialogs.moderate.viaInvite"),
                    None => String::new(),
                });
            }
            _ => {}
        }
    }

    // ------------------------------------------------------- drawing

    /// The menu open at a place, if one is.
    pub(super) fn menu_view(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (at, kind) = {
            let menu = self.menu.as_ref()?;
            (menu.at?, menu.kind.clone())
        };
        let items = self.menu_items(&kind, cx);
        Some(
            deferred(
                anchored()
                    .position(at)
                    .snap_to_window_with_margin(px(8.))
                    .child(self.menu_popover(items, cx)),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }

    fn menu_items(&mut self, kind: &MenuKind, cx: &mut Context<Self>) -> Vec<AnyElement> {
        match kind {
            MenuKind::Server(key) => {
                let key = key.clone();
                self.server_menu(&key, cx)
            }
            MenuKind::Member { server, user } => {
                let (server, user) = (server.clone(), user.clone());
                self.member_card(&server, &user, cx)
            }
            MenuKind::Volume(user) => {
                let user = user.clone();
                self.volume_menu(&user, cx)
            }
            MenuKind::Games(key) => {
                let key = key.clone();
                self.games_menu(&key, cx)
            }
        }
    }

    fn menu_popover(
        &mut self,
        items: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        parts::popover(cx)
            .id("menu")
            .occlude()
            .max_h(px(560.))
            .overflow_y_scroll()
            .children(items)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.menu = None;
                cx.notify();
            }))
    }

    /// The menu `fits` asks for, if it is open and drawn in place: below
    /// the top of what opened it by `top`, from `left`, `width` wide, with
    /// `pad` around its items (`.server-menu`, `.card`, `.volume`).
    pub(super) fn menu_here(
        &mut self,
        fits: impl Fn(&MenuKind) -> bool,
        top: gpui::Pixels,
        left: gpui::Pixels,
        width: gpui::Pixels,
        pad: gpui::Pixels,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let kind = self
            .menu
            .as_ref()
            .filter(|m| m.at.is_none() && fits(&m.kind))?
            .kind
            .clone();
        let items = self.menu_items(&kind, cx);
        Some(
            div()
                .absolute()
                .top(top)
                .left(left)
                .child(
                    deferred(
                        anchored()
                            .snap_to_window_with_margin(px(8.))
                            .child(self.menu_popover(items, cx).w(width).p(pad)),
                    )
                    .with_priority(1),
                )
                .into_any_element(),
        )
    }

    fn volume_menu(&mut self, user: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let name = self
            .voice_server_state()
            .map(|s| cut(&s.name_of(user), 32))
            .unwrap_or_default();
        let volume = self.prefs.volumes.get(user).copied().unwrap_or(1.0);
        let percent = (volume * 100.0).round() as i32;
        let mut row = div().flex().items_center().gap(S2);
        for (label, delta) in [("−", -0.05f32), ("+", 0.05)] {
            let u = user.to_owned();
            row = row.child(
                parts::small_btn(
                    SharedString::from(format!("vol{label}")),
                    label,
                    Kind::Plain,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let v = (this.prefs.volumes.get(&u).copied().unwrap_or(1.0) + delta)
                        .clamp(0.0, 2.0);
                    this.prefs
                        .volumes
                        .insert(u.clone(), (v * 20.0).round() / 20.0);
                    this.save_prefs();
                    this.send(Cmd::SetVolume {
                        user: u.clone(),
                        volume: v,
                    });
                    cx.notify();
                })),
            );
        }
        vec![
            div()
                .p(S2)
                .flex()
                .flex_col()
                .gap(S2)
                .child(tp(
                    "sidebar.volume.label",
                    &[("name", &name), ("percent", &percent.to_string())],
                ))
                .child(row)
                .into_any_element(),
        ]
    }

    /// The dialog open over everything, if one is.
    pub(super) fn dialog_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let dialog = self.dialog.take()?;
        let (body, width) = match &dialog {
            Dialog::AddServer(d) => (self.add_server_view(d, window, cx), 416.),
            Dialog::Confirm(c) => (self.confirm_view(c, cx), 416.),
            Dialog::Invite(d) => (self.invite_view(d, cx), 520.),
            Dialog::CreateChannel(d) => (self.create_channel_view(d, window, cx), 416.),
            Dialog::Notifications(key) => (self.notifications_view(key, cx), 520.),
            Dialog::Moderate(d) => (self.moderate_view(d, window, cx), 520.),
            Dialog::Moderation(d) => (self.moderation_view(d, cx), 720.),
            Dialog::Groups(d) => (self.groups_view(d, window, cx), 520.),
            Dialog::ChannelSettings(d) => (self.channel_settings_view(d, window, cx), 720.),
            Dialog::ServerSettings(d) => (self.server_settings_view(d, window, cx), 520.),
            Dialog::Files(d) => (self.files_view(d, window, cx), 920.),
            Dialog::Picture(w) => (self.picture_view(w, cx), 920.),
            Dialog::Settings(d) => (self.settings_view(d, window, cx), 720.),
            Dialog::Emoji(p) => (self.emoji_view(p, window, cx), 0.),
        };
        // A dialog may have closed itself or opened another while drawn.
        if self.dialog.is_none() {
            self.dialog = Some(dialog);
        }
        let th = theme(cx).clone();
        let panel = if width == 0. {
            div().occlude().child(body)
        } else {
            // `.panel`: the main surface, a larger corner than a float's.
            parts::float(true, cx)
                .rounded(RADIUS_L)
                .occlude()
                .w(px(width))
                .max_w_full()
                .max_h(px(720.))
                .p(S5)
                .flex()
                .flex_col()
                .gap(S4)
                .child(body)
        };
        // The emoji picker floats over the window without a veil, at its
        // foot on the right, as the web client's does.
        let float = width == 0.;
        Some(
            deferred(
                div()
                    .id("veil")
                    .absolute()
                    .inset_0()
                    .when(!float, |d| d.bg(th.veil))
                    .flex()
                    .when(!float, |d| d.items_center().justify_center().p(S4))
                    .when(float, |d| d.items_end().justify_end().pr(S5).pb(px(96.)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.close(cx);
                        }),
                    )
                    .child(panel),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }

    /// A dialog's head: its title, and its close button 16 pixels from
    /// the edge where the writing keeps 24.
    pub(super) fn title(&self, text: impl Into<SharedString>, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .flex()
            .items_center()
            .mr(-S2)
            .child(div().flex_1().text_size(FS_L).child(text.into()))
            .child(
                parts::icon_btn("close", "x", false, cx)
                    .tooltip(tip(t("common.close")))
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
            )
    }

    fn add_server_view(
        &mut self,
        d: &AddServer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(S4)
            .child(self.title(t("dialogs.addServer.title"), cx))
            .child(parts::field(
                t("dialogs.addServer.label"),
                boxed(&d.address, window, cx),
                cx,
            ))
            .child(parts::field(
                t("sidebar.conn.inviteField"),
                boxed(&d.invite, window, cx),
                cx,
            ))
            .children(d.error.clone().map(|e| parts::error_text(e, cx)))
            .child(
                div().flex().justify_end().gap(S2).child(
                    parts::btn("add-go", t("common.add"), Kind::Primary, cx)
                        .on_click(cx.listener(|this, _, _, cx| this.add_server_go(cx))),
                ),
            )
            .into_any_element()
    }

    fn confirm_view(&mut self, c: &Confirm, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(S4)
            .child(self.title(c.title.clone(), cx))
            .child(div().text_color(theme(cx).text_2).child(c.body.clone()))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(S2)
                    .child(
                        parts::btn("confirm-cancel", t("common.cancel"), Kind::Quiet, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    )
                    .child(
                        parts::btn(
                            "confirm-go",
                            c.action.clone(),
                            if c.danger {
                                Kind::Danger
                            } else {
                                Kind::Primary
                            },
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.confirmed(cx))),
                    ),
            )
            .into_any_element()
    }

    fn invite_view(&mut self, d: &InviteDialog, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let name = self.server(&d.server).map(|s| s.name()).unwrap_or_default();
        let link = d.code.as_ref().map(|c| format!("{}/#invite={c}", d.server));
        let mut expires = parts::seg(cx);
        for (label, value) in [
            (t("dialogs.invite.expiresHour"), Some(3600)),
            (t("dialogs.invite.expiresDay"), Some(86400)),
            (t("dialogs.invite.expiresWeek"), Some(7 * 86400)),
            (t("dialogs.invite.expiresNever"), None),
        ] {
            expires = expires.child(
                parts::seg_option(
                    SharedString::from(format!("exp-{value:?}")),
                    label,
                    d.expires == value,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(Dialog::Invite(d)) = &mut this.dialog {
                        d.expires = value;
                    }
                    this.make_invite();
                    cx.notify();
                })),
            );
        }
        let mut uses = parts::seg(cx);
        for (label, value) in [
            (t("dialogs.invite.usesAny"), None),
            (t("dialogs.invite.usesOnce"), Some(1)),
            (t("dialogs.invite.usesTen"), Some(10)),
        ] {
            uses = uses.child(
                parts::seg_option(
                    SharedString::from(format!("uses-{value:?}")),
                    label,
                    d.uses == value,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(Dialog::Invite(d)) = &mut this.dialog {
                        d.uses = value;
                    }
                    this.make_invite();
                    cx.notify();
                })),
            );
        }
        let copy = link.clone();
        div()
            .flex()
            .flex_col()
            .gap(S4)
            .child(self.title(t("dialogs.invite.title"), cx))
            .child(
                div()
                    .text_color(th.text_2)
                    .child(tp("dialogs.invite.lead", &[("name", &name)])),
            )
            .child(parts::field(
                t("dialogs.invite.linkLabel"),
                div()
                    .flex()
                    .gap(S2)
                    .child(
                        parts::input_box(false, cx)
                            .flex_1()
                            .font_family(theme(cx).mono.clone())
                            .text_size(FS_S)
                            .child(SharedString::from(
                                link.clone().unwrap_or_else(|| t("dialogs.invite.creating")),
                            )),
                    )
                    .child(
                        parts::btn("copy-invite", t("common.copy"), Kind::Primary, cx).on_click(
                            cx.listener(move |this, _, _, cx| {
                                if let Some(link) = &copy {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                        link.clone(),
                                    ));
                                    this.say_notice(t("common.copied"));
                                }
                                cx.notify();
                            }),
                        ),
                    ),
                cx,
            ))
            .child(parts::field(t("dialogs.invite.expiresLabel"), expires, cx))
            .child(parts::field(t("dialogs.invite.usesLabel"), uses, cx))
            .into_any_element()
    }

    fn create_channel_view(
        &mut self,
        d: &CreateChannel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut kinds = parts::seg(cx);
        for (label, kind) in [
            (t("dialogs.newChannel.text"), ChannelKind::Text),
            (t("dialogs.newChannel.voice"), ChannelKind::Voice),
        ] {
            kinds = kinds.child(
                parts::seg_option(
                    SharedString::from(format!("kind-{kind:?}")),
                    label,
                    d.kind == kind,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(Dialog::CreateChannel(d)) = &mut this.dialog {
                        d.kind = kind;
                    }
                    cx.notify();
                })),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(S4)
            .child(self.title(t("dialogs.newChannel.title"), cx))
            .child(parts::field(t("dialogs.newChannel.typeLabel"), kinds, cx))
            .child(parts::field(
                t("common.name"),
                boxed(&d.name, window, cx),
                cx,
            ))
            .child(
                div().flex().justify_end().child(
                    parts::btn("create-go", t("common.create"), Kind::Primary, cx)
                        .on_click(cx.listener(|this, _, _, cx| this.create_channel_go(cx))),
                ),
            )
            .into_any_element()
    }

    fn notifications_view(&mut self, key: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(s) = self.server(key) else {
            return div().into_any_element();
        };
        let name = s.name();
        let server_level = s
            .prefs
            .get("server")
            .cloned()
            .unwrap_or_else(|| "mentions".into());
        let dm_open = s.dm_open;
        let has_dm = s.has("dm");
        let channels: Vec<(String, String, Option<String>)> = s
            .state
            .as_ref()
            .map(|st| {
                st.channels_of(ChannelKind::Text)
                    .take(200)
                    .map(|c| (c.id.clone(), cut(&c.name, 48), s.prefs.get(&c.id).cloned()))
                    .collect()
            })
            .unwrap_or_default();
        let levels = [
            ("all", t("dialogs.notify.all")),
            ("mentions", t("dialogs.notify.mentions")),
            ("none", t("dialogs.notify.none")),
        ];
        let set = |scope: String, level: Option<&'static str>, key: String| {
            move |this: &mut Client,
                  _: &gpui::ClickEvent,
                  _: &mut Window,
                  cx: &mut Context<Client>| {
                this.send(Cmd::Request {
                    server: key.clone(),
                    request: Request::NotifySet {
                        scope: scope.clone(),
                        level: level.map(str::to_owned),
                    },
                });
                cx.notify();
            }
        };
        let mut server_seg = parts::seg(cx);
        for (level, label) in &levels {
            server_seg = server_seg.child(
                parts::seg_option(
                    SharedString::from(format!("n-server-{level}")),
                    label.clone(),
                    server_level == *level,
                    cx,
                )
                .on_click(cx.listener(set(
                    "server".into(),
                    Some(level),
                    key.to_owned(),
                ))),
            );
        }
        let mut list = div()
            .id("notify-channels")
            .flex()
            .flex_col()
            .gap(S2)
            .max_h(px(360.))
            .overflow_y_scroll();
        for (id, cname, level) in channels {
            let mut seg = parts::seg(cx).child(
                parts::seg_option(
                    SharedString::from(format!("n-{id}-same")),
                    t("dialogs.notify.sameAsServer"),
                    level.is_none(),
                    cx,
                )
                .on_click(cx.listener(set(id.clone(), None, key.to_owned()))),
            );
            for (l, label) in &levels {
                seg = seg.child(
                    parts::seg_option(
                        SharedString::from(format!("n-{id}-{l}")),
                        label.clone(),
                        level.as_deref() == Some(*l),
                        cx,
                    )
                    .on_click(cx.listener(set(
                        id.clone(),
                        Some(l),
                        key.to_owned(),
                    ))),
                );
            }
            list = list.child(parts::field(format!("#{cname}"), seg, cx));
        }
        let k = key.to_owned();
        div()
            .flex()
            .flex_col()
            .gap(S4)
            .child(self.title(t("dialogs.notify.title"), cx))
            .child(parts::hint(
                tp("dialogs.notify.lead", &[("name", &name)]),
                cx,
            ))
            .child(parts::field(
                t("dialogs.notify.serverLabel"),
                server_seg,
                cx,
            ))
            .when(has_dm, |d| {
                d.child(
                    parts::check("dm-open", t("dialogs.notify.dmOpen"), dm_open, cx).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.send(Cmd::Request {
                                server: k.clone(),
                                request: Request::DmPolicy {
                                    allow: if dm_open { "nobody" } else { "everyone" }.into(),
                                },
                            });
                            cx.notify();
                        }),
                    ),
                )
            })
            .child(list)
            .into_any_element()
    }

    fn moderate_view(
        &mut self,
        d: &Moderate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (title, lead, action) = match d.kind {
            ModerateKind::Timeout => (
                "dialogs.moderate.titleTimeout",
                "dialogs.moderate.timeoutLead",
                "dialogs.moderate.actionTimeout",
            ),
            ModerateKind::Kick => (
                "dialogs.moderate.titleKick",
                "dialogs.moderate.kickLead",
                "dialogs.moderate.actionKick",
            ),
            ModerateKind::Ban => (
                "dialogs.moderate.titleBan",
                "dialogs.moderate.banLead",
                "dialogs.moderate.actionBan",
            ),
        };
        let mut body = div()
            .flex()
            .flex_col()
            .gap(S4)
            .child(self.title(tp(title, &[("name", &d.name)]), cx))
            .child(div().text_color(theme(cx).text_2).child(t(lead)));
        if let Some(joined) = d.joined.clone().filter(|j| !j.is_empty()) {
            body = body.child(parts::hint(joined, cx));
        }
        let durations: Vec<(String, Option<i64>)> = match d.kind {
            ModerateKind::Timeout => vec![
                (t("dialogs.moderate.tenMinutes"), Some(600)),
                (t("dialogs.moderate.hour"), Some(3600)),
                (t("dialogs.moderate.day"), Some(86400)),
                (t("dialogs.moderate.week"), Some(7 * 86400)),
                (t("dialogs.moderate.fourWeeks"), Some(28 * 86400)),
            ],
            ModerateKind::Ban => vec![
                (t("dialogs.moderate.untilLifted"), None),
                (t("dialogs.moderate.hour"), Some(3600)),
                (t("dialogs.moderate.day"), Some(86400)),
                (t("dialogs.moderate.week"), Some(7 * 86400)),
            ],
            ModerateKind::Kick => vec![],
        };
        if !durations.is_empty() {
            let mut seg = parts::seg(cx).flex_wrap();
            for (label, value) in durations {
                seg = seg.child(
                    parts::seg_option(
                        SharedString::from(format!("dur-{value:?}")),
                        label,
                        d.duration == value,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(Dialog::Moderate(d)) = &mut this.dialog {
                            d.duration = value;
                        }
                        cx.notify();
                    })),
                );
            }
            body = body.child(parts::field(t("dialogs.moderate.forLabel"), seg, cx));
        }
        if d.kind == ModerateKind::Ban {
            let mut seg = parts::seg(cx).flex_wrap();
            for (label, value) in [
                (t("dialogs.moderate.purgeNothing"), None),
                (t("dialogs.moderate.purgeHour"), Some(3600)),
                (t("dialogs.moderate.purgeDay"), Some(86400)),
                (t("dialogs.moderate.purgeWeek"), Some(7 * 86400)),
                (t("dialogs.moderate.purgeAll"), Some(3_153_600_000)),
            ] {
                seg = seg.child(
                    parts::seg_option(
                        SharedString::from(format!("purge-{value:?}")),
                        label,
                        d.purge == value,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(Dialog::Moderate(d)) = &mut this.dialog {
                            d.purge = value;
                        }
                        cx.notify();
                    })),
                );
            }
            body = body
                .child(parts::field(t("dialogs.moderate.purgeLabel"), seg, cx))
                .child(
                    parts::check(
                        "block-addr",
                        t("dialogs.moderate.blockAddr"),
                        d.block_addr,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(Dialog::Moderate(d)) = &mut this.dialog {
                            d.block_addr = !d.block_addr;
                        }
                        cx.notify();
                    })),
                );
        }
        body.child(parts::field(
            t("dialogs.moderate.reasonLabel"),
            boxed(&d.reason, window, cx),
            cx,
        ))
        .child(div().flex().justify_end().gap(S2).child(
            parts::btn("moderate-go", t(action), Kind::Danger, cx).on_click(cx.listener(
                |this, _, _, cx| {
                    let Some(Dialog::Moderate(d)) = &this.dialog else {
                        return;
                    };
                    let reason = Some(text_of(&d.reason, cx)).filter(|r| !r.is_empty());
                    let now_s = time::now_ms();
                    let until = d.duration.map(|s| now_s + s * 1000);
                    let action = match d.kind {
                        ModerateKind::Timeout => Action::Timeout {
                            user: d.user.clone(),
                            until,
                            reason,
                        },
                        ModerateKind::Kick => Action::Kick {
                            user: d.user.clone(),
                            reason,
                        },
                        ModerateKind::Ban => Action::Ban {
                            user: d.user.clone(),
                            until,
                            reason,
                            purge: d.purge,
                            block_addr: d.block_addr,
                        },
                    };
                    let server = d.server.clone();
                    this.act(&server, action, Acting::Other);
                    this.close(cx);
                },
            )),
        ))
        .into_any_element()
    }

    fn moderation_view(&mut self, d: &Moderation, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let key = d.server.clone();
        let Some(state) = self.server(&key).and_then(|s| s.state.as_ref()) else {
            return div().into_any_element();
        };
        let owner = state.me.role == Role::Owner;
        let member_invites = state.server.member_invites;
        let name_of = |u: &str| cut(&state.name_of(u), 32);
        let mut tabs = parts::seg(cx);
        for (label, tab) in [
            (t("dialogs.moderation.tabBans"), ModTab::Bans),
            (t("dialogs.moderation.tabInvites"), ModTab::Invites),
            (t("dialogs.moderation.tabAudit"), ModTab::Audit),
        ] {
            let k = key.clone();
            tabs = tabs.child(
                parts::seg_option(
                    SharedString::from(format!("tab-{label}")),
                    label,
                    d.tab == tab,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let request = match tab {
                        ModTab::Bans => Request::BansGet,
                        ModTab::Invites => Request::InviteList,
                        ModTab::Audit => Request::AuditGet {
                            before: None,
                            limit: None,
                        },
                    };
                    this.send(Cmd::Request {
                        server: k.clone(),
                        request,
                    });
                    if let Some(Dialog::Moderation(d)) = &mut this.dialog {
                        d.tab = tab;
                    }
                    cx.notify();
                })),
            );
        }
        let mut list = div()
            .id("mod-list")
            .flex()
            .flex_col()
            .gap(S2)
            .max_h(px(480.))
            .overflow_y_scroll();
        match d.tab {
            ModTab::Bans => {
                let bans = d.bans.clone().unwrap_or_default();
                if d.bans.is_some() && bans.is_empty() {
                    list = list.child(parts::hint(t("dialogs.bans.empty"), cx));
                }
                for b in bans {
                    let end = match b.until {
                        Some(u) => tp("dialogs.bans.until", &[("date", &time::full(u))]),
                        None => t("dialogs.bans.untilLifted"),
                    };
                    let who = b
                        .name
                        .clone()
                        .map(|n| cut(&n, 32))
                        .unwrap_or_else(|| name_of(&b.user));
                    let line = match &b.reason {
                        Some(r) => tp(
                            "dialogs.bans.byReason",
                            &[
                                ("name", &name_of(&b.by)),
                                ("end", &end),
                                ("reason", &cut(r, 200)),
                            ],
                        ),
                        None => tp(
                            "dialogs.bans.by",
                            &[("name", &name_of(&b.by)), ("end", &end)],
                        ),
                    };
                    let (k, u) = (key.clone(), b.user.clone());
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(S3)
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .child(SharedString::from(who))
                                    .child(parts::hint(line, cx)),
                            )
                            .child(
                                parts::small_btn(
                                    SharedString::from(format!("lift-{}", b.user)),
                                    t("dialogs.bans.lift"),
                                    Kind::Plain,
                                    cx,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.act(
                                            &k,
                                            Action::Unban { user: u.clone() },
                                            Acting::Other,
                                        );
                                        cx.notify();
                                    },
                                )),
                            ),
                    );
                }
                list = list.child(parts::hint(t("dialogs.bans.note"), cx));
            }
            ModTab::Invites => {
                if owner {
                    let k = key.clone();
                    list = list.child(
                        parts::check(
                            "member-invites",
                            t("dialogs.modInvites.memberInvites"),
                            member_invites,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.act(
                                &k,
                                Action::ServerUpdate {
                                    name: None,
                                    invites_by: Some(
                                        if member_invites { "mod" } else { "member" }.into(),
                                    ),
                                },
                                Acting::Other,
                            );
                            cx.notify();
                        })),
                    );
                }
                let invites = d.invites.clone().unwrap_or_default();
                if d.invites.is_some() && invites.is_empty() {
                    list = list.child(parts::hint(t("dialogs.modInvites.empty"), cx));
                }
                let now = time::now_ms();
                for i in invites {
                    let uses = match i.max_uses {
                        Some(max) => tn(
                            "dialogs.modInvites.usedOf",
                            i64::from(i.uses),
                            &[("max", &max.to_string())],
                        ),
                        None => tn("dialogs.modInvites.used", i64::from(i.uses), &[]),
                    };
                    let expiry = match i.expires_at {
                        Some(at) if at < now => t("dialogs.modInvites.expired"),
                        Some(at) => tp("dialogs.modInvites.expires", &[("date", &time::full(at))]),
                        None => t("dialogs.modInvites.never"),
                    };
                    let (k, code) = (key.clone(), i.code.clone());
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(S3)
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .font_family(theme(cx).mono.clone())
                                            .text_size(FS_S)
                                            .child(SharedString::from(cut(&i.code, 40))),
                                    )
                                    .child(parts::hint(
                                        tp(
                                            "dialogs.modInvites.line",
                                            &[
                                                ("name", &name_of(&i.created_by)),
                                                ("uses", &uses),
                                                ("expiry", &expiry),
                                            ],
                                        ),
                                        cx,
                                    )),
                            )
                            .child(
                                parts::small_btn(
                                    SharedString::from(format!("revoke-{}", i.code)),
                                    t("dialogs.modInvites.revoke"),
                                    Kind::Danger,
                                    cx,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.act(
                                            &k,
                                            Action::InviteRevoke { code: code.clone() },
                                            Acting::Other,
                                        );
                                        cx.notify();
                                    },
                                )),
                            ),
                    );
                }
            }
            ModTab::Audit => {
                if d.audit.is_empty() {
                    list = list.child(parts::hint(t("dialogs.audit.empty"), cx));
                }
                for e in &d.audit {
                    let what = describe(e, &name_of);
                    let (mark, colour) = match e.verified {
                        Some(true) => (t("dialogs.audit.signed"), th.text_3),
                        Some(false) => (t("dialogs.audit.badSignature"), th.danger),
                        None => (t("dialogs.audit.unsigned"), th.text_3),
                    };
                    list = list.child(
                        div()
                            .flex()
                            .flex_col()
                            .child(SharedString::from(format!("{} {what}", name_of(&e.actor))))
                            .child(div().text_size(FS_S).text_color(colour).child(
                                SharedString::from(format!("{} · {mark}", time::full(e.at))),
                            )),
                    );
                }
                if d.audit_more
                    && let Some(oldest) = d.audit.last().map(|e| e.seq)
                {
                    let k = key.clone();
                    list = list.child(
                        parts::small_btn("audit-older", t("dialogs.audit.older"), Kind::Plain, cx)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.send(Cmd::Request {
                                    server: k.clone(),
                                    request: Request::AuditGet {
                                        before: Some(oldest),
                                        limit: None,
                                    },
                                });
                                cx.notify();
                            })),
                    );
                }
            }
        }
        div()
            .flex()
            .flex_col()
            .gap(S4)
            .child(self.title(t("dialogs.moderation.title"), cx))
            .child(tabs)
            .child(list)
            .into_any_element()
    }

    fn groups_view(
        &mut self,
        d: &Groups,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = d.server.clone();
        let Some(state) = self.server(&key).and_then(|s| s.state.as_ref()) else {
            return div().into_any_element();
        };
        let groups: Vec<_> = state
            .groups
            .iter()
            .take(100)
            .map(|g| {
                let n = state
                    .members
                    .values()
                    .filter(|m| m.groups.contains(&g.id))
                    .count();
                (g.clone(), n)
            })
            .collect();
        let mut list = div().flex().flex_col().gap(S2);
        if groups.is_empty() {
            list = list.child(parts::hint(t("dialogs.groups.empty"), cx));
        }
        for (g, n) in groups {
            let (k, id) = (key.clone(), g.id.clone());
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(S3)
                    .child(parts::swatch(
                        g.color.as_deref().and_then(chosen),
                        false,
                        cx,
                    ))
                    .child(div().flex_1().child(SharedString::from(cut(&g.name, 32))))
                    .child(parts::hint(tn("dialogs.groups.members", n as i64, &[]), cx))
                    .child(
                        parts::icon_btn(
                            SharedString::from(format!("gdel-{}", g.id)),
                            "trash",
                            false,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.act(&k, Action::GroupDelete { id: id.clone() }, Acting::Other);
                            cx.notify();
                        })),
                    ),
            );
        }
        let colour = COLOURS[d.colour % COLOURS.len()];
        let k = key.clone();
        let k2 = key.clone();
        div()
            .flex()
            .flex_col()
            .gap(S4)
            .child(self.title(t("dialogs.groups.title"), cx))
            .child(parts::hint(t("dialogs.groups.lead"), cx))
            .child(list)
            .child(parts::field(
                t("dialogs.groups.newLabel"),
                div()
                    .flex()
                    .items_center()
                    .gap(S2)
                    .child(
                        div()
                            .id("group-colour")
                            .cursor_pointer()
                            .tooltip(tip(t("dialogs.groups.colour")))
                            .child(parts::swatch(chosen(colour), false, cx).size(px(24.)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(Dialog::Groups(d)) = &mut this.dialog {
                                    d.colour += 1;
                                }
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1().child(boxed(&d.name, window, cx)))
                    .child(
                        parts::btn("group-add", t("common.add"), Kind::Primary, cx).on_click(
                            cx.listener(move |this, _, _, cx| {
                                let Some(Dialog::Groups(d)) = &this.dialog else {
                                    return;
                                };
                                let name = text_of(&d.name, cx);
                                if name.is_empty() {
                                    return;
                                }
                                let field = d.name.clone();
                                let color = Some(COLOURS[d.colour % COLOURS.len()].to_owned());
                                this.act(&k, Action::GroupCreate { name, color }, Acting::Other);
                                field.update(cx, |f, cx| f.clear(cx));
                                cx.notify();
                            }),
                        ),
                    ),
                cx,
            ))
            .child(
                parts::btn(
                    "access-defaults",
                    t("dialogs.accessDefaults"),
                    Kind::Plain,
                    cx,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    let d = ChannelSettings::new(this, k2.clone(), String::new(), window, cx);
                    this.open(Dialog::ChannelSettings(d), cx);
                })),
            )
            .into_any_element()
    }

    fn channel_settings_view(
        &mut self,
        d: &ChannelSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let th = theme(cx).clone();
        let key = d.server.clone();
        let Some(state) = self.server(&key).and_then(|s| s.state.as_ref()) else {
            return div().into_any_element();
        };
        let defaults = d.channel.is_empty();
        let channel = state.channel(&d.channel).cloned();
        let kind = channel.as_ref().map_or(ChannelKind::Text, |c| c.kind);
        let title = match &channel {
            Some(c) => tp("dialogs.channel.title", &[("name", &cut(&c.name, 48))]),
            None => t("dialogs.accessDefaults"),
        };
        let perms: Vec<(&str, &str)> = match kind {
            ChannelKind::Voice => vec![
                ("view", "dialogs.perm.view"),
                ("speak", "dialogs.perm.speak"),
                ("share", "dialogs.perm.share"),
            ],
            _ => vec![
                ("view", "dialogs.perm.view"),
                ("send", "dialogs.perm.send"),
                ("react", "dialogs.perm.react"),
                ("mention_everyone", "dialogs.perm.mentionEveryone"),
                ("attach", "dialogs.perm.attach"),
            ],
        };
        let subject_name = |s: &str| -> String {
            if s == "r:mod" {
                t("dialogs.acl.modsAndUp")
            } else if let Some(g) = s.strip_prefix("g:") {
                let name = state
                    .groups
                    .iter()
                    .find(|x| x.id == g)
                    .map(|x| cut(&x.name, 32))
                    .unwrap_or_else(|| t("core.acl.deletedGroup"));
                tp("dialogs.acl.group", &[("name", &name)])
            } else if let Some(u) = s.strip_prefix("u:") {
                cut(&state.name_of(u), 32)
            } else {
                cut(s, 32)
            }
        };
        let mut body = div()
            .id("chan-settings")
            .flex()
            .flex_col()
            .gap(S4)
            .max_h(px(640.))
            .overflow_y_scroll();
        body = body.child(self.title(title, cx));
        if !defaults {
            let (k, c) = (key.clone(), d.channel.clone());
            let (k2, c2) = (key.clone(), d.channel.clone());
            body = body
                .child(parts::field(
                    t("common.name"),
                    boxed(&d.name, window, cx),
                    cx,
                ))
                .child(parts::field(
                    t("dialogs.channel.topic"),
                    boxed(&d.topic, window, cx),
                    cx,
                ))
                .child(
                    div()
                        .flex()
                        .gap(S2)
                        .child(
                            parts::btn("chan-save", t("common.save"), Kind::Primary, cx).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    let Some(Dialog::ChannelSettings(d)) = &this.dialog else {
                                        return;
                                    };
                                    let (name, topic) =
                                        (text_of(&d.name, cx), text_of(&d.topic, cx));
                                    this.act(
                                        &k,
                                        Action::ChannelUpdate {
                                            id: c.clone(),
                                            name: Some(name).filter(|n| !n.is_empty()),
                                            topic: Some(topic),
                                            position: None,
                                        },
                                        Acting::Other,
                                    );
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            parts::btn("chan-up", t("dialogs.channel.moveUp"), Kind::Plain, cx)
                                .on_click(cx.listener({
                                    let (k, c) = (k2.clone(), c2.clone());
                                    move |this, _, _, cx| this.move_channel(&k, &c, -1, cx)
                                })),
                        )
                        .child(
                            parts::btn("chan-down", t("dialogs.channel.moveDown"), Kind::Plain, cx)
                                .on_click(cx.listener({
                                    let (k, c) = (k2.clone(), c2.clone());
                                    move |this, _, _, cx| this.move_channel(&k, &c, 1, cx)
                                })),
                        ),
                );
        }
        body = body
            .child(div().text_size(FS_L).child(t("dialogs.acl.heading")))
            .child(parts::hint(t("dialogs.acl.hint"), cx));
        let lists = d.lists.clone().unwrap_or_default();
        let defaults_lists = lists.clone();
        for (perm, label) in perms {
            let list = lists.get(perm);
            let summary = match list {
                Some(subjects) => subjects
                    .iter()
                    .map(|s| subject_name(s))
                    .collect::<Vec<_>>()
                    .join(", "),
                None => {
                    let _ = &defaults_lists;
                    if perm == "mention_everyone" {
                        t("dialogs.acl.modsAndUp")
                    } else {
                        t("dialogs.acl.everyone")
                    }
                }
            };
            let editing = d
                .editing
                .as_ref()
                .filter(|(p, _)| p == perm)
                .map(|(_, chosen)| chosen.clone());
            let mut row = div()
                .flex()
                .flex_col()
                .gap(S2)
                .p(S3)
                .rounded(RADIUS)
                .bg(th.fill)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(S2)
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .child(t(label))
                                .child(parts::hint(summary, cx)),
                        )
                        .when(editing.is_none(), |r| {
                            let (p, current) = (perm.to_owned(), list.cloned().unwrap_or_default());
                            r.child(
                                parts::small_btn(
                                    SharedString::from(format!("acl-change-{perm}")),
                                    t("dialogs.acl.change"),
                                    Kind::Plain,
                                    cx,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        if let Some(Dialog::ChannelSettings(d)) = &mut this.dialog {
                                            d.editing = Some((p.clone(), current.clone()));
                                        }
                                        cx.notify();
                                    },
                                )),
                            )
                        }),
                );
            if let Some(chosen) = editing {
                let mut subjects: Vec<String> = vec!["r:mod".into()];
                subjects.extend(state.groups.iter().take(64).map(|g| format!("g:{}", g.id)));
                let mut people: Vec<_> = state
                    .members
                    .values()
                    .take(500)
                    .map(|m| (m.name.to_lowercase(), format!("u:{}", m.id)))
                    .collect();
                people.sort();
                subjects.extend(people.into_iter().map(|(_, s)| s).take(200));
                let mut picker = div()
                    .id(SharedString::from(format!("acl-pick-{perm}")))
                    .flex()
                    .flex_col()
                    .gap(S1)
                    .max_h(px(220.))
                    .overflow_y_scroll();
                for s in subjects {
                    let on = chosen.contains(&s);
                    let s2 = s.clone();
                    picker = picker.child(
                        parts::check(
                            SharedString::from(format!("acl-{perm}-{s}")),
                            subject_name(&s),
                            on,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(Dialog::ChannelSettings(d)) = &mut this.dialog
                                && let Some((_, chosen)) = &mut d.editing
                            {
                                if on {
                                    chosen.retain(|c| *c != s2);
                                } else if chosen.len() < 500 {
                                    chosen.push(s2.clone());
                                }
                            }
                            cx.notify();
                        })),
                    );
                }
                let (k, c, p) = (key.clone(), d.channel.clone(), perm.to_owned());
                let (k2, c2, p2) = (k.clone(), c.clone(), p.clone());
                row = row.child(picker).child(
                    div()
                        .flex()
                        .gap(S2)
                        .child(
                            parts::small_btn("acl-cancel", t("common.cancel"), Kind::Quiet, cx)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(Dialog::ChannelSettings(d)) = &mut this.dialog {
                                        d.editing = None;
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(
                            parts::small_btn(
                                "acl-default",
                                t("dialogs.acl.useDefault"),
                                Kind::Plain,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.act(
                                        &k,
                                        Action::AclSet {
                                            channel: c.clone(),
                                            perm: p.clone(),
                                            subjects: None,
                                        },
                                        Acting::Other,
                                    );
                                    if let Some(Dialog::ChannelSettings(d)) = &mut this.dialog {
                                        d.editing = None;
                                    }
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            parts::small_btn(
                                "acl-only",
                                t("dialogs.acl.onlyThese"),
                                Kind::Primary,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let chosen = match &this.dialog {
                                        Some(Dialog::ChannelSettings(d)) => d
                                            .editing
                                            .as_ref()
                                            .map(|(_, c)| c.clone())
                                            .unwrap_or_default(),
                                        _ => return,
                                    };
                                    this.act(
                                        &k2,
                                        Action::AclSet {
                                            channel: c2.clone(),
                                            perm: p2.clone(),
                                            subjects: Some(chosen),
                                        },
                                        Acting::Other,
                                    );
                                    if let Some(Dialog::ChannelSettings(d)) = &mut this.dialog {
                                        d.editing = None;
                                    }
                                    cx.notify();
                                },
                            )),
                        ),
                );
            }
            body = body.child(row);
        }
        body.into_any_element()
    }

    /// Swaps a channel with its neighbour of the same kind.
    fn move_channel(&mut self, key: &str, channel: &str, by: i64, cx: &mut Context<Self>) {
        let Some(state) = self.server(key).and_then(|s| s.state.as_ref()) else {
            return;
        };
        let Some(c) = state.channel(channel) else {
            return;
        };
        let same: Vec<_> = state
            .channels_of(c.kind)
            .map(|c| (c.id.clone(), c.position))
            .collect();
        let Some(at) = same.iter().position(|(id, _)| id == channel) else {
            return;
        };
        let Some(other) = same
            .get((at as i64 + by).clamp(0, same.len() as i64 - 1) as usize)
            .cloned()
        else {
            return;
        };
        if other.0 == channel {
            return;
        }
        let mine = same[at].1;
        let (mut a, mut b) = (other.1, mine);
        if a == b {
            a = mine + by;
            b = mine;
        }
        self.act(
            key,
            Action::ChannelUpdate {
                id: channel.to_owned(),
                name: None,
                topic: None,
                position: Some(a),
            },
            Acting::Other,
        );
        self.act(
            key,
            Action::ChannelUpdate {
                id: other.0,
                name: None,
                topic: None,
                position: Some(b),
            },
            Acting::Other,
        );
        cx.notify();
    }

    fn server_settings_view(
        &mut self,
        d: &ServerSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = d.server.clone();
        let has_avatar = self.server(&key).is_some_and(|s| s.has("avatar"));
        let has_sound = self.server(&key).is_some_and(|s| s.has("sound"));
        let (k1, k2, k3) = (key.clone(), key.clone(), key.clone());
        let mut body = div()
            .flex()
            .flex_col()
            .gap(S4)
            .child(self.title(t("dialogs.serverSettings.title"), cx));
        if has_avatar {
            body = body.child(parts::field(
                t("dialogs.serverSettings.picture"),
                div()
                    .flex()
                    .gap(S2)
                    .child(
                        parts::btn(
                            "icon-choose",
                            t("dialogs.serverSettings.choosePicture"),
                            Kind::Plain,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.choose_picture(super::settings::PictureFor::Server(k1.clone()), cx)
                        })),
                    )
                    .child(
                        parts::btn("icon-remove", t("common.remove"), Kind::Quiet, cx).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.send(Cmd::Request {
                                    server: k2.clone(),
                                    request: Request::SetIcon { data: None },
                                });
                                cx.notify();
                            }),
                        ),
                    ),
                cx,
            ));
        }
        body = body.child(parts::field(
            t("common.name"),
            div()
                .flex()
                .gap(S2)
                .child(div().flex_1().child(boxed(&d.name, window, cx)))
                .child(
                    parts::btn("server-rename", t("common.save"), Kind::Primary, cx).on_click(
                        cx.listener(move |this, _, _, cx| {
                            let Some(Dialog::ServerSettings(d)) = &this.dialog else {
                                return;
                            };
                            let name = text_of(&d.name, cx);
                            if !name.is_empty() {
                                this.act(
                                    &k3,
                                    Action::ServerUpdate {
                                        name: Some(name),
                                        invites_by: None,
                                    },
                                    Acting::Other,
                                );
                            }
                            cx.notify();
                        }),
                    ),
                ),
            cx,
        ));
        // Tables for games: the owner and admins, where the server lets them
        // be switched (`table_switch`), as in the web client.
        let tables = self
            .server(&key)
            .filter(|s| s.can_manage() && s.has("table_switch"))
            .map(|s| s.has("table"));
        if let Some(on) = tables {
            let k = key.clone();
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(S1)
                    .child(
                        parts::check("tables-switch", t("dialogs.serverSettings.tables"), on, cx)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.act(&k, Action::Tables { on: !on }, Acting::Other);
                                cx.notify();
                            })),
                    )
                    .child(parts::hint(t("dialogs.serverSettings.tablesNote"), cx)),
            );
        }
        if has_sound {
            let mut row = div().flex().gap(S4);
            for (i, label) in [
                t("dialogs.sound.members"),
                t("dialogs.sound.mods"),
                t("dialogs.sound.admins"),
            ]
            .into_iter()
            .enumerate()
            {
                let value = d.slots[i];
                row = row.child(parts::field(
                    label,
                    div()
                        .flex()
                        .items_center()
                        .gap(S1)
                        .child(
                            parts::small_btn(
                                SharedString::from(format!("slot-{i}-less")),
                                "−",
                                Kind::Plain,
                                cx,
                            )
                            .on_click(cx.listener(move |this, _, _, cx| this.slot(i, -1, cx))),
                        )
                        .child(
                            div()
                                .w(px(28.))
                                .flex()
                                .justify_center()
                                .child(SharedString::from(value.to_string())),
                        )
                        .child(
                            parts::small_btn(
                                SharedString::from(format!("slot-{i}-more")),
                                "+",
                                Kind::Plain,
                                cx,
                            )
                            .on_click(cx.listener(move |this, _, _, cx| this.slot(i, 1, cx))),
                        ),
                    cx,
                ));
            }
            body = body.child(parts::field(t("dialogs.sound.lead"), row, cx));
        }
        body.into_any_element()
    }

    fn slot(&mut self, i: usize, by: i32, cx: &mut Context<Self>) {
        let Some(Dialog::ServerSettings(d)) = &mut self.dialog else {
            return;
        };
        d.slots[i] = (d.slots[i] as i32 + by).clamp(0, 64) as u32;
        let [member, moderator, admin] = d.slots;
        let server = d.server.clone();
        self.send(Cmd::Request {
            server,
            request: Request::SoundSlots {
                member,
                moderator,
                admin,
            },
        });
        cx.notify();
    }

    fn files_view(
        &mut self,
        d: &FileBrowser,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let th = theme(cx).clone();
        let key = d.server.clone();
        let Some(s) = self.server(&key) else {
            return div().into_any_element();
        };
        let Some(state) = &s.state else {
            return div().into_any_element();
        };
        let me = state.me.clone();
        let title = match s.storage {
            Some(st) => tp(
                "files.titleUsage",
                &[
                    ("used", &super::chat::size(st.used.max(0) as u64)),
                    ("quota", &super::chat::size(st.quota.max(0) as u64)),
                ],
            ),
            None => t("files.title"),
        };
        let channels: Vec<(String, String)> = state
            .channels_of(ChannelKind::Text)
            .filter(|c| c.can("manage_messages"))
            .take(200)
            .map(|c| (c.id.clone(), cut(&c.name, 48)))
            .collect();
        // Folders of this channel, as the files name them.
        let mut folders: Vec<String> = vec!["/".into()];
        for e in &d.entries {
            let mut path = String::new();
            for part in e
                .folder
                .trim_matches('/')
                .split('/')
                .filter(|p| !p.is_empty())
                .take(8)
            {
                path.push('/');
                path.push_str(part);
                if !folders.contains(&path) {
                    folders.push(path.clone());
                }
            }
        }
        for m in &d.made {
            let mut path = String::new();
            for part in m.trim_matches('/').split('/').filter(|p| !p.is_empty()) {
                path.push('/');
                path.push_str(part);
                if !folders.contains(&path) {
                    folders.push(path.clone());
                }
            }
        }
        // Name by name: sorting whole strings would put `/a-b` between `/a`
        // and `/a/b`.
        folders.sort_by(|a, b| a.split('/').cmp(b.split('/')));
        let can_upload = d.channel.as_deref().is_some_and(|c| {
            state.channel(c).is_some_and(|c| c.can("attach"))
                && self.server(&key).is_some_and(|s| s.has("files"))
        });
        let mut tree = div()
            .id("file-tree")
            .w(px(220.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(2.))
            .overflow_y_scroll();
        for (id, name) in channels {
            let active = d.channel.as_deref() == Some(id.as_str());
            let (k, c) = (key.clone(), id.clone());
            tree = tree.child(
                parts::menu_item(
                    SharedString::from(format!("ft-{id}")),
                    Some("hash"),
                    name,
                    false,
                    cx,
                )
                .when(active, |r| r.bg(th.fill_hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.send(Cmd::Request {
                        server: k.clone(),
                        request: Request::FilesList { channel: c.clone() },
                    });
                    if let Some(Dialog::Files(d)) = &mut this.dialog {
                        if d.channel.as_deref() == Some(c.as_str()) {
                            d.go("/".into());
                        } else {
                            d.channel = Some(c.clone());
                            d.folder = "/".into();
                            d.entries.clear();
                            d.made.clear();
                            d.ask = None;
                        }
                    }
                    cx.notify();
                })),
            );
            if active {
                for f in folders.iter().filter(|f| f.as_str() != "/") {
                    let depth = f.matches('/').count();
                    let f2 = f.clone();
                    let chosen = d.folder == *f;
                    tree = tree.child(
                        parts::menu_item(
                            SharedString::from(format!("ff-{f}")),
                            Some("file"),
                            f.rsplit('/').next().unwrap_or("").to_owned(),
                            false,
                            cx,
                        )
                        .pl(px(12.0 + 12.0 * depth as f32))
                        .when(chosen, |r| r.bg(th.fill_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(Dialog::Files(d)) = &mut this.dialog {
                                d.go(f2.clone());
                            }
                            cx.notify();
                        })),
                    );
                }
            }
        }
        let mut entries: Vec<&FileEntry> = d
            .entries
            .iter()
            .filter(|e| folder_of(&e.folder) == d.folder)
            .collect();
        match d.sort {
            1 => entries.sort_by_key(|e| std::cmp::Reverse(e.size)),
            2 => entries.sort_by_key(|e| std::cmp::Reverse(e.ts)),
            3 => entries.sort_by_key(|e| state.name_of(&e.uploader).to_lowercase()),
            _ => entries.sort_by_key(|e| e.name.to_lowercase()),
        }
        let mut sorts = parts::seg(cx);
        for (i, label) in [
            t("common.name"),
            t("files.size"),
            t("files.date"),
            t("files.from"),
        ]
        .into_iter()
        .enumerate()
        {
            sorts = sorts.child(
                parts::seg_option(
                    SharedString::from(format!("sort-{i}")),
                    label,
                    d.sort == i as u8,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(Dialog::Files(d)) = &mut this.dialog {
                        d.sort = i as u8;
                    }
                    cx.notify();
                })),
            );
        }
        let mut list = div()
            .id("file-list")
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(S1)
            .overflow_y_scroll();
        let subfolders: Vec<String> = folders
            .iter()
            .filter(|f| {
                f.as_str() != "/"
                    && f.rsplit_once('/')
                        .map(|(p, _)| if p.is_empty() { "/" } else { p })
                        == Some(d.folder.as_str())
            })
            .cloned()
            .collect();
        let uploads: Vec<(String, Progress)> = self
            .attachments
            .iter()
            .filter(|a| {
                a.server == key
                    && d.channel.as_deref() == Some(a.channel.as_str())
                    && a.dir.as_deref() == Some(d.folder.as_str())
            })
            .map(|a| (a.name.clone(), a.progress.clone()))
            .collect();
        for f in &subfolders {
            let f2 = f.clone();
            list = list.child(
                parts::menu_item(
                    SharedString::from(format!("fsub-{f}")),
                    None,
                    format!("▸ {}", cut(f.rsplit('/').next().unwrap_or(""), 64)),
                    false,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(Dialog::Files(d)) = &mut this.dialog {
                        d.go(f2.clone());
                    }
                    cx.notify();
                })),
            );
        }
        for (name, progress) in &uploads {
            let state = match progress {
                Progress::Sending { sent, total } if *total > 0 => {
                    format!("{} %", sent.saturating_mul(100) / total)
                }
                _ => "…".into(),
            };
            list = list.child(
                div()
                    .flex()
                    .gap(S3)
                    .p(S2)
                    .child(icon("upload", px(18.), th.text_3))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(SharedString::from(cut(name, 120))),
                    )
                    .child(parts::hint(state, cx)),
            );
        }
        if entries.is_empty() && subfolders.is_empty() && uploads.is_empty() {
            list = list.child(parts::hint(
                if d.folder != "/" {
                    t("files.emptyFolder")
                } else {
                    t("files.noneHere")
                },
                cx,
            ));
        }
        for e in entries.into_iter().take(2000) {
            let uploader_rank = state.members.get(&e.uploader).map(|m| m.role);
            let may = e.uploader == me.id || uploader_rank.is_none_or(|r| r < me.role);
            let from = place_of(e);
            let (e_rename, e_move) = (e.clone(), e.clone());
            let (k, hash, name) = (key.clone(), e.hash.clone(), e.name.clone());
            let (k2, file, from2, name2) =
                (key.clone(), e.id.clone(), from.clone(), e.name.clone());
            let (channel, msg) = (d.channel.clone().unwrap_or_default(), e.msg.clone());
            let k3 = key.clone();
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(S3)
                    .p(S2)
                    .rounded(RADIUS_S)
                    .bg(th.fill)
                    .child(icon("file", px(18.), th.text_3))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(SharedString::from(cut(&e.name, 120))),
                            )
                            .child(parts::hint(
                                format!(
                                    "{} · {} · {}",
                                    super::chat::size(e.size.max(0) as u64),
                                    time::full(e.ts),
                                    cut(&state.name_of(&e.uploader), 32)
                                ),
                                cx,
                            )),
                    )
                    .child(
                        parts::icon_btn(
                            SharedString::from(format!("fdl-{}", e.id)),
                            "download",
                            false,
                            cx,
                        )
                        .tooltip(tip(t("files.download")))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.rows_for =
                                this.rows_for.clone().or(Some((k.clone(), String::new())));
                            this.save_file(hash.clone(), name.clone(), cx);
                        })),
                    )
                    .child(
                        parts::icon_btn(
                            SharedString::from(format!("fshow-{}", e.id)),
                            "eye",
                            false,
                            cx,
                        )
                        .tooltip(tip(t("files.showInChat")))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.dialog = None;
                            this.go_to(k3.clone(), cx);
                            this.jump(&k3, &channel, &msg, cx);
                            cx.notify();
                        })),
                    )
                    .when(may, |r| {
                        r.child(
                            parts::icon_btn(
                                SharedString::from(format!("fren-{}", e.id)),
                                "pencil",
                                false,
                                cx,
                            )
                            .tooltip(tip(t("files.renameTitle")))
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.files_ask(FileAsk::Rename(e_rename.clone()), window, cx);
                                },
                            )),
                        )
                        .child(
                            parts::icon_btn(
                                SharedString::from(format!("fmove-{}", e.id)),
                                "file",
                                false,
                                cx,
                            )
                            .tooltip(tip(t("files.moveTo")))
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.files_ask(FileAsk::Move(e_move.clone()), window, cx);
                                },
                            )),
                        )
                        .child(
                            parts::icon_btn(
                                SharedString::from(format!("fdel-{}", e.id)),
                                "trash",
                                false,
                                cx,
                            )
                            .tooltip(tip(t("common.delete")))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let confirm = Confirm {
                                        title: tp(
                                            "files.deleteTitle",
                                            &[("name", &cut(&name2, 64))],
                                        ),
                                        body: t("files.deleteHint"),
                                        action: t("common.delete"),
                                        danger: true,
                                        then: Then::DeleteFile {
                                            server: k2.clone(),
                                            file: file.clone(),
                                            name: from2.clone(),
                                        },
                                    };
                                    this.open(Dialog::Confirm(confirm), cx);
                                },
                            )),
                        )
                    }),
            );
        }
        let path = d
            .channel
            .as_deref()
            .and_then(|c| state.channel(c))
            .map(|c| format!("#{} {}", cut(&c.name, 48), cut(&d.folder, 120)))
            .unwrap_or_default();
        let mut top = div().flex().items_center().gap(S2).child(sorts).child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_color(th.text_3)
                .child(SharedString::from(path)),
        );
        if d.channel.is_some() {
            top = top.child(
                parts::small_btn("files-new-folder", t("files.newFolder"), Kind::Plain, cx)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.files_ask(FileAsk::Folder(None), window, cx)
                    })),
            );
        }
        if can_upload {
            top = top.child(
                parts::small_btn("files-upload", t("files.upload"), Kind::Plain, cx)
                    .on_click(cx.listener(|this, _, _, cx| this.files_upload_pick(cx))),
            );
        }
        let ask = d
            .ask
            .as_ref()
            .map(|a| self.files_ask_view(&a.0, &a.1, &folders, d, window, cx));
        div()
            .flex()
            .flex_col()
            .gap(S4)
            .h(px(600.))
            .child(self.title(title, cx))
            .child(top)
            .children(ask)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .gap(S4)
                    .child(tree)
                    .child(list),
            )
            .into_any_element()
    }

    fn picture_view(&mut self, wanted: &Wanted, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let picture = self.picture(wanted.clone());
        let size = self.picture_size(wanted);
        let name = match wanted {
            Wanted::Original { name, .. } => cut(name, 80),
            _ => String::new(),
        };
        let (w, h) = match size {
            Some((w, h)) => {
                let scale = (860.0 / w as f32).min(620.0 / h as f32).min(1.0);
                (w as f32 * scale, h as f32 * scale)
            }
            None => (400.0, 300.0),
        };
        div()
            .flex()
            .flex_col()
            .gap(S3)
            .child(self.title(name, cx))
            .child(
                div()
                    .w_full()
                    .h(px(h.max(120.)))
                    .bg(th.media)
                    .rounded(RADIUS)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(match picture {
                        Some(p) => img(p).w(px(w)).h(px(h)).into_any_element(),
                        None => div()
                            .text_color(th.on_media)
                            .child(t("chat.loading"))
                            .into_any_element(),
                    }),
            )
            .into_any_element()
    }

    /// What stands where a channel would: adding a server, connecting,
    /// a server that wants an invite, one that cannot be reached.
    pub(super) fn conn_state(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let th = theme(cx).clone();
        let center = div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(S4)
            .p(S6);
        let Some(s) = self.active_server() else {
            return center
                .child(
                    div()
                        .text_color(th.text_2)
                        .child(t("sidebar.conn.addToBegin")),
                )
                .child(
                    parts::btn("conn-add", t("sidebar.addServer"), Kind::Primary, cx).on_click(
                        cx.listener(|this, _, window, cx| {
                            let d = AddServer::new(window, cx);
                            this.open(Dialog::AddServer(d), cx);
                        }),
                    ),
                );
        };
        let key = s.key.clone();
        let name = s.name();
        match s.status.clone() {
            ConnStatus::Online => center.child(
                div()
                    .text_color(th.text_2)
                    .child(t("sidebar.conn.noChannels")),
            ),
            ConnStatus::Connecting | ConnStatus::Reconnecting => center.child(
                div()
                    .text_color(th.text_2)
                    .child(tp("sidebar.conn.connecting", &[("name", &name)])),
            ),
            ConnStatus::Offline(why) => center
                .child(
                    div()
                        .text_color(th.text_2)
                        .child(tp("sidebar.conn.offline", &[("name", &name)])),
                )
                .child(parts::hint(cut(&why, 300), cx))
                .child(
                    parts::btn("conn-try-now", t("sidebar.conn.tryNow"), Kind::Plain, cx).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.send(Cmd::Retry {
                                server: key.clone(),
                                trust: false,
                                invite: None,
                            });
                            cx.notify();
                        }),
                    ),
                ),
            ConnStatus::NeedsInvite => {
                let k = key.clone();
                center
                    .child(
                        div()
                            .text_color(th.text_2)
                            .child(t("sidebar.conn.inviteOnly")),
                    )
                    .child(
                        parts::btn("conn-join", t("sidebar.conn.join"), Kind::Primary, cx)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let d = AddServer::new(window, cx);
                                let k = k.clone();
                                d.address.update(cx, |f, cx| f.set_text(&k, cx));
                                let focus = d.invite.read(cx).focus_handle(cx);
                                window.focus(&focus);
                                this.open(Dialog::AddServer(d), cx);
                            })),
                    )
            }
            ConnStatus::Failed { why, changed } => {
                let (k1, k2) = (key.clone(), key.clone());
                center
                    .child(
                        div()
                            .max_w(px(480.))
                            .text_color(th.danger)
                            .child(if changed {
                                t("core.conn.identityChanged")
                            } else {
                                cut(&why, 300)
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(S2)
                            .child(
                                parts::btn(
                                    "conn-retry",
                                    t("sidebar.conn.tryAgain"),
                                    Kind::Plain,
                                    cx,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.send(Cmd::Retry {
                                            server: k1.clone(),
                                            trust: false,
                                            invite: None,
                                        });
                                        cx.notify();
                                    },
                                )),
                            )
                            .when(changed, |d| {
                                d.child(
                                    parts::btn(
                                        "conn-trust",
                                        t("sidebar.conn.trustIdentity"),
                                        Kind::Danger,
                                        cx,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.send(Cmd::Retry {
                                                server: k2.clone(),
                                                trust: true,
                                                invite: None,
                                            });
                                            cx.notify();
                                        },
                                    )),
                                )
                            }),
                    )
            }
        }
    }
}

/// A folder as `/a/b`, `/` for the top.
fn folder_of(folder: &str) -> String {
    let inner = folder.trim_matches('/');
    if inner.is_empty() {
        "/".into()
    } else {
        format!("/{inner}")
    }
}

/// What an entry of the audit log says, in words.
fn describe(e: &AuditEntry, name_of: &dyn Fn(&str) -> String) -> String {
    let Ok(action) = serde_json::from_str::<serde_json::Value>(&e.act) else {
        return String::new();
    };
    let s = |k: &str| {
        action
            .get(k)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned()
    };
    let user = || name_of(&s("user"));
    let reason = s("reason");
    let with = |plain: &str, why: &str, p: &[(&str, &str)]| {
        if reason.is_empty() {
            tp(plain, p)
        } else {
            let mut all = p.to_vec();
            let r = cut(&reason, 200);
            all.push(("reason", &r));
            tp(why, &all)
        }
    };
    match s("k").as_str() {
        "leave" => t("dialogs.audit.leave"),
        "role" => tp(
            "dialogs.audit.role",
            &[("name", &user()), ("role", &s("role"))],
        ),
        "timeout" => match action.get("until").and_then(|v| v.as_i64()) {
            Some(until) => with(
                "dialogs.audit.timeout",
                "dialogs.audit.timeoutReason",
                &[("name", &user()), ("date", &time::full(until))],
            ),
            None => tp("dialogs.audit.timeoutEnded", &[("name", &user())]),
        },
        "kick" => with(
            "dialogs.audit.kick",
            "dialogs.audit.kickReason",
            &[("name", &user())],
        ),
        "ban" if action.get("purge").is_some() => with(
            "dialogs.audit.banPurge",
            "dialogs.audit.banPurgeReason",
            &[("name", &user())],
        ),
        "ban" => with(
            "dialogs.audit.ban",
            "dialogs.audit.banReason",
            &[("name", &user())],
        ),
        "unban" => tp("dialogs.audit.unban", &[("name", &user())]),
        "voice_mute" if action.get("on").and_then(|v| v.as_bool()) == Some(true) => {
            tp("dialogs.audit.voiceMuted", &[("name", &user())])
        }
        "voice_mute" => tp("dialogs.audit.voiceUnmuted", &[("name", &user())]),
        "voice_kick" => tp("dialogs.audit.voiceKick", &[("name", &user())]),
        "invite_create" => t("dialogs.audit.inviteCreate"),
        "invite_revoke" => t("dialogs.audit.inviteRevoke"),
        "channel_create" => match s("kind").as_str() {
            "text" => tp(
                "dialogs.audit.channelText",
                &[("name", &cut(&s("name"), 48))],
            ),
            "voice" => tp(
                "dialogs.audit.channelVoice",
                &[("name", &cut(&s("name"), 48))],
            ),
            kind => tp(
                "dialogs.audit.channelOther",
                &[("kind", &cut(kind, 16)), ("name", &cut(&s("name"), 48))],
            ),
        },
        "channel_delete" => t("dialogs.audit.channelDelete"),
        "server_update" if action.get("name").is_some() => tp(
            "dialogs.audit.renameServer",
            &[("server", &cut(&s("name"), 32))],
        ),
        "server_update" => tp(
            "dialogs.audit.invitesBy",
            &[("who", &cut(&s("invites_by"), 16))],
        ),
        "file_move" => tp(
            "dialogs.audit.fileMove",
            &[
                ("from", &cut(&s("from"), 80)),
                ("to", &cut(&format!("{}/{}", s("folder"), s("name")), 80)),
            ],
        ),
        "file_delete" => tp(
            "dialogs.audit.fileDelete",
            &[("name", &cut(&s("name"), 80))],
        ),
        "message_delete" => match action.get("author").and_then(|v| v.as_str()) {
            Some(a) => tp("dialogs.audit.messageDelete", &[("name", &name_of(a))]),
            None => t("dialogs.audit.messageDeleteSomeone"),
        },
        other => cut(other, 32),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_and_folders_follow_the_servers_rule() {
        assert!(valid_file_name("map.png"));
        for bad in ["", ".", "..", "a/b", "a\\b", "a\nb", &"x".repeat(256)] {
            assert!(!valid_file_name(bad), "{bad:?}");
        }
        assert!(valid_folder("/"));
        assert!(valid_folder("/maps/old"));
        assert!(valid_folder(&format!("/{}", ["a"; 8].join("/"))));
        for bad in [
            "",
            "maps",
            "/maps/",
            "//",
            "/a/../b",
            &format!("/{}", ["a"; 9].join("/")),
            &format!("/{}", "x".repeat(65)),
        ] {
            assert!(!valid_folder(bad), "{bad:?}");
        }
        assert_eq!(join_folder("/", "maps"), "/maps");
        assert_eq!(join_folder("/maps", "old"), "/maps/old");
    }

    #[test]
    fn a_file_is_named_where_it_is() {
        let entry = |folder: &str| FileEntry {
            id: "f".into(),
            folder: folder.into(),
            name: "map.png".into(),
            hash: String::new(),
            thumb: None,
            size: 1,
            mime: String::new(),
            uploader: String::new(),
            ts: 0,
            msg: String::new(),
        };
        assert_eq!(place_of(&entry("/")), "/map.png");
        assert_eq!(place_of(&entry("")), "/map.png");
        assert_eq!(place_of(&entry("/maps")), "/maps/map.png");
    }

    #[test]
    fn a_new_folder_left_empty_is_let_go_of() {
        let mut d = FileBrowser::new("s".into(), Some("c".into()));
        d.made.push("/new".into());
        d.go("/new".into());
        d.made.push("/new/deeper".into());
        d.go("/new/deeper".into());
        // Going deeper keeps the folder above.
        assert!(d.made.contains(&"/new".to_string()));
        d.go("/".into());
        assert!(!d.made.contains(&"/new/deeper".to_string()));
    }
}
