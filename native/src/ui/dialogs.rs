//! What opens over the window (`Dialogs.svelte`, `Moderation.svelte`,
//! `ChannelSettings.svelte`, `FileBrowser.svelte`), the menus, and what
//! stands where a channel would when there is none.

use rune::{
    Align, Cursor, Cx, El, FileDialogOptions, PointerButton, PointerEvent, ScrollSpec, Side,
    TextEdit, Tx, col, el, row, text, text_input,
};
use schatter_core::wire::{
    Action, AuditEntry, Ban, ChannelKind, FileEntry, InviteInfo, Request, Role,
};

use schatter_core::State;

use super::i18n::{t, tn, tp};
use super::icons::icon;
use super::parts::{self, Kind, Named};
use super::theme::*;
use super::{Acting, Client, Dialog, MenuKind, cut, time};
use crate::fetch::Progress;
use crate::net::{Cmd, ConnStatus, Key};

/// Where a dialog's field is in the state, if the dialog is still open.
type Pick = fn(&mut Client) -> Option<&mut TextEdit>;

/// What a field holds, without the room around it.
fn trimmed(field: &TextEdit) -> String {
    field.text.trim().to_owned()
}

/// What a name's field says is wrong with it while it can still be
/// changed, if anything is: the web's rule and words (`names.rs`), at the
/// server's limit. Nothing for a field that holds nothing yet.
fn name_problem(field: &TextEdit, limit: usize) -> Option<String> {
    if field.text.trim().is_empty() {
        return None;
    }
    crate::names::error(&field.text, limit)
}

/// A button that cannot be pressed now: faded, with nothing to press.
fn faded(button: El, th: &Theme) -> El {
    button
        .disabled(true)
        .opacity(0.5)
        .hover_fill(th.accent)
        .cursor(Cursor::Default)
}

/// A dialog's field (`.input`): one line, of at most `max` characters.
fn boxed(
    field: &TextEdit,
    key: &str,
    placeholder: impl Into<String>,
    max: usize,
    pick: Pick,
    th: &Theme,
) -> El {
    parts::input(
        text_input(field, TEXT_M)
            .key(key)
            .single_line()
            .placeholder(placeholder, th.text_3)
            .on_edit(rune::edit_access(move |s: &mut Client| s.edit(pick)))
            .on_input_change(move |s: &mut Client, _tx| {
                parts::cap(s.edit(pick), max);
            }),
        th,
    )
}

// ---------------------------------------------------------------- state

/// Whose name it is, for how long it may be.
#[derive(Clone, Copy)]
pub enum NameOf {
    Person,
    Channel,
    Server,
}

pub struct AddServer {
    pub address: TextEdit,
    pub error: Option<String>,
}

impl AddServer {
    pub fn new() -> Self {
        let mut address = TextEdit::new("");
        address.focused = true;
        Self {
            address,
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
    /// A link was asked for and has not come.
    pub creating: bool,
    /// The link was copied: its button says so.
    pub copied: bool,
    /// The links made while the dialog is open, by what they were made
    /// with: choosing the same again shows the one there is.
    pub made: Vec<(InviteOptions, String)>,
}

/// What a link is made with: when it runs out, how often it works.
type InviteOptions = (Option<i64>, Option<u32>);

impl InviteDialog {
    /// The link came that was asked for.
    pub fn got(&mut self, code: String) {
        if !self.creating {
            return;
        }
        self.creating = false;
        if self.made.len() >= 12 {
            self.made.remove(0);
        }
        self.made.push(((self.expires, self.uses), code.clone()));
        self.code = Some(code);
    }

    /// Other options were chosen: the link made with them, or none yet.
    fn chose(&mut self) {
        self.creating = false;
        self.copied = false;
        let with = (self.expires, self.uses);
        self.code = self
            .made
            .iter()
            .rev()
            .find(|(options, _)| *options == with)
            .map(|(_, code)| code.clone());
    }
}

pub struct CreateChannel {
    pub server: Key,
    pub kind: ChannelKind,
    pub name: TextEdit,
}

impl CreateChannel {
    pub fn new(server: Key, kind: ChannelKind) -> Self {
        let mut name = TextEdit::new("");
        name.focused = true;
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
    pub reason: TextEdit,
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
            // The reason has the keys when the dialog opens.
            reason: {
                let mut reason = TextEdit::new("");
                reason.focused = true;
                reason
            },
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
    /// Where the server said to go on from for older entries, and what
    /// was last asked for from (`audit_from`).
    pub audit_next: Option<i64>,
    pub audit_asked: Option<i64>,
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
            audit_next: None,
            audit_asked: None,
        }
    }
}

pub struct Groups {
    pub server: Key,
    pub name: TextEdit,
    pub colour: usize,
}

const COLOURS: [&str; 8] = [
    "#5b8c5a", "#5a7a8c", "#8c5a7a", "#8c7a5a", "#6a5a8c", "#8c5a5a", "#5a8c84", "#7a8c5a",
];

impl Groups {
    pub fn new(server: Key) -> Self {
        Self {
            server,
            name: TextEdit::new(""),
            colour: 0,
        }
    }
}

pub struct ChannelSettings {
    pub server: Key,
    pub channel: String,
    pub name: TextEdit,
    pub topic: TextEdit,
    pub lists: Option<std::collections::BTreeMap<String, Vec<String>>>,
    /// The permission whose list is being changed, and what is chosen.
    pub editing: Option<(String, Vec<String>)>,
}

impl ChannelSettings {
    pub fn new(client: &mut Client, server: Key, channel: String) -> Self {
        let c = client
            .server(&server)
            .and_then(|s| s.state.as_ref())
            .and_then(|st| st.channel(&channel));
        let name = TextEdit::new(c.map_or("", |c| c.name.as_str()));
        let topic = TextEdit::new(c.map_or("", |c| c.topic.as_str()));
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
    pub name: TextEdit,
    pub slots: [u32; 3],
}

impl ServerSettings {
    pub fn new(client: &mut Client, server: Key) -> Self {
        let s = client.server(&server);
        let mut name = TextEdit::new(
            s.and_then(|s| s.state.as_ref())
                .map_or("", |state| state.server.name.as_str()),
        );
        // The name has the keys when the dialog opens, as on the web.
        name.focused = true;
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
    pub ask: Option<Box<(FileAsk, TextEdit)>>,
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

/// What is typed where a server is added, as the web client reads it
/// (`parseServerAddress`): a bare host, an address, or a link that carries
/// an invite or a claim after `#`. The server's key, the invite, the claim.
pub(super) fn parse_address(input: &str) -> Option<(Key, Option<String>, Option<String>)> {
    let raw = input.trim();
    if raw.is_empty() {
        return None;
    }
    let (address, hash) = raw.split_once('#').unwrap_or((raw, ""));
    let schemed = address.split_once("://").is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    });
    let address = if schemed {
        address.to_owned()
    } else {
        // HTTPS, except where there is often no certificate to be had:
        // the core tells which, from the whole name.
        match schatter_core::Address::parse(address) {
            Ok(a) => format!("{}://{address}", if a.tls { "https" } else { "http" }),
            Err(_) => format!("https://{address}"),
        }
    };
    let key = crate::store::canonical(&address).ok()?;
    let (mut invite, mut claim) = (None, None);
    let hash = hash.strip_prefix('/').unwrap_or(hash);
    // shortcut: a code is taken as written, not percent-decoded as the
    // web does; decode here if codes ever hold more than letters and digits.
    for part in hash.split('&').take(8) {
        match part.split_once('=') {
            Some(("invite", v)) if !v.is_empty() => invite = Some(v.to_owned()),
            Some(("claim", v)) if !v.is_empty() => claim = Some(v.to_owned()),
            _ => {}
        }
    }
    Some((key, invite, claim))
}

/// The longest action of an audit entry that is kept, in bytes: what a
/// server signs for its log is a few fields, and a longer one is not shown.
const MAX_AUDIT_ACT: usize = 4096;

/// The most folders of a channel that are listed: a server may name one
/// for each of ten thousand files.
const MAX_FOLDERS: usize = 500;

/// Adds a folder and those above it to the ones known, up to `MAX_FOLDERS`.
fn add_folders(folders: &mut Vec<String>, folder: &str) {
    let mut path = String::new();
    for part in folder
        .trim_matches('/')
        .split('/')
        .filter(|p| !p.is_empty())
        .take(8)
    {
        if folders.len() >= MAX_FOLDERS {
            return;
        }
        path.push('/');
        path.push_str(part);
        if !folders.contains(&path) {
            folders.push(path.clone());
        }
    }
}

/// A number of sounds one more or less, between none and 64.
fn stepped(slots: u32, by: i32) -> u32 {
    (slots.min(64) as i32).saturating_add(by).clamp(0, 64) as u32
}

/// Where a file is, as the server names it in a move or a delete.
fn place_of(e: &FileEntry) -> String {
    let folder = folder_of(&e.folder);
    format!("{}/{}", if folder == "/" { "" } else { &folder }, e.name)
}

// ---------------------------------------------------------- behaviour

impl Client {
    pub(super) fn add_server_go(&mut self, tx: &mut Tx) {
        let Some(Dialog::AddServer(d)) = &mut self.dialog else {
            return;
        };
        let Some((key, invite, claim)) = parse_address(&d.address.text) else {
            // Nothing typed: the button is not to be pressed, and Enter does nothing.
            if !trimmed(&d.address).is_empty() {
                let address = d.address.text.split('#').next().unwrap_or("");
                d.error = Some(t(if schatter_core::Address::plain_http_refused(address) {
                    "core.add.httpsOnlyApp"
                } else {
                    "core.add.notAddress"
                }));
            }
            return;
        };
        // A server that is here and online is only gone to, as on the web:
        // connecting again would close its session first.
        let online = self
            .server(&key)
            .is_some_and(|s| s.status == ConnStatus::Online);
        if !online || invite.is_some() || claim.is_some() {
            self.send(Cmd::Connect {
                address: key.clone(),
                invite,
                claim,
            });
        }
        self.add_server(key.clone(), String::new());
        self.dialog = None;
        self.go_to(key, tx);
    }

    /// The invite typed where a server asks for one: a code, a link with
    /// one, or a claim.
    fn join_go(&mut self) {
        let (invite, claim) = super::split_code(&self.join.text);
        let Some(address) = self.active.clone() else {
            return;
        };
        if invite.is_none() && claim.is_none() {
            return;
        }
        self.join.clear();
        self.send(Cmd::Connect {
            address,
            invite,
            claim,
        });
    }

    fn confirmed(&mut self, tx: &mut Tx) {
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
            Then::Remove(server) => self.remove_server(&server, tx),
            Then::DeleteFile { server, file, name } => {
                self.act(&server, Action::FileDelete { file, name }, Acting::Other);
            }
        }
        self.focused = false;
    }

    pub(super) fn open_invite(&mut self, server: Key, tx: &mut Tx) {
        let d = InviteDialog {
            server: server.clone(),
            code: None,
            expires: Some(7 * 86400),
            uses: None,
            creating: false,
            copied: false,
            made: Vec::new(),
        };
        // Nothing is made by opening it: a link is one more way in, and
        // one more line in the audit log.
        self.open(Dialog::Invite(d), tx);
    }

    fn make_invite(&mut self) {
        let Some(Dialog::Invite(d)) = &mut self.dialog else {
            return;
        };
        d.code = None;
        d.creating = true;
        d.copied = false;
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

    /// How long a name may be on a server: what it says, or what servers
    /// allowed before they said (`limitOf`).
    pub(super) fn name_limit(&self, key: &str, what: NameOf) -> usize {
        let limits = self
            .server(key)
            .and_then(|s| s.state.as_ref())
            .map(|st| st.server.limits);
        match what {
            NameOf::Person => crate::names::limit(limits.map_or(0, |l| l.name), 32),
            NameOf::Channel => crate::names::limit(limits.map_or(0, |l| l.channel_name), 48),
            NameOf::Server => crate::names::limit(limits.map_or(0, |l| l.server_name), 48),
        }
    }

    /// How long one's own name may be: one name goes to every server, so the
    /// least any of them allows (`nameLimit`).
    pub(super) fn own_name_limit(&self) -> usize {
        self.servers
            .iter()
            .filter_map(|s| s.state.as_ref())
            .map(|st| crate::names::limit(st.server.limits.name, 32))
            .min()
            .unwrap_or(32)
    }

    pub(super) fn create_channel_go(&mut self, tx: &mut Tx) {
        let Some(Dialog::CreateChannel(d)) = &self.dialog else {
            return;
        };
        let limit = self.name_limit(&d.server, NameOf::Channel);
        let Some(name) = crate::names::sendable(&d.name.text, limit) else {
            return;
        };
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
        self.close(tx);
    }

    /// Asks for a name or a folder in the file browser.
    pub(super) fn files_ask(&mut self, ask: FileAsk, _tx: &mut Tx) {
        let Some(Dialog::Files(d)) = &mut self.dialog else {
            return;
        };
        let mut field = TextEdit::new(match &ask {
            FileAsk::Rename(f) => f.name.as_str(),
            _ => "",
        });
        // A list of folders to move into has no field to write in.
        field.focused = !matches!(ask, FileAsk::Move(_));
        d.ask = Some(Box::new((ask, field)));
        d.problem = None;
    }

    /// What was asked for, done: a file renamed or moved, a folder made.
    fn files_ask_go(&mut self, _tx: &mut Tx) {
        let Some(Dialog::Files(d)) = &mut self.dialog else {
            return;
        };
        let (Some((ask, field)), Some(_)) = (d.ask.as_deref().cloned(), d.channel.clone()) else {
            return;
        };
        let name = trimmed(&field);
        let server = d.server.clone();
        let action = match ask {
            FileAsk::Rename(f) => {
                if !valid_file_name(&name) {
                    d.problem = Some(t("files.badName"));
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
    }

    /// A file moved into a folder there is.
    fn files_move_to(&mut self, file: FileEntry, target: String, _tx: &mut Tx) {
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
    }

    fn files_ask_view(
        &self,
        ask: &FileAsk,
        field: &TextEdit,
        folders: &[String],
        d: &FileBrowser,
        _cx: &mut Cx<Client>,
    ) -> El {
        let th = &self.th;
        let panel = col().gap(S2).padding(S3).radius(RADIUS).fill(th.fill);
        let cancel = parts::small_btn("dlg-files-ask-cancel", t("common.cancel"), Kind::Quiet, th)
            .on_press(|s: &mut Client| {
                if let Some(Dialog::Files(d)) = &mut s.dialog {
                    d.ask = None;
                    d.problem = None;
                }
            });
        if let FileAsk::Move(f) = ask {
            let mut list = col()
                .key("dlg-files-move-list")
                .max_h(200.0)
                .scroll(ScrollSpec::default());
            for (i, target) in folders.iter().take(MAX_FOLDERS).enumerate() {
                let here = folder_of(&f.folder) == *target;
                let (file, to) = (f.clone(), target.clone());
                let item = parts::menu_item(
                    format!("dlg-files-move-to-{i}"),
                    Some("file"),
                    cut(target, 120),
                    false,
                    th,
                );
                list = list.child(if here {
                    item.opacity(0.5)
                } else {
                    item.on_press_tx(move |s: &mut Client, tx| {
                        s.files_move_to(file.clone(), to.clone(), tx)
                    })
                });
            }
            let file = f.clone();
            list = list.child(
                parts::menu_item(
                    "dlg-files-move-new",
                    Some("plus"),
                    t("files.newFolderMore"),
                    false,
                    th,
                )
                .on_press_tx(move |s: &mut Client, tx| {
                    s.files_ask(FileAsk::Folder(Some(file.clone())), tx)
                }),
            );
            return panel
                .child(
                    parts::words(
                        tp("files.moveTitle", &[("name", &cut(&f.name, 64))]),
                        th.text,
                    )
                    .wrap(),
                )
                .child(list)
                .child(row().justify_end().child(cancel));
        }
        let label = match ask {
            FileAsk::Rename(_) => t("files.renameTitle"),
            _ => t("files.newFolder"),
        };
        let field_label = match ask {
            FileAsk::Rename(_) => t("common.name"),
            _ => tp("files.nameInside", &[("folder", &cut(&d.folder, 80))]),
        };
        let field = boxed(
            field,
            "dlg-files-ask-field",
            field_label.clone(),
            255,
            |s| match &mut s.dialog {
                Some(Dialog::Files(d)) => d.ask.as_mut().map(|a| &mut a.1),
                _ => None,
            },
            th,
        )
        .on_submit(|s: &mut Client, tx| s.files_ask_go(tx));
        panel
            .child(parts::words(label, th.text).wrap())
            .child(parts::field(field_label, field, th))
            .children(d.problem.clone().map(|p| parts::error_text(p, th)))
            .child(
                row().justify_end().gap(S2).child(cancel).child(
                    parts::small_btn("dlg-files-prompt-ok", t("files.ok"), Kind::Primary, th)
                        .on_press_tx(|s: &mut Client, tx| s.files_ask_go(tx)),
                ),
            )
    }

    fn files_upload_pick(&mut self, tx: &mut Tx) {
        let Some(Dialog::Files(d)) = &self.dialog else {
            return;
        };
        let Some(channel) = d.channel.clone() else {
            return;
        };
        let (server, folder) = (d.server.clone(), d.folder.clone());
        tx.open_files(
            FileDialogOptions::default(),
            move |s: &mut Client, paths, tx| {
                if let Ok(Some(paths)) = paths {
                    s.upload_into(server, channel, folder, paths, tx);
                }
            },
        );
    }

    pub(super) fn open_files(&mut self, d: FileBrowser, tx: &mut Tx) {
        let channel = d.channel.clone().or_else(|| {
            let state = self.server(&d.server)?.state.as_ref()?;
            super::chat_channels(state)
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
        self.open(Dialog::Files(FileBrowser { channel, ..d }), tx);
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
            (
                Dialog::Moderation(d),
                Frame::Audit {
                    entries,
                    more,
                    next,
                },
            ) if d.server == key => {
                for e in entries.iter().take(200) {
                    if d.audit.len() < 5000 && !d.audit.iter().any(|a| a.seq == e.seq) {
                        // Each one kept is read as JSON whenever it is
                        // drawn: one too long is kept without what it
                        // says, so that "Older" still gets past it.
                        let mut kept = e.clone();
                        if kept.act.len() > MAX_AUDIT_ACT {
                            kept.act = String::new();
                        }
                        d.audit.push(kept);
                    }
                }
                d.audit.sort_by_key(|e| std::cmp::Reverse(e.seq));
                d.audit_more = *more;
                d.audit_next = *next;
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
    pub(super) fn menu_view(&self, cx: &mut Cx<Client>) -> Option<El> {
        let menu = self.menu.as_ref()?;
        let (x, y) = menu.at?;
        let items = self.menu_items(&menu.kind, cx);
        let mut popover = self.menu_popover(items, cx);
        // Someone's card, opened from a message: as wide as under their
        // row in the list of members, with the same room around it.
        if matches!(menu.kind, MenuKind::Member { .. }) {
            popover = popover.w(MEMBERS - S2 - S2).padding(S2);
        }
        // Nothing wide at the place itself, and the menu hung from it:
        // that keeps it eight pixels inside the window.
        Some(el().key("menu-at").absolute(x, y).child(popover.anchored(
            "menu-at",
            Side::Bottom,
            Align::Start,
            0.0,
        )))
    }

    fn menu_items(&self, kind: &MenuKind, cx: &mut Cx<Client>) -> Vec<El> {
        match kind {
            MenuKind::Server(key) => self.server_menu(key, cx),
            MenuKind::Member { server, user } => self.member_card(server, user, cx),
            MenuKind::Volume(user) => self.volume_menu(user, cx),
            MenuKind::Games(key) => self.games_menu(key, cx),
            MenuKind::Share => self.share_menu(cx),
            MenuKind::Inbox => self.inbox_panel(cx),
        }
    }

    fn menu_popover(&self, items: Vec<El>, _cx: &mut Cx<Client>) -> El {
        parts::popover(&self.th)
            .key("menu")
            .max_h(560.0)
            .scroll(ScrollSpec::default())
            .children(items)
            .raise()
            // Its own ground takes a press, so that none falls through it.
            .on_background_press(|_: &mut Client| {})
            // A press anywhere else closes it, and still does what it would.
            .on_any_press(
                |s: &mut Client, _: PointerButton, p: PointerEvent, _: &mut Tx| {
                    if p.x < 0.0 || p.y < 0.0 || p.x > p.w || p.y > p.h {
                        s.menu = None;
                    }
                },
            )
    }

    /// The menu `fits` asks for, if it is open and drawn in place: below
    /// the top of what opened it by `top`, from `left`, `width` wide, with
    /// `pad` around its items (`.server-menu`, `.card`, `.volume`).
    pub(super) fn menu_here(
        &self,
        fits: impl Fn(&MenuKind) -> bool,
        top: f32,
        left: f32,
        width: f32,
        pad: f32,
        cx: &mut Cx<Client>,
    ) -> Option<El> {
        let kind = &self
            .menu
            .as_ref()
            .filter(|m| m.at.is_none() && fits(&m.kind))?
            .kind;
        let items = self.menu_items(kind, cx);
        // shortcut: drawn inside what opened it, so a list that scrolls
        // cuts it at its own edge; hang it from the root (as `menu_view`
        // does) if a card or a volume is ever seen cut.
        Some(el().key("menu-here").absolute(left, top).child(
            self.menu_popover(items, cx).w(width).padding(pad).anchored(
                "menu-here",
                Side::Bottom,
                Align::Start,
                0.0,
            ),
        ))
    }

    fn volume_menu(&self, user: &str, _cx: &mut Cx<Client>) -> Vec<El> {
        let th = &self.th;
        let name = self
            .voice_server_state()
            .map(|s| cut(&s.name_of(user), 32))
            .unwrap_or_default();
        let volume = self.prefs.volumes.get(user).copied().unwrap_or(1.0);
        let percent = (volume * 100.0).round() as i32;
        let mut steps = row().center_y().gap(S2);
        for (label, delta) in [("−", -0.05f32), ("+", 0.05)] {
            let u = user.to_owned();
            steps = steps.child(
                parts::small_btn(format!("menu-vol{label}"), label, Kind::Plain, th).on_press(
                    move |s: &mut Client| {
                        let v = (s.prefs.volumes.get(&u).copied().unwrap_or(1.0) + delta)
                            .clamp(0.0, 2.0);
                        s.prefs.volumes.insert(u.clone(), (v * 20.0).round() / 20.0);
                        s.save_prefs();
                        s.send(Cmd::SetVolume {
                            user: u.clone(),
                            volume: v,
                        });
                    },
                ),
            );
        }
        vec![
            col()
                .padding(S2)
                .gap(S2)
                .child(
                    parts::words(
                        tp(
                            "sidebar.volume.label",
                            &[("name", &name), ("percent", &percent.to_string())],
                        ),
                        th.text,
                    )
                    .wrap(),
                )
                .child(steps),
        ]
    }

    /// What a share shows, its pointer and its sound: what only a desktop
    /// program is asked, where sharing starts (a browser asks by itself).
    fn share_menu(&self, _cx: &mut Cx<Client>) -> Vec<El> {
        let th = &self.th;
        let p = &self.prefs;
        let mut targets_list = col().gap(S1);
        for target in schatter_video::capture::targets().into_iter().take(32) {
            use schatter_video::capture::Target;
            let value = target.key();
            let label = match &target {
                Target::Screen => t("native.share.screen"),
                Target::Monitor {
                    n, width, height, ..
                } => tp(
                    "native.share.monitor",
                    &[
                        ("n", &n.to_string()),
                        ("size", &format!("{width} × {height}")),
                    ],
                ),
                Target::Window { title, .. } => title.clone(),
                Target::Portal => t("native.share.portal"),
            };
            let chosen = self.share_window.as_deref().unwrap_or(&p.share_target) == value;
            targets_list = targets_list.child(
                parts::check(format!("set-target-{value}"), cut(&label, 60), chosen, th).on_press(
                    move |this: &mut Client| {
                        // A window is kept for this run only: its id names
                        // another window once its program starts again.
                        if value.starts_with("window:") {
                            this.share_window = Some(value.clone());
                            this.share_follows();
                        } else {
                            this.share_window = None;
                            this.prefs.share_target = value.clone();
                            this.save_prefs();
                        }
                        this.trace(|| format!("share target {value}"));
                    },
                ),
            );
        }
        // A window is read from the screen where it stands (X11, and
        // Windows before 10 1903): said where one is chosen, so nobody
        // takes it for the window alone.
        let windows = schatter_video::capture::targets()
            .iter()
            .any(|t| matches!(t, schatter_video::capture::Target::Window { .. }));
        if windows && !schatter_video::capture::window_alone() {
            targets_list = targets_list.child(parts::hint(t("native.share.windowNote"), th));
        }
        // Where the desktop chooses, and remembers the choice: how to have
        // it asked again, by letting go of what was kept.
        #[cfg(target_os = "linux")]
        if schatter_video::capture::targets()
            .iter()
            .any(|t| matches!(t, schatter_video::capture::Target::Portal))
        {
            targets_list = targets_list.child(
                parts::small_btn(
                    "forget-portal",
                    t("native.share.portalAsk"),
                    parts::Kind::Plain,
                    th,
                )
                .on_press(|this: &mut Client| {
                    if let Err(why) = this.store.set_portal_token(None) {
                        log::info!("the screen's token is not let go: {why}");
                    }
                    this.trace(|| "share asks again".into());
                }),
            );
            targets_list = targets_list.child(parts::hint(t("native.share.portalAskNote"), th));
        }
        // Text or a game: asked where sharing starts, as the web client
        // asks it, and taken by a share that runs.
        let mut kinds = col().gap(S1);
        for (value, label) in [
            ("detail", t("sidebar.share.detail")),
            ("motion", t("sidebar.share.motion")),
        ] {
            kinds = kinds.child(
                parts::check(
                    format!("set-kind-{value}"),
                    label,
                    p.screen_hint == value,
                    th,
                )
                .on_press(move |this: &mut Client| {
                    this.prefs.screen_hint = value.into();
                    this.save_prefs();
                    this.trace(|| format!("share kind {value}"));
                }),
            );
        }
        // Whose sound: only where the programs can be told apart (Linux
        // with PipeWire), and under what is there without it.
        let from = self
            .share_playing
            .as_ref()
            .filter(|_| p.share_sound)
            .map(|playing| {
                let pick = p.share_programs.as_ref();
                let mut from = col().gap(S1).child(
                    parts::check(
                        "set-sound-every",
                        t("voice.sound.every"),
                        pick.is_none(),
                        th,
                    )
                    .on_press(|this: &mut Client| {
                        this.prefs.share_programs = match this.prefs.share_programs {
                            None => Some(Vec::new()),
                            Some(_) => None,
                        };
                        this.save_prefs();
                        this.trace(|| format!("share hears {:?}", this.prefs.share_programs));
                    }),
                );
                let Some(pick) = pick else { return from };
                // A program picked earlier stays in the list while it is
                // quiet, so that it can be let go.
                let quiet = pick
                    .iter()
                    .filter(|name| !playing.iter().any(|(n, _)| n == *name))
                    .map(|name| (name.clone(), t("voice.sound.notPlaying")));
                let rows: Vec<(String, String)> = playing.iter().cloned().chain(quiet).collect();
                if rows.is_empty() {
                    from = from.child(parts::hint(t("voice.sound.empty"), th));
                }
                for (name, title) in rows {
                    let on = pick.contains(&name);
                    let label = if title.is_empty() {
                        name.clone()
                    } else {
                        format!("{name} · {title}")
                    };
                    // A long name is cut short, not let out of the menu.
                    from = from.child(
                        parts::check(format!("set-sound-{name}"), cut(&label, 32), on, th)
                            .on_press(move |this: &mut Client| this.pick_program(&name, !on)),
                    );
                }
                from
            });
        vec![
            col()
                .w(288.0)
                .padding(S2)
                .gap(S3)
                .child(parts::field(t("native.share.what"), targets_list, th))
                .child(parts::field(t("settings.screen.what"), kinds, th))
                .child(
                    parts::check(
                        "set-pointer",
                        t("native.share.pointer"),
                        p.share_pointer,
                        th,
                    )
                    .on_press(|this: &mut Client| {
                        this.prefs.share_pointer = !this.prefs.share_pointer;
                        this.save_prefs();
                    }),
                )
                .child(
                    parts::check(
                        "set-share-sound",
                        t("native.share.sound"),
                        p.share_sound,
                        th,
                    )
                    .on_press(|this: &mut Client| {
                        this.prefs.share_sound = !this.prefs.share_sound;
                        this.save_prefs();
                        this.hear_programs();
                    }),
                )
                // What the label means, to the pointer that rests on it
                // (`ShareSound.svelte`'s `Term`).
                .children(from.map(|from| {
                    parts::field_with(
                        parts::small(t("voice.sound.label"), th.text_3).help(t("voice.sound.tip")),
                        from,
                    )
                })),
        ]
    }

    /// The dialog open over everything, if one is.
    pub(super) fn dialog_view(&self, cx: &mut Cx<Client>) -> Option<El> {
        let th = &self.th;
        let dialog = self.dialog.as_ref()?;
        // The viewer is the whole window, not a box in it.
        if let Dialog::Picture(v) = dialog {
            return Some(self.viewer_view(v, cx));
        }
        let (body, width) = match dialog {
            Dialog::AddServer(d) => (self.add_server_view(d, cx), 416.),
            Dialog::Confirm(c) => (self.confirm_view(c, cx), 416.),
            Dialog::Invite(d) => (self.invite_view(d, cx), 520.),
            Dialog::CreateChannel(d) => (self.create_channel_view(d, cx), 416.),
            Dialog::Notifications(key) => (self.notifications_view(key, cx), 520.),
            Dialog::Moderate(d) => (self.moderate_view(d, cx), 520.),
            // The web's widths: `wide` 520 and the plain 416.
            Dialog::Moderation(d) => (self.moderation_view(d, cx), 520.),
            Dialog::Groups(d) => (self.groups_view(d, cx), 416.),
            Dialog::ChannelSettings(d) => (self.channel_settings_view(d, cx), 520.),
            Dialog::ServerSettings(d) => (self.server_settings_view(d, cx), 416.),
            Dialog::Files(d) => (self.files_view(d, cx), 920.),
            Dialog::Picture(_) => return None,
            Dialog::Settings(d) => (self.settings_view(d, cx), 720.),
            Dialog::Emoji(p) => (self.emoji_view(p, cx), 0.),
            Dialog::NewDm(q) => (self.new_dm_view(q, cx), 416.),
            Dialog::Collection(d) => (self.collection_view(d, cx), 960.),
            Dialog::GiftCases(d) => (self.gift_cases_view(d, cx), 416.),
        };
        // The emoji picker floats over the window without a veil, at its
        // foot on the right, as the web client's does.
        let float = width == 0.;
        let panel = if float {
            col().child(body)
        } else {
            // `.panel`: the main surface, a larger corner than a float's.
            parts::float_r(true, RADIUS_L, th)
                .w(width)
                .shrink()
                .max_h(720.0)
                .padding(S5)
                .gap(S4)
                .child(body)
        };
        // A key of its own for each, so that one opened from another is a
        // new dialog and not the old one changing its shape. Escape and a
        // press beside it close it; what is behind takes nothing.
        let panel = panel
            .key(format!("dlg-{}", dialog.name()))
            .modal_tx(true, |s: &mut Client, tx| s.close(tx));
        let veil = row()
            .key("veil")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
        Some(
            if float {
                veil.items_end().justify_end().pr(S5).pb(96.0)
            } else {
                super::material::veil(veil, th).center().padding(S4)
            }
            .child(panel),
        )
    }

    /// A dialog's head: its title, and its close button 16 pixels from
    /// the edge where the writing keeps 24.
    pub(super) fn title(&self, label: impl Into<String>, _cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        row()
            .center_y()
            .mr(-S2)
            .child(
                text(label)
                    .font(TEXT_L)
                    .color(th.text)
                    .wrap()
                    .grow(1.0)
                    .min_w(0.0),
            )
            .child(
                parts::icon_btn("dlg-close", "x", false, th)
                    .named(t("common.close"))
                    .on_press_tx(|s: &mut Client, tx| s.close(tx)),
            )
    }

    fn add_server_view(&self, d: &AddServer, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        col()
            .gap(S4)
            .child(self.title(t("dialogs.addServer.title"), cx))
            .child(parts::field(
                t("dialogs.addServer.label"),
                boxed(
                    &d.address,
                    "dlg-add-address",
                    "chat.example.org",
                    300,
                    |s| match &mut s.dialog {
                        Some(Dialog::AddServer(d)) => Some(&mut d.address),
                        _ => None,
                    },
                    th,
                )
                .on_submit(|s: &mut Client, tx| s.add_server_go(tx)),
                th,
            ))
            .children(d.error.clone().map(|e| parts::error_text(e, th)))
            .child(row().justify_end().gap(S2).child({
                let add = parts::btn("dlg-add-go", t("common.add"), Kind::Primary, th);
                // `button:disabled`: faded, and nothing to press.
                if trimmed(&d.address).is_empty() {
                    add.disabled(true)
                        .opacity(0.5)
                        .hover_fill(th.accent)
                        .cursor(Cursor::Default)
                } else {
                    add.on_press_tx(|s: &mut Client, tx| s.add_server_go(tx))
                }
            }))
    }

    fn confirm_view(&self, c: &Confirm, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        col()
            .gap(S4)
            .child(self.title(c.title.clone(), cx))
            .child(parts::words(c.body.clone(), th.text_2).wrap())
            .child(
                row()
                    .justify_end()
                    .gap(S2)
                    .child(
                        parts::btn("dlg-confirm-cancel", t("common.cancel"), Kind::Quiet, th)
                            .on_press_tx(|s: &mut Client, tx| s.close(tx)),
                    )
                    .child(
                        parts::btn(
                            "dlg-confirm-go",
                            c.action.clone(),
                            if c.danger {
                                Kind::Danger
                            } else {
                                Kind::Primary
                            },
                            th,
                        )
                        // It has the keys when the question is asked, so
                        // that Return answers it, as on the web.
                        .autofocus()
                        .on_press_tx(|s: &mut Client, tx| s.confirmed(tx)),
                    ),
            )
    }

    fn invite_view(&self, d: &InviteDialog, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let name = self.server(&d.server).map(|s| s.name()).unwrap_or_default();
        let link = d.code.as_ref().map(|c| format!("{}/#invite={c}", d.server));
        let mut expires = parts::seg(th);
        for (label, value) in [
            (t("dialogs.invite.expiresHour"), Some(3600)),
            (t("dialogs.invite.expiresDay"), Some(86400)),
            (t("dialogs.invite.expiresWeek"), Some(7 * 86400)),
            (t("dialogs.invite.expiresNever"), None),
        ] {
            expires = expires.child(
                parts::seg_option(format!("dlg-exp-{value:?}"), label, d.expires == value, th)
                    .on_press(move |s: &mut Client| {
                        if let Some(Dialog::Invite(d)) = &mut s.dialog {
                            d.expires = value;
                            d.chose();
                        }
                    }),
            );
        }
        let mut uses = parts::seg(th);
        for (label, value) in [
            (t("dialogs.invite.usesAny"), None),
            (t("dialogs.invite.usesOnce"), Some(1)),
            (t("dialogs.invite.usesTen"), Some(10)),
        ] {
            uses = uses.child(
                parts::seg_option(format!("dlg-uses-{value:?}"), label, d.uses == value, th)
                    .on_press(move |s: &mut Client| {
                        if let Some(Dialog::Invite(d)) = &mut s.dialog {
                            d.uses = value;
                            d.chose();
                        }
                    }),
            );
        }
        let copy = link.clone();
        col()
            .gap(S4)
            .child(self.title(t("dialogs.invite.title"), cx))
            .child(parts::words(tp("dialogs.invite.lead", &[("name", &name)]), th.text_2).wrap())
            .child(parts::field(
                t("dialogs.invite.linkLabel"),
                row()
                    .gap(S2)
                    .child(
                        // `.input`, read only: the link, cut where the box ends.
                        row()
                            .grow(1.0)
                            .min_w(0.0)
                            .min_h(H_CONTROL)
                            .px(S3)
                            .center_y()
                            .radius(RADIUS_S)
                            .fill(th.fill)
                            .border(2.0, transparent())
                            .clip_rounded(RADIUS_S)
                            .child(match link {
                                Some(link) => {
                                    text(link).font(TEXT_S.mono()).color(th.text).nowrap()
                                }
                                // No link yet: said as a field's placeholder.
                                None => text(t(if d.creating {
                                    "dialogs.invite.creating"
                                } else {
                                    "dialogs.invite.noLink"
                                }))
                                .font(TEXT_S.mono())
                                .color(th.text_3)
                                .nowrap(),
                            }),
                    )
                    .child(match copy {
                        // The link there is is copied; without one, the
                        // button makes it.
                        Some(link) => parts::btn(
                            "dlg-copy-invite",
                            t(if d.copied {
                                "common.copied"
                            } else {
                                "common.copy"
                            }),
                            Kind::Primary,
                            th,
                        )
                        .autofocus()
                        .on_press_tx(move |s: &mut Client, tx| {
                            tx.copy(link.clone());
                            if let Some(Dialog::Invite(d)) = &mut s.dialog {
                                d.copied = true;
                            }
                        }),
                        None => {
                            let create = parts::btn(
                                "dlg-create-invite",
                                t("dialogs.invite.create"),
                                Kind::Primary,
                                th,
                            )
                            .autofocus();
                            if d.creating {
                                create.opacity(0.4).disabled(true)
                            } else {
                                create.on_press(|s: &mut Client| s.make_invite())
                            }
                        }
                    }),
                th,
            ))
            .child(parts::field(t("dialogs.invite.expiresLabel"), expires, th))
            .child(parts::field(t("dialogs.invite.usesLabel"), uses, th))
    }

    fn create_channel_view(&self, d: &CreateChannel, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let problem = name_problem(&d.name, self.name_limit(&d.server, NameOf::Channel));
        let mut kinds = parts::seg(th);
        for (label, kind) in [
            (t("dialogs.newChannel.text"), ChannelKind::Text),
            (t("dialogs.newChannel.voice"), ChannelKind::Voice),
        ] {
            kinds = kinds.child(
                parts::seg_option(format!("dlg-kind-{kind:?}"), label, d.kind == kind, th)
                    .on_press(move |s: &mut Client| {
                        if let Some(Dialog::CreateChannel(d)) = &mut s.dialog {
                            d.kind = kind;
                        }
                    }),
            );
        }
        col()
            .gap(S4)
            .child(self.title(t("dialogs.newChannel.title"), cx))
            // As the web's: the kinds without a label, the name's field
            // without a placeholder, Create faded while it is empty.
            .child(kinds.label(t("dialogs.newChannel.typeLabel")))
            .child(parts::field(
                t("common.name"),
                boxed(
                    &d.name,
                    "dlg-create-name",
                    String::new(),
                    crate::names::HARD,
                    |s| match &mut s.dialog {
                        Some(Dialog::CreateChannel(d)) => Some(&mut d.name),
                        _ => None,
                    },
                    th,
                )
                .on_submit(|s: &mut Client, tx| s.create_channel_go(tx)),
                th,
            ))
            .children(
                problem
                    .clone()
                    .map(|p| parts::error_text(p, th).key("dlg-name-error")),
            )
            .child(row().justify_end().child({
                let go = parts::btn("dlg-create-go", t("common.create"), Kind::Primary, th);
                if trimmed(&d.name).is_empty() || problem.is_some() {
                    faded(go, th)
                } else {
                    go.on_press_tx(|s: &mut Client, tx| s.create_channel_go(tx))
                }
            }))
    }

    fn notifications_view(&self, key: &str, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let Some(s) = self.server(key) else {
            return el();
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
                super::chat_channels(st)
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
            move |s: &mut Client| {
                s.send(Cmd::Request {
                    server: key.clone(),
                    request: Request::NotifySet {
                        scope: scope.clone(),
                        level: level.map(str::to_owned),
                    },
                });
            }
        };
        let mut server_seg = parts::seg(th);
        for (level, label) in &levels {
            server_seg = server_seg.child(
                parts::seg_option(
                    format!("dlg-n-server-{level}"),
                    label.clone(),
                    server_level == *level,
                    th,
                )
                .on_press(set("server".into(), Some(*level), key.to_owned())),
            );
        }
        let mut list = col()
            .key("dlg-notify-channels")
            .gap(S2)
            .max_h(360.0)
            .scroll(ScrollSpec::default());
        // Rows are told apart by their place: a list may name a channel twice.
        for (i, (id, cname, level)) in channels.into_iter().enumerate() {
            let mut seg = parts::seg(th).child(
                parts::seg_option(
                    format!("dlg-n-{i}-same"),
                    t("dialogs.notify.sameAsServer"),
                    level.is_none(),
                    th,
                )
                .on_press(set(id.clone(), None, key.to_owned())),
            );
            for (l, label) in &levels {
                seg = seg.child(
                    parts::seg_option(
                        format!("dlg-n-{i}-{l}"),
                        label.clone(),
                        level.as_deref() == Some(*l),
                        th,
                    )
                    .on_press(set(id.clone(), Some(*l), key.to_owned())),
                );
            }
            list = list.child(parts::field(format!("#{cname}"), seg, th).key(format!("dlg-n-{i}")));
        }
        let k = key.to_owned();
        let mut body = col()
            .gap(S4)
            .child(self.title(t("dialogs.notify.title"), cx))
            .child(parts::hint(
                tp("dialogs.notify.lead", &[("name", &name)]),
                th,
            ))
            .child(parts::field(
                t("dialogs.notify.serverLabel"),
                server_seg,
                th,
            ));
        if has_dm {
            body = body.child(
                parts::check("dlg-dm-open", t("dialogs.notify.dmOpen"), dm_open, th).on_press(
                    move |s: &mut Client| {
                        s.send(Cmd::Request {
                            server: k.clone(),
                            request: Request::DmPolicy {
                                allow: if dm_open { "nobody" } else { "everyone" }.into(),
                            },
                        });
                    },
                ),
            );
        }
        body.child(list)
    }

    fn moderate_view(&self, d: &Moderate, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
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
        let mut body = col()
            .gap(S4)
            .child(self.title(tp(title, &[("name", &d.name)]), cx))
            .child(parts::words(t(lead), th.text_2).wrap());
        if let Some(joined) = d.joined.clone().filter(|j| !j.is_empty()) {
            body = body.child(parts::hint(joined, th));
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
            let mut seg = parts::seg(th).flex_wrap();
            for (label, value) in durations {
                seg = seg.child(
                    parts::seg_option(format!("dlg-dur-{value:?}"), label, d.duration == value, th)
                        .on_press(move |s: &mut Client| {
                            if let Some(Dialog::Moderate(d)) = &mut s.dialog {
                                d.duration = value;
                            }
                        }),
                );
            }
            body = body.child(parts::field(t("dialogs.moderate.forLabel"), seg, th));
        }
        if d.kind == ModerateKind::Ban {
            let mut seg = parts::seg(th).flex_wrap();
            for (label, value) in [
                (t("dialogs.moderate.purgeNothing"), None),
                (t("dialogs.moderate.purgeHour"), Some(3600)),
                (t("dialogs.moderate.purgeDay"), Some(86400)),
                (t("dialogs.moderate.purgeWeek"), Some(7 * 86400)),
                (t("dialogs.moderate.purgeAll"), Some(3_153_600_000)),
            ] {
                seg = seg.child(
                    parts::seg_option(format!("dlg-purge-{value:?}"), label, d.purge == value, th)
                        .on_press(move |s: &mut Client| {
                            if let Some(Dialog::Moderate(d)) = &mut s.dialog {
                                d.purge = value;
                            }
                        }),
                );
            }
            body = body
                .child(parts::field(t("dialogs.moderate.purgeLabel"), seg, th))
                .child(
                    parts::check(
                        "dlg-block-addr",
                        t("dialogs.moderate.blockAddr"),
                        d.block_addr,
                        th,
                    )
                    .on_press(|s: &mut Client| {
                        if let Some(Dialog::Moderate(d)) = &mut s.dialog {
                            d.block_addr = !d.block_addr;
                        }
                    }),
                );
        }
        body.child(parts::field(
            t("dialogs.moderate.reasonLabel"),
            boxed(
                &d.reason,
                "dlg-moderate-reason",
                "",
                200,
                |s| match &mut s.dialog {
                    Some(Dialog::Moderate(d)) => Some(&mut d.reason),
                    _ => None,
                },
                th,
            ),
            th,
        ))
        .child(
            row()
                .justify_end()
                .gap(S2)
                .child(
                    parts::btn("dlg-moderate-cancel", t("common.cancel"), Kind::Quiet, th)
                        .on_press_tx(|s: &mut Client, tx| s.close(tx)),
                )
                .child(
                    // Return in the reason's field does it, as the web's form.
                    parts::btn("dlg-moderate-go", t(action), Kind::Danger, th)
                        .default_button()
                        .on_press_tx(|s: &mut Client, tx| {
                            let Some(Dialog::Moderate(d)) = &s.dialog else {
                                return;
                            };
                            let reason = Some(trimmed(&d.reason)).filter(|r| !r.is_empty());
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
                            s.act(&server, action, Acting::Other);
                            s.close(tx);
                        }),
                ),
        )
    }

    fn moderation_view(&self, d: &Moderation, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let key = d.server.clone();
        let Some(state) = self.server(&key).and_then(|s| s.state.as_ref()) else {
            return el();
        };
        let owner = state.me.role == Role::Owner;
        let member_invites = state.server.member_invites;
        let name_of = |u: &str| cut(&state.name_of(u), 32);
        let mut tabs = parts::seg(th);
        for (i, (label, tab)) in [
            (t("dialogs.moderation.tabBans"), ModTab::Bans),
            (t("dialogs.moderation.tabInvites"), ModTab::Invites),
            (t("dialogs.moderation.tabAudit"), ModTab::Audit),
        ]
        .into_iter()
        .enumerate()
        {
            let k = key.clone();
            tabs = tabs.child(
                parts::seg_option(format!("dlg-tab-{i}"), label, d.tab == tab, th).on_press(
                    move |s: &mut Client| {
                        let request = match tab {
                            ModTab::Bans => Request::BansGet,
                            ModTab::Invites => Request::InviteList,
                            ModTab::Audit => Request::AuditGet {
                                before: None,
                                limit: None,
                            },
                        };
                        s.send(Cmd::Request {
                            server: k.clone(),
                            request,
                        });
                        if let Some(Dialog::Moderation(d)) = &mut s.dialog {
                            d.tab = tab;
                            // The log is read from its newest entry again.
                            d.audit_asked = None;
                        }
                    },
                ),
            );
        }
        // Rows are told apart by their place in the list: what a server
        // lists may name the same thing twice.
        let mut list = col()
            .key("dlg-mod-list")
            .gap(S2)
            .max_h(480.0)
            .scroll(ScrollSpec::default());
        match d.tab {
            ModTab::Bans => {
                let bans = d.bans.as_deref().unwrap_or_default();
                if d.bans.is_some() && bans.is_empty() {
                    list = list.child(parts::hint(t("dialogs.bans.empty"), th));
                }
                for (i, b) in bans.iter().enumerate() {
                    let end = match b.until {
                        Some(u) => tp("dialogs.bans.until", &[("date", &time::full(u))]),
                        None => t("dialogs.bans.untilLifted"),
                    };
                    let who = b
                        .name
                        .as_ref()
                        .map(|n| cut(n, 32))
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
                        row()
                            .key(format!("dlg-ban-{i}"))
                            .center_y()
                            .gap(S3)
                            .child(
                                col()
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .child(parts::words(who, th.text).wrap())
                                    .child(parts::hint(line, th)),
                            )
                            .child(
                                parts::small_btn(
                                    format!("dlg-lift-{i}"),
                                    t("dialogs.bans.lift"),
                                    Kind::Plain,
                                    th,
                                )
                                .on_press(move |s: &mut Client| {
                                    s.act(&k, Action::Unban { user: u.clone() }, Acting::Other);
                                }),
                            ),
                    );
                }
                list = list.child(parts::hint(t("dialogs.bans.note"), th));
            }
            ModTab::Invites => {
                if owner {
                    let k = key.clone();
                    list = list.child(
                        parts::check(
                            "dlg-member-invites",
                            t("dialogs.modInvites.memberInvites"),
                            member_invites,
                            th,
                        )
                        .on_press(move |s: &mut Client| {
                            s.act(
                                &k,
                                Action::ServerUpdate {
                                    name: None,
                                    invites_by: Some(
                                        if member_invites { "mod" } else { "member" }.into(),
                                    ),
                                },
                                Acting::Other,
                            );
                        }),
                    );
                }
                let invites = d.invites.as_deref().unwrap_or_default();
                if d.invites.is_some() && invites.is_empty() {
                    list = list.child(parts::hint(t("dialogs.modInvites.empty"), th));
                }
                let now = time::now_ms();
                for (n, i) in invites.iter().enumerate() {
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
                        row()
                            .key(format!("dlg-invite-{n}"))
                            .center_y()
                            .gap(S3)
                            .child(
                                col()
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .child(
                                        text(cut(&i.code, 40))
                                            .font(TEXT_S.mono())
                                            .color(th.text)
                                            .wrap(),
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
                                        th,
                                    )),
                            )
                            .child(
                                parts::small_btn(
                                    format!("dlg-revoke-{n}"),
                                    t("dialogs.modInvites.revoke"),
                                    Kind::Danger,
                                    th,
                                )
                                .on_press(move |s: &mut Client| {
                                    s.act(
                                        &k,
                                        Action::InviteRevoke { code: code.clone() },
                                        Acting::Other,
                                    );
                                }),
                            ),
                    );
                }
            }
            ModTab::Audit => {
                if d.audit.is_empty() {
                    list = list.child(parts::hint(t("dialogs.audit.empty"), th));
                }
                let channel_of = |id: &str| {
                    state
                        .channel(id)
                        .filter(|c| c.kind != ChannelKind::Dm)
                        .map(|c| cut(&c.name, 48))
                };
                let group_of = |id: &str| {
                    state
                        .groups
                        .iter()
                        .find(|g| g.id == id)
                        .map(|g| cut(&g.name, 32))
                };
                let names = Names {
                    member: &name_of,
                    channel: &channel_of,
                    group: &group_of,
                };
                for (i, e) in d.audit.iter().enumerate() {
                    let what =
                        super::cases::audit(e, state).unwrap_or_else(|| describe(&e.act, &names));
                    let (mark, warn) = audit_mark(e.verified);
                    let (mark, colour) = (t(mark), if warn { th.danger } else { th.text_3 });
                    list = list.child(
                        col()
                            .key(format!("dlg-audit-{i}"))
                            .child(
                                parts::words(format!("{} {what}", name_of(&e.actor)), th.text)
                                    .wrap(),
                            )
                            .child(
                                parts::small(format!("{} · {mark}", time::full(e.at)), colour)
                                    .wrap(),
                            ),
                    );
                }
                let oldest = d.audit.last().map(|e| e.seq);
                if d.audit_more
                    && let Some(from) = audit_from(d.audit_next, oldest, d.audit_asked)
                {
                    let k = key.clone();
                    list = list.child(
                        parts::small_btn(
                            "dlg-audit-older",
                            t("dialogs.audit.older"),
                            Kind::Plain,
                            th,
                        )
                        .on_press(move |s: &mut Client| {
                            if let Some(Dialog::Moderation(d)) = &mut s.dialog {
                                d.audit_asked = Some(from);
                            }
                            s.trace(|| format!("audit older {from}"));
                            s.send(Cmd::Request {
                                server: k.clone(),
                                request: Request::AuditGet {
                                    before: Some(from),
                                    limit: None,
                                },
                            });
                        }),
                    );
                }
            }
        }
        col()
            .gap(S4)
            .child(self.title(t("dialogs.moderation.title"), cx))
            .child(tabs)
            .child(list)
    }

    fn groups_view(&self, d: &Groups, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let key = d.server.clone();
        let Some(state) = self.server(&key).and_then(|s| s.state.as_ref()) else {
            return el();
        };
        // A group's name is held to a person's limit (`limitOf(…, 'name')`).
        let problem = name_problem(&d.name, self.name_limit(&key, NameOf::Person));
        let mut list = col().gap(S2);
        if state.groups.is_empty() {
            list = list.child(parts::hint(t("dialogs.groups.empty"), th));
        }
        for (i, g) in state.groups.iter().take(100).enumerate() {
            let n = state
                .members
                .values()
                .filter(|m| m.groups.contains(&g.id))
                .count();
            let (k, id) = (key.clone(), g.id.clone());
            list = list.child(
                row()
                    .key(format!("dlg-group-{i}"))
                    .center_y()
                    .gap(S3)
                    .child(parts::swatch(
                        g.color.as_deref().and_then(chosen),
                        false,
                        th,
                    ))
                    .child(
                        parts::words(cut(&g.name, 32), th.text)
                            .wrap()
                            .grow(1.0)
                            .min_w(0.0),
                    )
                    .child(parts::hint(tn("dialogs.groups.members", n as i64, &[]), th))
                    .child(
                        parts::btn(
                            format!("dlg-gdel-{i}"),
                            t("common.delete"),
                            Kind::Danger,
                            th,
                        )
                        .on_press(move |s: &mut Client| {
                            s.act(&k, Action::GroupDelete { id: id.clone() }, Acting::Other);
                        }),
                    ),
            );
        }
        let colour = COLOURS[d.colour % COLOURS.len()];
        let k = key.clone();
        let k2 = key.clone();
        col()
            .gap(S4)
            .child(self.title(t("dialogs.groups.title"), cx))
            .child(parts::hint(t("dialogs.groups.lead"), th))
            .child(list)
            .child(parts::field(
                t("dialogs.groups.newLabel"),
                row()
                    .center_y()
                    .gap(S2)
                    .child(
                        el().key("dlg-group-colour")
                            .cursor(Cursor::Pointer)
                            .help(t("dialogs.groups.colour"))
                            .child(
                                parts::swatch(chosen(colour), false, th)
                                    .size(24.0, 24.0)
                                    .radius(12.0),
                            )
                            .on_press(|s: &mut Client| {
                                if let Some(Dialog::Groups(d)) = &mut s.dialog {
                                    d.colour = d.colour.wrapping_add(1);
                                }
                            }),
                    )
                    .child(row().grow(1.0).min_w(0.0).child(boxed(
                        &d.name,
                        "dlg-group-name",
                        t("dialogs.groups.newPlaceholder"),
                        crate::names::HARD,
                        |s| match &mut s.dialog {
                            Some(Dialog::Groups(d)) => Some(&mut d.name),
                            _ => None,
                        },
                        th,
                    )))
                    .child(
                        // Return in the name's field makes the group, as
                        // the web's form does.
                        parts::btn("dlg-group-add", t("common.create"), Kind::Primary, th)
                            .default_button()
                            .on_press(move |s: &mut Client| {
                                // A group's name is held to a person's limit.
                                let limit = crate::names::limit(
                                    s.server(&k)
                                        .and_then(|s| s.state.as_ref())
                                        .map_or(0, |st| st.server.limits.name),
                                    32,
                                );
                                let Some(Dialog::Groups(d)) = &mut s.dialog else {
                                    return;
                                };
                                let Some(name) = crate::names::sendable(&d.name.text, limit) else {
                                    return;
                                };
                                let color = Some(COLOURS[d.colour % COLOURS.len()].to_owned());
                                d.name.clear();
                                s.act(&k, Action::GroupCreate { name, color }, Acting::Other);
                            }),
                    ),
                th,
            ))
            .children(problem.map(|p| parts::error_text(p, th).key("dlg-name-error")))
            .child(
                row().justify_end().child(
                    parts::btn(
                        "dlg-access-defaults",
                        t("dialogs.accessDefaults"),
                        Kind::Plain,
                        th,
                    )
                    .on_press_tx(move |s: &mut Client, tx| {
                        let d = ChannelSettings::new(s, k2.clone(), String::new());
                        s.open(Dialog::ChannelSettings(d), tx);
                    }),
                ),
            )
    }

    fn channel_settings_view(&self, d: &ChannelSettings, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let key = d.server.clone();
        let Some(state) = self.server(&key).and_then(|s| s.state.as_ref()) else {
            return el();
        };
        let defaults = d.channel.is_empty();
        let channel = state.channel(&d.channel);
        let kind = channel.map_or(ChannelKind::Text, |c| c.kind);
        // What the server would refuse in a new name is said here and not
        // sent; a name left as it is is not judged.
        let problem = channel
            .filter(|c| crate::names::clean(&d.name.text) != c.name)
            .and_then(|_| name_problem(&d.name, self.name_limit(&key, NameOf::Channel)));
        let title = match channel {
            Some(c) => tp("dialogs.channel.title", &[("name", &cut(&c.name, 48))]),
            None => t("dialogs.accessDefaults"),
        };
        let voice_text = self.server(&key).is_some_and(|s| s.has("voice_text"));
        let perms = perms_for((!defaults).then_some(kind), voice_text);
        let subject_name = |s: &str| subject_name(state, s);
        let mut body = col()
            .key("dlg-chan-settings")
            .gap(S4)
            .max_h(640.0)
            .scroll(ScrollSpec::default());
        body = body.child(self.title(title, cx));
        if !defaults {
            let (k, c) = (key.clone(), d.channel.clone());
            let (k2, c2) = (key.clone(), d.channel.clone());
            let (k3, c3) = (key.clone(), d.channel.clone());
            body = body
                .child(parts::field(
                    t("common.name"),
                    boxed(
                        &d.name,
                        "dlg-chan-name",
                        String::new(),
                        crate::names::HARD,
                        |s| match &mut s.dialog {
                            Some(Dialog::ChannelSettings(d)) => Some(&mut d.name),
                            _ => None,
                        },
                        th,
                    ),
                    th,
                ))
                .children(
                    problem
                        .clone()
                        .map(|p| parts::error_text(p, th).key("dlg-name-error")),
                )
                .child(parts::field(
                    t("dialogs.channel.topic"),
                    boxed(
                        &d.topic,
                        "dlg-chan-topic",
                        String::new(),
                        200,
                        |s| match &mut s.dialog {
                            Some(Dialog::ChannelSettings(d)) => Some(&mut d.topic),
                            _ => None,
                        },
                        th,
                    ),
                    th,
                ))
                // As the web's: moving quiet, then Save, at the end.
                .child(
                    row()
                        .gap(S2)
                        .justify_end()
                        .child(
                            parts::btn("dlg-chan-up", t("dialogs.channel.moveUp"), Kind::Quiet, th)
                                .on_press_tx(move |s: &mut Client, tx| {
                                    s.move_channel(&k2, &c2, -1, tx)
                                }),
                        )
                        .child(
                            parts::btn(
                                "dlg-chan-down",
                                t("dialogs.channel.moveDown"),
                                Kind::Quiet,
                                th,
                            )
                            .on_press_tx(move |s: &mut Client, tx| s.move_channel(&k3, &c3, 1, tx)),
                        )
                        .child({
                            let save =
                                parts::btn("dlg-chan-save", t("common.save"), Kind::Primary, th)
                                    // Return in either field saves.
                                    .default_button();
                            let off = problem.is_some();
                            let save = save.on_press(move |s: &mut Client| {
                                let Some(Dialog::ChannelSettings(d)) = &s.dialog else {
                                    return;
                                };
                                let (name, topic) = (trimmed(&d.name), trimmed(&d.topic));
                                // Refused here, not sent: a name that
                                // changed and that a server would refuse.
                                let limit = s.name_limit(&k, NameOf::Channel);
                                let name = crate::names::clean(&name);
                                let changed = s
                                    .server(&k)
                                    .and_then(|s| s.state.as_ref())
                                    .and_then(|st| st.channel(&c))
                                    .is_none_or(|c| c.name != name);
                                if !name.is_empty()
                                    && changed
                                    && crate::names::problem(&name, limit).is_some()
                                {
                                    return;
                                }
                                s.act(
                                    &k,
                                    Action::ChannelUpdate {
                                        id: c.clone(),
                                        name: Some(name).filter(|n| !n.is_empty()),
                                        topic: Some(topic),
                                        position: None,
                                    },
                                    Acting::Other,
                                );
                            });
                            if off { faded(save, th) } else { save }
                        }),
                );
        }
        body = body
            .child(parts::small(t("dialogs.acl.heading"), th.text_3).mt(S2))
            .child(parts::hint(t("dialogs.acl.hint"), th));
        let no_lists = std::collections::BTreeMap::new();
        let lists = d.lists.as_ref().unwrap_or(&no_lists);
        for (perm, label) in perms {
            let list = lists.get(perm);
            let summary = match list {
                Some(subjects) => subjects
                    .iter()
                    .map(|s| subject_name(s))
                    .collect::<Vec<_>>()
                    .join(", "),
                None => {
                    let everyone = PERMS
                        .iter()
                        .any(|(p, .., everyone)| *p == perm && *everyone);
                    if everyone {
                        t("dialogs.acl.everyone")
                    } else {
                        t("dialogs.acl.modsAndUp")
                    }
                }
            };
            let editing = d
                .editing
                .as_ref()
                .filter(|(p, _)| p == perm)
                .map(|(_, chosen)| chosen);
            let mut head = row().center_y().gap(S2).child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .child(parts::words(t(label), th.text).wrap())
                    .child(parts::hint(summary, th)),
            );
            if editing.is_none() {
                let (p, current) = (perm.to_owned(), list.cloned().unwrap_or_default());
                head = head.child(
                    parts::btn(
                        format!("dlg-acl-change-{perm}"),
                        t("dialogs.acl.change"),
                        Kind::Plain,
                        th,
                    )
                    .on_press(move |s: &mut Client| {
                        if let Some(Dialog::ChannelSettings(d)) = &mut s.dialog {
                            d.editing = Some((p.clone(), current.clone()));
                        }
                    }),
                );
            }
            // `.perm`: a line of its own, not a box.
            let mut entry = col()
                .key(format!("dlg-acl-{perm}"))
                .gap(S2)
                .py(S2)
                .child(head);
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
                let mut picker = col()
                    .key(format!("dlg-acl-pick-{perm}"))
                    .gap(S1)
                    .max_h(220.0)
                    .scroll(ScrollSpec::default());
                for (i, s) in subjects.into_iter().enumerate() {
                    let on = chosen.contains(&s);
                    let label = subject_name(&s);
                    picker = picker.child(
                        parts::check(format!("dlg-acl-{perm}-{i}"), label, on, th).on_press(
                            move |c: &mut Client| {
                                if let Some(Dialog::ChannelSettings(d)) = &mut c.dialog
                                    && let Some((_, chosen)) = &mut d.editing
                                {
                                    if on {
                                        chosen.retain(|c| *c != s);
                                    } else if chosen.len() < 500 {
                                        chosen.push(s.clone());
                                    }
                                }
                            },
                        ),
                    );
                }
                let (k, c, p) = (key.clone(), d.channel.clone(), perm.to_owned());
                let (k2, c2, p2) = (k.clone(), c.clone(), p.clone());
                entry = entry.child(picker).child(
                    row()
                        .gap(S2)
                        .child(
                            parts::small_btn("dlg-acl-cancel", t("common.cancel"), Kind::Quiet, th)
                                .on_press(|s: &mut Client| {
                                    if let Some(Dialog::ChannelSettings(d)) = &mut s.dialog {
                                        d.editing = None;
                                    }
                                }),
                        )
                        .child(
                            parts::small_btn(
                                "dlg-acl-default",
                                t("dialogs.acl.useDefault"),
                                Kind::Plain,
                                th,
                            )
                            .on_press(move |s: &mut Client| {
                                s.act(
                                    &k,
                                    Action::AclSet {
                                        channel: c.clone(),
                                        perm: p.clone(),
                                        subjects: None,
                                    },
                                    Acting::Other,
                                );
                                if let Some(Dialog::ChannelSettings(d)) = &mut s.dialog {
                                    d.editing = None;
                                }
                            }),
                        )
                        .child(
                            parts::small_btn(
                                "dlg-acl-only",
                                t("dialogs.acl.onlyThese"),
                                Kind::Primary,
                                th,
                            )
                            .on_press(move |s: &mut Client| {
                                let chosen = match &s.dialog {
                                    Some(Dialog::ChannelSettings(d)) => d
                                        .editing
                                        .as_ref()
                                        .map(|(_, c)| c.clone())
                                        .unwrap_or_default(),
                                    _ => return,
                                };
                                s.act(
                                    &k2,
                                    Action::AclSet {
                                        channel: c2.clone(),
                                        perm: p2.clone(),
                                        subjects: Some(chosen),
                                    },
                                    Acting::Other,
                                );
                                if let Some(Dialog::ChannelSettings(d)) = &mut s.dialog {
                                    d.editing = None;
                                }
                            }),
                        ),
                );
            }
            body = body.child(entry);
        }
        body
    }

    /// Swaps a channel with its neighbour of the same kind.
    fn move_channel(&mut self, key: &str, channel: &str, by: i64, _tx: &mut Tx) {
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
            a = mine.saturating_add(by);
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
    }

    fn server_settings_view(&self, d: &ServerSettings, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let key = d.server.clone();
        let has_avatar = self.server(&key).is_some_and(|s| s.has("avatar"));
        let has_sound = self.server(&key).is_some_and(|s| s.has("sound"));
        let has_icon = self
            .server(&key)
            .and_then(|s| s.state.as_ref())
            .is_some_and(|st| st.server.icon.is_some());
        let (k1, k2, k3) = (key.clone(), key.clone(), key.clone());
        let mut body = col()
            .gap(S4)
            .child(self.title(t("dialogs.serverSettings.title"), cx));
        if has_avatar {
            body = body.child(parts::field(
                t("dialogs.serverSettings.picture"),
                row()
                    .gap(S2)
                    .child(
                        parts::btn(
                            "dlg-icon-choose",
                            t("dialogs.serverSettings.choosePicture"),
                            Kind::Plain,
                            th,
                        )
                        .on_press_tx(move |s: &mut Client, tx| {
                            s.choose_picture(super::settings::PictureFor::Server(k1.clone()), tx)
                        }),
                    )
                    // Taking it away only where there is one, as on the web.
                    .children(has_icon.then(|| {
                        parts::btn("dlg-icon-remove", t("common.remove"), Kind::Quiet, th).on_press(
                            move |s: &mut Client| {
                                s.send(Cmd::Request {
                                    server: k2.clone(),
                                    request: Request::SetIcon { data: None },
                                });
                            },
                        )
                    })),
                th,
            ));
        }
        // As the web's form: the name's field, and Save under it on the right.
        let problem = name_problem(&d.name, self.name_limit(&key, NameOf::Server));
        body = body
            .child(parts::field(
                t("common.name"),
                boxed(
                    &d.name,
                    "dlg-server-name",
                    String::new(),
                    crate::names::HARD,
                    |s| match &mut s.dialog {
                        Some(Dialog::ServerSettings(d)) => Some(&mut d.name),
                        _ => None,
                    },
                    th,
                ),
                th,
            ))
            .children(
                problem
                    .clone()
                    .map(|p| parts::error_text(p, th).key("dlg-name-error")),
            )
            .child(row().justify_end().child({
                let save = parts::btn("dlg-server-rename", t("common.save"), Kind::Primary, th)
                    // Return in the name's field saves, and the dialog
                    // closes, as on the web.
                    .default_button()
                    .on_press_tx(move |s: &mut Client, tx| {
                        let Some(Dialog::ServerSettings(d)) = &s.dialog else {
                            return;
                        };
                        let limit = s.name_limit(&k3, NameOf::Server);
                        if let Some(name) = crate::names::sendable(&d.name.text, limit) {
                            s.trace(|| format!("server name {name}"));
                            s.act(
                                &k3,
                                Action::ServerUpdate {
                                    name: Some(name),
                                    invites_by: None,
                                },
                                Acting::Other,
                            );
                            s.close(tx);
                        }
                    });
                if problem.is_some() {
                    faded(save, th)
                } else {
                    save
                }
            }));
        // Tables for games: the owner and admins, where the server lets them
        // be switched (`table_switch`), as in the web client.
        let tables = self
            .server(&key)
            .filter(|s| s.can_manage() && s.has("table_switch"))
            .map(|s| s.has("table"));
        if let Some(on) = tables {
            let k = key.clone();
            body = body.child(
                col()
                    .gap(S1)
                    .child(
                        parts::check(
                            "dlg-tables-switch",
                            t("dialogs.serverSettings.tables"),
                            on,
                            th,
                        )
                        .on_press(move |s: &mut Client| {
                            s.act(&k, Action::Tables { on: !on }, Acting::Other);
                        }),
                    )
                    .child(parts::hint(t("dialogs.serverSettings.tablesNote"), th)),
            );
        }
        body = body.children(self.cases_settings(&key));
        if has_sound {
            let mut slots = row().gap(S4);
            for (i, label) in [
                t("dialogs.sound.members"),
                t("dialogs.sound.mods"),
                t("dialogs.sound.admins"),
            ]
            .into_iter()
            .enumerate()
            {
                let value = d.slots.get(i).copied().unwrap_or(0);
                slots = slots.child(parts::field(
                    label,
                    row()
                        .center_y()
                        .gap(S1)
                        .child(
                            parts::small_btn(format!("dlg-slot-{i}-less"), "−", Kind::Plain, th)
                                .on_press_tx(move |s: &mut Client, tx| s.slot(i, -1, tx)),
                        )
                        .child(
                            row()
                                .w(28.0)
                                .justify_center()
                                .child(parts::words(value.to_string(), th.text)),
                        )
                        .child(
                            parts::small_btn(format!("dlg-slot-{i}-more"), "+", Kind::Plain, th)
                                .on_press_tx(move |s: &mut Client, tx| s.slot(i, 1, tx)),
                        ),
                    th,
                ));
            }
            body = body
                .child(parts::field(t("dialogs.sound.lead"), slots, th))
                .child(parts::hint(t("dialogs.sound.note"), th));
        }
        body
    }

    fn slot(&mut self, i: usize, by: i32, _tx: &mut Tx) {
        let Some(Dialog::ServerSettings(d)) = &mut self.dialog else {
            return;
        };
        let Some(slot) = d.slots.get_mut(i) else {
            return;
        };
        *slot = stepped(*slot, by);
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
    }

    fn files_view(&self, d: &FileBrowser, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let key = d.server.clone();
        let Some(s) = self.server(&key) else {
            return el();
        };
        let Some(state) = &s.state else {
            return el();
        };
        let me = &state.me;
        let title = match s.storage {
            Some(st) => tp(
                "files.titleUsage",
                &[
                    ("used", &super::chat::size_gb(st.used.max(0) as u64)),
                    ("quota", &super::chat::size_gb(st.quota.max(0) as u64)),
                ],
            ),
            None => t("files.title"),
        };
        let channels: Vec<(String, String)> = super::chat_channels(state)
            .filter(|c| c.can("manage_messages"))
            .take(200)
            .map(|c| (c.id.clone(), cut(&c.name, 48)))
            .collect();
        // Folders of this channel, as the files name them.
        // What was made here comes first, so that a server's many do not
        // crowd it out.
        let mut folders: Vec<String> = vec!["/".into()];
        for folder in d.made.iter().chain(d.entries.iter().map(|e| &e.folder)) {
            if folders.len() >= MAX_FOLDERS {
                break;
            }
            add_folders(&mut folders, folder);
        }
        // Name by name: sorting whole strings would put `/a-b` between `/a`
        // and `/a/b`.
        folders.sort_by(|a, b| a.split('/').cmp(b.split('/')));
        let can_upload = d.channel.as_deref().is_some_and(|c| {
            state.channel(c).is_some_and(|c| c.can("attach"))
                && self.server(&key).is_some_and(|s| s.has("files"))
        });
        // Rows are told apart by their place: what a server lists may name
        // the same thing twice.
        let mut tree = col()
            .key("dlg-file-tree")
            .w(220.0)
            .gap(2.0)
            .scroll(ScrollSpec::default());
        for (i, (id, name)) in channels.into_iter().enumerate() {
            let active = d.channel.as_deref() == Some(id.as_str());
            let (k, c) = (key.clone(), id.clone());
            let mut item = parts::menu_item(format!("dlg-ft-{i}"), Some("hash"), name, false, th);
            if active {
                item = item.fill(th.fill_hover);
            }
            tree = tree.child(item.on_press(move |s: &mut Client| {
                s.send(Cmd::Request {
                    server: k.clone(),
                    request: Request::FilesList { channel: c.clone() },
                });
                if let Some(Dialog::Files(d)) = &mut s.dialog {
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
            }));
            if active {
                for (n, f) in folders.iter().filter(|f| f.as_str() != "/").enumerate() {
                    let depth = f.matches('/').count();
                    let f2 = f.clone();
                    let mut item = parts::menu_item(
                        format!("dlg-ff-{n}"),
                        Some("file"),
                        cut(f.rsplit('/').next().unwrap_or(""), 64),
                        false,
                        th,
                    )
                    .pl(12.0 + 12.0 * depth as f32);
                    if d.folder == *f {
                        item = item.fill(th.fill_hover);
                    }
                    tree = tree.child(item.on_press(move |s: &mut Client| {
                        if let Some(Dialog::Files(d)) = &mut s.dialog {
                            d.go(f2.clone());
                        }
                    }));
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
        let mut sorts = parts::seg(th);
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
                parts::seg_option(format!("dlg-sort-{i}"), label, d.sort == i as u8, th).on_press(
                    move |s: &mut Client| {
                        if let Some(Dialog::Files(d)) = &mut s.dialog {
                            d.sort = i as u8;
                        }
                    },
                ),
            );
        }
        let mut list = col()
            .key("dlg-file-list")
            .grow(1.0)
            .min_w(0.0)
            .gap(S1)
            .scroll(ScrollSpec::default());
        let subfolders: Vec<&String> = folders
            .iter()
            .filter(|f| {
                f.as_str() != "/"
                    && f.rsplit_once('/')
                        .map(|(p, _)| if p.is_empty() { "/" } else { p })
                        == Some(d.folder.as_str())
            })
            .collect();
        let uploads: Vec<(&str, &Progress)> = self
            .attachments
            .iter()
            .filter(|a| {
                a.server == key
                    && d.channel.as_deref() == Some(a.channel.as_str())
                    && a.dir.as_deref() == Some(d.folder.as_str())
            })
            .map(|a| (a.name.as_str(), &a.progress))
            .collect();
        for (i, f) in subfolders.iter().enumerate() {
            let f2 = (*f).clone();
            list = list.child(
                parts::menu_item(
                    format!("dlg-fsub-{i}"),
                    None,
                    format!("▸ {}", cut(f.rsplit('/').next().unwrap_or(""), 64)),
                    false,
                    th,
                )
                .on_press(move |s: &mut Client| {
                    if let Some(Dialog::Files(d)) = &mut s.dialog {
                        d.go(f2.clone());
                    }
                }),
            );
        }
        for (i, (name, progress)) in uploads.iter().enumerate() {
            let state = match progress {
                Progress::Sending { sent, total } if *total > 0 => {
                    format!("{} %", sent.saturating_mul(100) / total)
                }
                _ => "…".into(),
            };
            list = list.child(
                row()
                    .key(format!("dlg-fup-{i}"))
                    .gap(S3)
                    .padding(S2)
                    .child(icon("upload", 18.0, th.text_3))
                    .child(
                        parts::words(cut(name, 120), th.text)
                            .wrap()
                            .grow(1.0)
                            .min_w(0.0),
                    )
                    .child(parts::hint(state, th)),
            );
        }
        if entries.is_empty() && subfolders.is_empty() && uploads.is_empty() {
            list = list.child(parts::hint(
                if d.folder != "/" {
                    t("files.emptyFolder")
                } else {
                    t("files.noneHere")
                },
                th,
            ));
        }
        for (i, e) in entries.into_iter().take(2000).enumerate() {
            let uploader_rank = state.members.get(&e.uploader).map(|m| m.role);
            let may = e.uploader == me.id || uploader_rank.is_none_or(|r| r < me.role);
            let from = place_of(e);
            let (e_rename, e_move) = (e.clone(), e.clone());
            let (k, hash, name, fsize) = (
                key.clone(),
                e.hash.clone(),
                e.name.clone(),
                e.size.max(0) as u64,
            );
            let (k2, file, name2) = (key.clone(), e.id.clone(), e.name.clone());
            let (channel, msg) = (d.channel.clone().unwrap_or_default(), e.msg.clone());
            let k3 = key.clone();
            let mut entry = row()
                .key(format!("dlg-file-{i}"))
                .center_y()
                .gap(S3)
                .padding(S2)
                .radius(RADIUS_S)
                .fill(th.fill)
                .child(icon("file", 18.0, th.text_3))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .child(
                            parts::words(cut(&crate::fetch::safe_name(&e.name), 120), th.text)
                                .truncate(),
                        )
                        .child(parts::hint(
                            format!(
                                "{} · {} · {}",
                                super::chat::size(e.size.max(0) as u64),
                                time::full(e.ts),
                                cut(&state.name_of(&e.uploader), 32)
                            ),
                            th,
                        )),
                )
                .child(
                    parts::icon_btn(format!("dlg-fdl-{i}"), "download", false, th)
                        .named(t("files.download"))
                        .on_press_tx(move |s: &mut Client, tx| {
                            s.save_file(k.clone(), hash.clone(), name.clone(), fsize, tx);
                        }),
                )
                .child(
                    parts::icon_btn(format!("dlg-fshow-{i}"), "eye", false, th)
                        .named(t("files.showInChat"))
                        .on_press_tx(move |s: &mut Client, tx| {
                            s.dialog = None;
                            s.go_to(k3.clone(), tx);
                            s.jump(&k3, &channel, &msg, tx);
                        }),
                );
            if may {
                entry = entry
                    .child(
                        parts::icon_btn(format!("dlg-fren-{i}"), "pencil", false, th)
                            .named(t("files.renameTitle"))
                            .on_press_tx(move |s: &mut Client, tx| {
                                s.files_ask(FileAsk::Rename(e_rename.clone()), tx);
                            }),
                    )
                    .child(
                        parts::icon_btn(format!("dlg-fmove-{i}"), "file", false, th)
                            .named(t("files.moveTo"))
                            .on_press_tx(move |s: &mut Client, tx| {
                                s.files_ask(FileAsk::Move(e_move.clone()), tx);
                            }),
                    )
                    .child(
                        parts::icon_btn(format!("dlg-fdel-{i}"), "trash", false, th)
                            .named(t("common.delete"))
                            .on_press_tx(move |s: &mut Client, tx| {
                                let confirm = Confirm {
                                    title: tp("files.deleteTitle", &[("name", &cut(&name2, 64))]),
                                    body: t("files.deleteHint"),
                                    action: t("common.delete"),
                                    danger: true,
                                    then: Then::DeleteFile {
                                        server: k2.clone(),
                                        file: file.clone(),
                                        name: from.clone(),
                                    },
                                };
                                s.open(Dialog::Confirm(confirm), tx);
                            }),
                    );
            }
            list = list.child(entry);
        }
        let path = d
            .channel
            .as_deref()
            .and_then(|c| state.channel(c))
            .map(|c| format!("#{} {}", cut(&c.name, 48), cut(&d.folder, 120)))
            .unwrap_or_default();
        let mut top = row().center_y().gap(S2).child(sorts).child(
            parts::words(path, th.text_3)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        );
        if d.channel.is_some() {
            top = top.child(
                parts::small_btn(
                    "dlg-files-new-folder",
                    t("files.newFolder"),
                    Kind::Plain,
                    th,
                )
                .on_press_tx(|s: &mut Client, tx| s.files_ask(FileAsk::Folder(None), tx)),
            );
        }
        if can_upload {
            top = top.child(
                parts::small_btn("dlg-files-upload", t("files.upload"), Kind::Plain, th)
                    .on_press_tx(|s: &mut Client, tx| s.files_upload_pick(tx)),
            );
        }
        let ask = d
            .ask
            .as_ref()
            .map(|a| self.files_ask_view(&a.0, &a.1, &folders, d, cx));
        col()
            .gap(S4)
            .h(600.0)
            .child(self.title(title, cx))
            .child(top)
            .children(ask)
            .child(row().grow(1.0).min_h(0.0).gap(S4).child(tree).child(list))
    }

    /// What stands where a channel would: adding a server, connecting,
    /// a server that wants an invite, one that cannot be reached. Each of
    /// them but the first, as the web's, lets the server be taken off the
    /// list.
    pub(super) fn conn_state(&self, _cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let center = col().grow(1.0).center().gap(S4).padding(S6);
        let Some(s) = self.active_server() else {
            return center
                .child(parts::words(t("sidebar.conn.addToBegin"), th.text_2))
                .child(
                    parts::btn("dlg-conn-add", t("sidebar.addServer"), Kind::Primary, th)
                        .on_press_tx(|s: &mut Client, tx| {
                            s.open(Dialog::AddServer(AddServer::new()), tx);
                        }),
                );
        };
        let key = s.key.clone();
        let name = s.name();
        let retry = |id: &'static str, label: String, key: Key| {
            parts::btn(id, label, Kind::Plain, th).on_press(move |s: &mut Client| {
                s.send(Cmd::Retry {
                    server: key.clone(),
                    trust: false,
                    invite: None,
                });
            })
        };
        // Whatever came of the address, the way to take it off the list is
        // right here: not where the server is up.
        let remove = || {
            let (k, n) = (key.clone(), cut(&name, 48));
            parts::btn(
                "dlg-conn-remove",
                t("sidebar.menu.removeFromList"),
                Kind::Quiet,
                th,
            )
            .on_press_tx(move |this: &mut Client, tx| {
                let confirm = Confirm {
                    title: tp("sidebar.confirm.removeTitle", &[("name", &n)]),
                    body: t("sidebar.confirm.removeBody"),
                    action: t("common.remove"),
                    danger: true,
                    then: Then::Remove(k.clone()),
                };
                this.open(Dialog::Confirm(confirm), tx);
            })
        };
        match s.status.clone() {
            ConnStatus::Online => {
                center.child(parts::words(t("sidebar.conn.noChannels"), th.text_2))
            }
            ConnStatus::Connecting | ConnStatus::Reconnecting => center
                .child(parts::words(
                    tp("sidebar.conn.connecting", &[("name", &name)]),
                    th.text_2,
                ))
                .child(remove()),
            ConnStatus::Offline { tries } => center
                .child(
                    parts::words(
                        tp(
                            "sidebar.conn.offline",
                            &[
                                ("name", &name),
                                ("tries", &tries.to_string()),
                                ("limit", &crate::retry::LIMIT.to_string()),
                            ],
                        ),
                        th.text_2,
                    )
                    .wrap()
                    .max_w(480.0),
                )
                .child(retry(
                    "dlg-conn-try-now",
                    t("sidebar.conn.tryNow"),
                    key.clone(),
                ))
                .child(remove()),
            // Given up on: said so, and left to the person (try again, or
            // take it off the list).
            ConnStatus::Unreachable => center
                .child(
                    parts::words(tp("core.conn.unreachable", &[("name", &name)]), th.danger)
                        .wrap()
                        .max_w(480.0),
                )
                .child(retry(
                    "dlg-conn-retry",
                    t("sidebar.conn.tryAgain"),
                    key.clone(),
                ))
                .child(remove()),
            // As the web's: the invite is asked for where the channel would be.
            ConnStatus::NeedsInvite { invalid } => {
                let join = parts::btn("dlg-conn-join", t("sidebar.conn.join"), Kind::Primary, th);
                center
                    .child(parts::words(
                        t(if invalid {
                            "core.conn.inviteInvalid"
                        } else {
                            "sidebar.conn.inviteOnly"
                        }),
                        th.text_2,
                    ))
                    .child(
                        col()
                            .w(320.0)
                            .gap(S4)
                            .child(parts::input(
                                text_input(&self.join, TEXT_M)
                                    .key("dlg-conn-invite")
                                    .single_line()
                                    .placeholder(t("sidebar.conn.inviteField"), th.text_3)
                                    .on_edit(|s: &mut Client| &mut s.join)
                                    .on_input_change(|s: &mut Client, _tx| {
                                        parts::cap(&mut s.join, 300);
                                    })
                                    .on_submit(|s: &mut Client, _tx| s.join_go()),
                                th,
                            ))
                            .child(if trimmed(&self.join).is_empty() {
                                join.disabled(true)
                                    .opacity(0.5)
                                    .hover_fill(th.accent)
                                    .cursor(Cursor::Default)
                            } else {
                                join.on_press(|s: &mut Client| s.join_go())
                            }),
                    )
                    .child(remove())
            }
            ConnStatus::Failed { why, changed } => {
                let k2 = key.clone();
                let mut tries = row().gap(S2).child(retry(
                    "dlg-conn-retry",
                    t("sidebar.conn.tryAgain"),
                    key.clone(),
                ));
                if changed {
                    tries = tries.child(
                        parts::btn(
                            "dlg-conn-trust",
                            t("sidebar.conn.trustIdentity"),
                            Kind::Danger,
                            th,
                        )
                        .on_press(move |s: &mut Client| {
                            s.send(Cmd::Retry {
                                server: k2.clone(),
                                trust: true,
                                invite: None,
                            });
                        }),
                    );
                }
                center
                    .child(
                        parts::words(
                            if changed {
                                t("core.conn.identityChanged")
                            } else {
                                cut(&why, 300)
                            },
                            th.danger,
                        )
                        .wrap()
                        .max_w(480.0),
                    )
                    .child(tries)
                    .child(remove())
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
/// What is said under an entry of the audit log about who stands behind
/// it, and whether to say it as a warning: only an entry its actor signed
/// is shown as theirs, quietly. One nobody signed is the server's word.
fn audit_mark(verified: Option<bool>) -> (&'static str, bool) {
    match verified {
        Some(true) => ("dialogs.audit.signed", false),
        Some(false) => ("dialogs.audit.badSignature", true),
        None => ("native.audit.serverWord", true),
    }
}

/// Where to ask for older entries of the audit log from, if anywhere:
/// where the server said to go on (`next`, which gets past a run of
/// entries this reader is not shown), else the oldest entry here, as for
/// servers from before `next`. Only ever further back than what was asked
/// last (`asked`): a server that says there is more and names no older
/// place is not asked the same again.
fn audit_from(next: Option<i64>, oldest: Option<i64>, asked: Option<i64>) -> Option<i64> {
    let back = |from: &i64| *from > 0 && asked.is_none_or(|asked| *from < asked);
    next.filter(back).or(oldest.filter(back))
}

/// The lists of who may do what (`PERMS` in `ChannelSettings.svelte`):
/// the permission, its words, whether it is a text channel's, whether a
/// voice channel's, and whether everyone may where nothing is set (else
/// moderators and up). The audit log names a changed list by the same
/// words.
const PERMS: [(&str, &str, bool, bool, bool); 8] = [
    ("view", "dialogs.perm.view", true, true, true),
    ("send", "dialogs.perm.send", true, false, true),
    ("react", "dialogs.perm.react", true, false, true),
    (
        "mention_everyone",
        "dialogs.perm.mentionEveryone",
        true,
        false,
        false,
    ),
    (
        "manage_messages",
        "dialogs.perm.manageMessages",
        true,
        false,
        false,
    ),
    ("attach", "dialogs.perm.attach", true, false, true),
    ("speak", "dialogs.perm.speak", false, true, true),
    ("share", "dialogs.perm.share", false, true, true),
];

/// The lists a channel of this kind has; `None` for the lists of all
/// channels, which are every one. A voice channel that is written in
/// (`voice_text`) has a text channel's as well.
fn perms_for(kind: Option<ChannelKind>, voice_text: bool) -> Vec<(&'static str, &'static str)> {
    PERMS
        .iter()
        .filter(|(_, _, text, voice, _)| match kind {
            None => true,
            Some(ChannelKind::Voice) => *voice || (voice_text && *text),
            Some(_) => *text,
        })
        .map(|(perm, label, ..)| (*perm, *label))
        .collect()
}

/// Whom a list names (`subjectName` on the web): a member, a group, or
/// a role and everyone above it. What is none of these is shown cut.
fn subject_name(state: &State, subject: &str) -> String {
    if let Some(user) = subject.strip_prefix("u:") {
        return cut(&state.name_of(user), 32);
    }
    if let Some(group) = subject.strip_prefix("g:") {
        return state
            .groups
            .iter()
            .find(|g| g.id == group)
            .map_or_else(|| t("core.acl.deletedGroup"), |g| cut(&g.name, 32));
    }
    match subject {
        "r:member" => t("core.acl.everyone"),
        "r:mod" => t("core.acl.modsUp"),
        "r:admin" => t("core.acl.admins"),
        "r:owner" => t("core.acl.owner"),
        other => cut(other, 32),
    }
}

/// The names an entry of the audit log is put into words with: of a
/// member, and of a channel or a group that is still there (the log
/// outlives both).
struct Names<'a> {
    member: &'a dyn Fn(&str) -> String,
    channel: &'a dyn Fn(&str) -> Option<String>,
    group: &'a dyn Fn(&str) -> Option<String>,
}

impl Names<'_> {
    /// Who an entry of an access list is (`subjectName` on the web).
    fn subject(&self, subject: &str) -> String {
        if let Some(user) = subject.strip_prefix("u:") {
            return (self.member)(user);
        }
        if let Some(group) = subject.strip_prefix("g:") {
            return (self.group)(group).unwrap_or_else(|| t("core.acl.deletedGroup"));
        }
        match subject.strip_prefix("r:") {
            Some("member") => t("core.acl.everyone"),
            Some("mod") => t("core.acl.modsUp"),
            Some("admin") => t("core.acl.admins"),
            Some("owner") => t("core.acl.owner"),
            _ => cut(subject, 32),
        }
    }
}

/// The most subjects of a changed access list that are named in the log.
const MAX_AUDIT_SUBJECTS: usize = 20;

/// One line saying what an entry of the audit log did (`describe` of
/// `Moderation.svelte`). Entries come from every client there is and from
/// servers newer than this program, so nothing in one is taken for
/// granted: what is not understood is said to be that, in words, and never
/// shown as it came. What is shown of it is cut.
fn describe(act: &str, names: &Names<'_>) -> String {
    use serde_json::Value;
    let action = match serde_json::from_str::<Value>(act) {
        Ok(action @ Value::Object(_)) => action,
        _ => return t("dialogs.audit.unknown"),
    };
    let s = |k: &str| {
        action
            .get(k)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned()
    };
    // There, and not null.
    let given = |k: &str| action.get(k).is_some_and(|v| !v.is_null());
    // As a script takes a value for yes.
    let yes = |k: &str| match action.get(k) {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    };
    let user = || (names.member)(&s("user"));
    let channel_of = |k: &str| {
        action
            .get(k)
            .and_then(|v| v.as_str())
            .and_then(names.channel)
    };
    let group_of = |k: &str| action.get(k).and_then(|v| v.as_str()).and_then(names.group);
    // A reason, when there is one, goes after the sentence.
    let reason = action.get("reason").and_then(|v| v.as_str());
    let with = |plain: &str, why: &str, p: &[(&str, &str)]| match reason {
        None => tp(plain, p),
        Some(reason) => {
            let mut all = p.to_vec();
            let r = cut(reason, 200);
            all.push(("reason", &r));
            tp(why, &all)
        }
    };
    match s("k").as_str() {
        "leave" => t("dialogs.audit.leave"),
        "role" => tp(
            match s("role").as_str() {
                "owner" => "dialogs.audit.roleOwner",
                "admin" => "dialogs.audit.roleAdmin",
                "mod" => "dialogs.audit.roleMod",
                "regular" => "dialogs.audit.roleRegular",
                "member" => "dialogs.audit.roleMember",
                _ => "dialogs.audit.roleOther",
            },
            &[("name", &user())],
        ),
        "timeout" => match action.get("until").and_then(|v| v.as_i64()) {
            Some(until) if until != 0 => with(
                "dialogs.audit.timeout",
                "dialogs.audit.timeoutReason",
                &[("name", &user()), ("date", &time::full(until))],
            ),
            _ => tp("dialogs.audit.timeoutEnded", &[("name", &user())]),
        },
        "kick" => with(
            "dialogs.audit.kick",
            "dialogs.audit.kickReason",
            &[("name", &user())],
        ),
        "ban" if yes("purge") => with(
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
        "voice_mute" if yes("on") => tp("dialogs.audit.voiceMuted", &[("name", &user())]),
        "voice_mute" => tp("dialogs.audit.voiceUnmuted", &[("name", &user())]),
        "voice_kick" => tp("dialogs.audit.voiceKick", &[("name", &user())]),
        "invite_create" => t("dialogs.audit.inviteCreate"),
        "invite_revoke" => t("dialogs.audit.inviteRevoke"),
        "channel_create" => tp(
            match s("kind").as_str() {
                "text" => "dialogs.audit.channelText",
                "voice" => "dialogs.audit.channelVoice",
                _ => "dialogs.audit.channelOther",
            },
            &[("name", &cut(&s("name"), 48))],
        ),
        "channel_delete" => t("dialogs.audit.channelDelete"),
        "channel_update" => {
            // One entry can change several things. The sentences are for
            // what the clients send in one; any other mix is said in
            // general.
            let (name, topic, position) = (given("name"), given("topic"), given("position"));
            let renamed = [("name", cut(&s("name"), 48))];
            let renamed: Vec<(&str, &str)> =
                renamed.iter().map(|(k, v)| (*k, v.as_str())).collect();
            match (name, topic, position) {
                (true, false, false) => tp("dialogs.audit.channelRename", &renamed),
                (true, true, false) => tp("dialogs.audit.channelRenameTopic", &renamed),
                (false, true, false) => match channel_of("id") {
                    Some(c) => tp("dialogs.audit.channelTopic", &[("channel", &c)]),
                    None => t("dialogs.audit.channelTopicGone"),
                },
                (false, false, true) => match channel_of("id") {
                    Some(c) => tp("dialogs.audit.channelMove", &[("channel", &c)]),
                    None => t("dialogs.audit.channelMoveGone"),
                },
                _ => t("dialogs.audit.channelChange"),
            }
        }
        "acl_set" => {
            let perm = s("perm");
            let Some((_, label, .., everyone)) = PERMS.iter().find(|(p, ..)| *p == perm) else {
                return t("dialogs.audit.aclOther");
            };
            let subjects: Vec<String> = action
                .get("subjects")
                .and_then(|v| v.as_array())
                .map(|list| {
                    list.iter()
                        .filter_map(|v| v.as_str())
                        .take(MAX_AUDIT_SUBJECTS)
                        .map(|subject| names.subject(subject))
                        .collect()
                })
                .unwrap_or_default();
            let named = cut(&subjects.join(", "), 300);
            let perm = t(label);
            if action.get("channel").and_then(|v| v.as_str()) == Some("") {
                // The list for all channels taken away: who may is what
                // the program starts with.
                let who = if !named.is_empty() {
                    named
                } else if *everyone {
                    t("dialogs.acl.everyone")
                } else {
                    t("dialogs.acl.modsAndUp")
                };
                return tp(
                    "dialogs.audit.aclDefaults",
                    &[("perm", &perm), ("who", &who)],
                );
            }
            let who = if named.is_empty() {
                t("dialogs.audit.aclBackToDefault")
            } else {
                named
            };
            match channel_of("channel") {
                Some(c) => tp(
                    "dialogs.audit.aclChannel",
                    &[("channel", &c), ("perm", &perm), ("who", &who)],
                ),
                None => tp(
                    "dialogs.audit.aclChannelGone",
                    &[("perm", &perm), ("who", &who)],
                ),
            }
        }
        "group_create" => tp(
            "dialogs.audit.groupCreate",
            &[("name", &cut(&s("name"), 32))],
        ),
        "group_update" => match (given("name"), given("color")) {
            (true, true) => tp(
                "dialogs.audit.groupRenameColour",
                &[("name", &cut(&s("name"), 32))],
            ),
            (true, false) => tp(
                "dialogs.audit.groupRename",
                &[("name", &cut(&s("name"), 32))],
            ),
            (false, false) => t("dialogs.audit.groupChange"),
            (false, true) => match group_of("id") {
                Some(g) => tp("dialogs.audit.groupColour", &[("group", &g)]),
                None => t("dialogs.audit.groupColourGone"),
            },
        },
        "group_delete" => t("dialogs.audit.groupDelete"),
        "group_member" => match (yes("on"), group_of("group")) {
            (true, Some(g)) => tp(
                "dialogs.audit.groupAdd",
                &[("name", &user()), ("group", &g)],
            ),
            (true, None) => tp("dialogs.audit.groupAddGone", &[("name", &user())]),
            (false, Some(g)) => tp(
                "dialogs.audit.groupRemove",
                &[("name", &user()), ("group", &g)],
            ),
            (false, None) => tp("dialogs.audit.groupRemoveGone", &[("name", &user())]),
        },
        "server_update" => match (given("name"), given("invites_by"), s("invites_by").as_str()) {
            (true, false, _) => tp(
                "dialogs.audit.renameServer",
                &[("server", &cut(&s("name"), 32))],
            ),
            (false, true, "member") => t("dialogs.audit.invitesByMember"),
            (false, true, "mod") => t("dialogs.audit.invitesByMod"),
            _ => t("dialogs.audit.serverChange"),
        },
        "tables" if yes("on") => t("dialogs.audit.tablesOn"),
        "tables" => t("dialogs.audit.tablesOff"),
        "cases" => {
            let on = action.get("on").and_then(|v| v.as_bool());
            match (on, given("on"), given("group")) {
                (Some(true), _, false) => t("dialogs.audit.casesOn"),
                (Some(false), _, false) => t("dialogs.audit.casesOff"),
                (_, true, _) | (_, _, false) => t("dialogs.audit.casesChange"),
                _ if action.get("group").and_then(|v| v.as_str()) == Some("") => {
                    t("dialogs.audit.casesGroupNone")
                }
                _ => match group_of("group") {
                    Some(g) => tp("dialogs.audit.casesGroup", &[("group", &g)]),
                    None => t("dialogs.audit.casesGroupGone"),
                },
            }
        }
        "case_gift" => tp(
            "dialogs.audit.caseGift",
            &[
                ("name", &user()),
                (
                    "n",
                    &action
                        .get("n")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0)
                        .to_string(),
                ),
            ],
        ),
        "file_move" => tp(
            "dialogs.audit.fileMove",
            &[
                ("from", &cut(&s("from"), 80)),
                (
                    "to",
                    &cut(
                        &format!(
                            "{}/{}",
                            Some(s("folder")).filter(|f| f != "/").unwrap_or_default(),
                            s("name")
                        ),
                        80,
                    ),
                ),
            ],
        ),
        "file_delete" => tp(
            "dialogs.audit.fileDelete",
            &[("name", &cut(&s("name"), 80))],
        ),
        "message_delete" => match action.get("author").and_then(|v| v.as_str()) {
            Some(a) => tp(
                "dialogs.audit.messageDelete",
                &[("name", &(names.member)(a))],
            ),
            None => t("dialogs.audit.messageDeleteSomeone"),
        },
        _ => t("dialogs.audit.unknown"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // fix-06: an audit entry nobody signed is not shown like a signed one
    #[test]
    fn an_entry_nobody_signed_is_shown_as_the_servers_word() {
        assert_eq!(audit_mark(Some(true)), ("dialogs.audit.signed", false));
        let (unsigned, warn) = audit_mark(None);
        assert!(warn, "shown like a signed entry");
        assert_ne!(t(unsigned), unsigned, "no words for it");
        assert!(audit_mark(Some(false)).1);
    }

    fn member(u: &str) -> String {
        format!("<{}>", cut(u, 8))
    }

    fn channel(c: &str) -> Option<String> {
        (c == "c1").then(|| "general".to_owned())
    }

    fn group(g: &str) -> Option<String> {
        (g == "g1").then(|| "Crew".to_owned())
    }

    const NAMES: Names<'static> = Names {
        member: &member,
        channel: &channel,
        group: &group,
    };

    fn said(act: serde_json::Value) -> String {
        describe(&act.to_string(), &NAMES)
    }

    #[test]
    fn every_action_of_the_audit_log_has_its_sentence() {
        use serde_json::json;
        let all = [
            (json!({"k": "leave"}), "left the server"),
            (
                json!({"k": "role", "user": "u", "role": "regular"}),
                "made <u> a member",
            ),
            (
                json!({"k": "role", "user": "u", "role": "member"}),
                "made <u> a guest",
            ),
            (
                json!({"k": "role", "user": "u", "role": "king"}),
                "changed the role of <u>",
            ),
            (
                json!({"k": "timeout", "user": "u", "until": 0}),
                "ended the timeout of <u>",
            ),
            (
                json!({"k": "timeout", "user": "u"}),
                "ended the timeout of <u>",
            ),
            (
                json!({"k": "ban", "user": "u", "purge": false}),
                "banned <u>",
            ),
            (
                json!({"k": "ban", "user": "u", "purge": true, "reason": "spam"}),
                "banned <u> and deleted their recent messages — spam",
            ),
            (
                json!({"k": "channel_create", "kind": "stage", "name": "x"}),
                "created the channel x",
            ),
            (
                json!({"k": "channel_update", "id": "c1", "name": "new"}),
                "renamed a channel to new",
            ),
            (
                json!({"k": "channel_update", "id": "c1", "name": "new", "topic": ""}),
                "renamed a channel to new and changed its topic",
            ),
            (
                json!({"k": "channel_update", "id": "c1", "topic": "t"}),
                "changed the topic of the channel general",
            ),
            (
                json!({"k": "channel_update", "id": "gone", "topic": "t"}),
                "changed the topic of a channel that no longer exists",
            ),
            (
                json!({"k": "channel_update", "id": "c1", "position": 2}),
                "moved the channel general in the list",
            ),
            (
                json!({"k": "channel_update", "id": "gone", "position": 2}),
                "moved a channel that no longer exists",
            ),
            (
                json!({"k": "channel_update", "id": "c1", "name": "n", "position": 2}),
                "changed a channel",
            ),
            (
                json!({"k": "channel_update", "id": "c1", "name": null}),
                "changed a channel",
            ),
            (
                json!({"k": "acl_set", "channel": "c1", "perm": "manage_messages",
                       "subjects": ["r:mod", "g:g1", "g:gone", "u:abc", 7]}),
                "changed access to the channel general — Delete others' messages: Moderators and up, Crew, a deleted group, <abc>",
            ),
            (
                json!({"k": "acl_set", "channel": "c1", "perm": "send", "subjects": null}),
                "changed access to the channel general — Write messages: the default again",
            ),
            (
                json!({"k": "acl_set", "channel": "gone", "perm": "view", "subjects": ["r:admin"]}),
                "changed access to a channel that no longer exists — See the channel: Admins",
            ),
            (
                json!({"k": "acl_set", "channel": "", "perm": "mention_everyone"}),
                "changed the access defaults for all channels — Ping @everyone: Moderators and up",
            ),
            (
                json!({"k": "acl_set", "channel": "", "perm": "send", "subjects": []}),
                "changed the access defaults for all channels — Write messages: Everyone",
            ),
            (
                json!({"k": "acl_set", "channel": "c1", "perm": "fly"}),
                "changed an access list",
            ),
            (
                json!({"k": "group_create", "name": "Crew"}),
                "created the group Crew",
            ),
            (
                json!({"k": "group_update", "id": "g1", "name": "Team"}),
                "renamed a group to Team",
            ),
            (
                json!({"k": "group_update", "id": "g1", "name": "Team", "color": "red"}),
                "renamed a group to Team and changed its colour",
            ),
            (
                json!({"k": "group_update", "id": "g1", "color": "red"}),
                "changed the colour of the group Crew",
            ),
            (
                json!({"k": "group_update", "id": "gone", "color": "red"}),
                "changed the colour of a group that no longer exists",
            ),
            (json!({"k": "group_update", "id": "g1"}), "changed a group"),
            (json!({"k": "group_delete", "id": "g1"}), "deleted a group"),
            (
                json!({"k": "group_member", "group": "g1", "user": "u", "on": true}),
                "added <u> to the group Crew",
            ),
            (
                json!({"k": "group_member", "group": "gone", "user": "u", "on": true}),
                "added <u> to a group that no longer exists",
            ),
            (
                json!({"k": "group_member", "group": "g1", "user": "u", "on": false}),
                "removed <u> from the group Crew",
            ),
            (
                json!({"k": "group_member", "group": 5, "user": "u"}),
                "removed <u> from a group that no longer exists",
            ),
            (
                json!({"k": "server_update", "name": "Home"}),
                "renamed the server to Home",
            ),
            (
                json!({"k": "server_update", "invites_by": "member"}),
                "allowed every member to create invites",
            ),
            (
                json!({"k": "server_update", "invites_by": "mod"}),
                "limited creating invites to moderators and up",
            ),
            (
                json!({"k": "server_update", "invites_by": "cats"}),
                "changed the server settings",
            ),
            (
                json!({"k": "server_update", "name": "Home", "invites_by": "mod"}),
                "changed the server settings",
            ),
            (
                json!({"k": "tables", "on": true}),
                "switched tables for games on",
            ),
            (
                json!({"k": "tables", "on": false}),
                "switched tables for games off",
            ),
            (json!({"k": "cases", "on": true}), "switched cases on"),
            (json!({"k": "cases", "on": false}), "switched cases off"),
            (json!({"k": "cases"}), "changed the settings for cases"),
            (
                json!({"k": "cases", "on": true, "group": "g1"}),
                "changed the settings for cases",
            ),
            (
                json!({"k": "cases", "group": ""}),
                "let no group earn cases any more",
            ),
            (
                json!({"k": "cases", "group": "g1"}),
                "let the group Crew earn cases",
            ),
            (
                json!({"k": "cases", "group": "gone"}),
                "let a group earn cases that no longer exists",
            ),
            (
                json!({"k": "case_gift", "user": "u", "n": 3}),
                "gave <u> cases: 3",
            ),
            (
                json!({"k": "case_gift", "user": "u", "n": "many"}),
                "gave <u> cases: 0",
            ),
            (
                json!({"k": "file_move", "from": "/a/x.txt", "folder": "/", "name": "y.txt"}),
                "moved file /a/x.txt to /y.txt",
            ),
            (
                json!({"k": "file_move", "from": "/x.txt", "folder": "/b", "name": "x.txt"}),
                "moved file /x.txt to /b/x.txt",
            ),
            (
                json!({"k": "message_delete"}),
                "deleted a message by someone",
            ),
        ];
        for (act, words) in all {
            assert_eq!(said(act.clone()), words, "{act}");
        }
    }

    #[test]
    fn an_entry_that_is_not_understood_is_never_shown_as_it_came() {
        use serde_json::json;
        let unknown = "did something this version of Schatter does not know";
        for act in ["", "not json", "[1,2]", "7", "\"k\"", "null", "{}"] {
            assert_eq!(describe(act, &NAMES), unknown, "{act}");
        }
        assert_eq!(said(json!({"k": "<b>fly</b>"})), unknown);
        assert_eq!(said(json!({"k": 7})), unknown);
        assert_eq!(said(json!({"k": ["role"]})), unknown);
        // What a sentence takes from an entry is cut, however long it came.
        let long = "x".repeat(10_000);
        for act in [
            json!({"k": "channel_create", "kind": "text", "name": long}),
            json!({"k": "kick", "user": long, "reason": long}),
            json!({"k": "file_move", "from": long, "folder": long, "name": long}),
            json!({"k": "acl_set", "channel": "c1", "perm": "view",
                   "subjects": vec![format!("r:{long}"); 500]}),
            json!({"k": "acl_set", "channel": "c1", "perm": "view",
                   "subjects": vec![format!("u:{long}"); 500]}),
        ] {
            assert!(said(act).chars().count() < 700);
        }
    }

    #[test]
    fn older_entries_are_asked_for_from_where_the_server_says_and_only_further_back() {
        // The first page: from where the server says, past what is hidden.
        assert_eq!(audit_from(Some(40), Some(90), None), Some(40));
        // A page of nothing shown still leads on.
        assert_eq!(audit_from(Some(40), None, None), Some(40));
        assert_eq!(audit_from(Some(40), None, Some(100)), Some(40));
        // A server from before `next`: from the oldest entry here.
        assert_eq!(audit_from(None, Some(90), None), Some(90));
        assert_eq!(audit_from(None, Some(90), Some(190)), Some(90));
        assert_eq!(audit_from(None, None, None), None);
        // A place that is not further back is not asked for again: the
        // oldest entry here is, if that is.
        assert_eq!(audit_from(Some(100), Some(60), Some(100)), Some(60));
        assert_eq!(audit_from(Some(500), Some(60), Some(100)), Some(60));
        assert_eq!(audit_from(Some(500), Some(100), Some(100)), None);
        assert_eq!(audit_from(Some(100), None, Some(100)), None);
        // No log has such a place.
        assert_eq!(audit_from(Some(0), None, None), None);
        assert_eq!(audit_from(Some(-3), Some(-9), None), None);
    }

    fn a_server() -> State {
        let ready: schatter_core::wire::Ready = serde_json::from_value(serde_json::json!({
            "me": {"id": "a".repeat(64), "name": "Me", "role": "owner"},
            "server": {"id": "s", "name": "S"},
            "members": [{"id": "b".repeat(64), "name": "Ida", "role": "member"}],
            "channels": [{"id": "c1", "name": "general", "kind": "text"}],
            "groups": [{"id": "g1", "name": "Crew"}],
        }))
        .unwrap();
        State::new(ready)
    }

    #[test]
    fn an_audit_entry_is_said_in_words_and_never_shown_as_it_came() {
        let state = a_server();
        // The names as the audit log's page has them.
        let member = |u: &str| cut(&state.name_of(u), 32);
        let channel = |id: &str| {
            state
                .channel(id)
                .filter(|c| c.kind != ChannelKind::Dm)
                .map(|c| cut(&c.name, 48))
        };
        let group = |id: &str| {
            state
                .groups
                .iter()
                .find(|g| g.id == id)
                .map(|g| cut(&g.name, 32))
        };
        let names = Names {
            member: &member,
            channel: &channel,
            group: &group,
        };
        let say = |act: serde_json::Value| describe(&act.to_string(), &names);
        let ida = "b".repeat(64);
        let j = |v: serde_json::Value| v;
        // Every sentence has words: none comes out as its key.
        let entries = [
            j(serde_json::json!({"k": "leave"})),
            j(serde_json::json!({"k": "role", "user": ida, "role": "admin"})),
            j(serde_json::json!({"k": "role", "user": ida, "role": "emperor"})),
            j(
                serde_json::json!({"k": "timeout", "user": ida, "until": 1_800_000_000_000i64, "reason": "x"}),
            ),
            j(serde_json::json!({"k": "timeout", "user": ida, "until": 0})),
            j(serde_json::json!({"k": "ban", "user": ida, "purge": 0})),
            j(serde_json::json!({"k": "channel_update", "id": "c1", "name": "n"})),
            j(serde_json::json!({"k": "channel_update", "id": "c1", "name": "n", "topic": "t"})),
            j(serde_json::json!({"k": "channel_update", "id": "c1", "topic": "t"})),
            j(serde_json::json!({"k": "channel_update", "id": "gone", "position": 2})),
            j(serde_json::json!({"k": "channel_update", "id": "c1", "name": "n", "position": 2})),
            j(
                serde_json::json!({"k": "acl_set", "channel": "c1", "perm": "send", "subjects": ["r:mod", "g:g1", 7]}),
            ),
            j(
                serde_json::json!({"k": "acl_set", "channel": "", "perm": "manage_messages", "subjects": null}),
            ),
            j(serde_json::json!({"k": "acl_set", "channel": "gone", "perm": "view"})),
            j(serde_json::json!({"k": "acl_set", "channel": "c1", "perm": "fly"})),
            j(serde_json::json!({"k": "group_create", "name": "Crew"})),
            j(serde_json::json!({"k": "group_update", "id": "g1", "color": "#fff"})),
            j(serde_json::json!({"k": "group_update", "id": "g1"})),
            j(serde_json::json!({"k": "group_delete", "id": "g1"})),
            j(serde_json::json!({"k": "group_member", "group": "g1", "user": ida, "on": true})),
            j(serde_json::json!({"k": "group_member", "group": "gone", "user": ida, "on": false})),
            j(serde_json::json!({"k": "server_update", "name": "New"})),
            j(serde_json::json!({"k": "server_update", "invites_by": "member"})),
            j(serde_json::json!({"k": "server_update", "invites_by": "mod"})),
            j(serde_json::json!({"k": "server_update", "name": "New", "invites_by": "mod"})),
            j(serde_json::json!({"k": "tables", "on": true})),
            j(serde_json::json!({"k": "tables", "on": false})),
            j(serde_json::json!({"k": "cases", "on": true})),
            j(serde_json::json!({"k": "cases", "group": ""})),
            j(serde_json::json!({"k": "cases", "group": "g1"})),
            j(serde_json::json!({"k": "cases", "on": true, "group": "g1"})),
            j(serde_json::json!({"k": "case_gift", "user": ida, "n": 3})),
            j(serde_json::json!({"k": "file_move", "from": "/a", "folder": "/", "name": "b"})),
            j(serde_json::json!({"k": "message_delete"})),
        ];
        for act in entries {
            let said = say(act.clone());
            assert!(
                !said.is_empty() && !said.starts_with("dialogs."),
                "{act}: {said}"
            );
            assert!(!said.contains('{'), "{act}: {said}");
            assert_ne!(said, t("dialogs.audit.unknown"), "{act}");
        }
        assert_eq!(
            say(serde_json::json!({"k": "role", "user": ida, "role": "admin"})),
            tp("dialogs.audit.roleAdmin", &[("name", "Ida")])
        );
        assert_eq!(
            say(serde_json::json!({"k": "timeout", "user": ida, "until": 0})),
            tp("dialogs.audit.timeoutEnded", &[("name", "Ida")])
        );
        assert_eq!(
            say(serde_json::json!({"k": "channel_update", "id": "c1", "topic": "t"})),
            tp("dialogs.audit.channelTopic", &[("channel", "general")])
        );
        assert!(
            say(serde_json::json!({"k": "acl_set", "channel": "c1", "perm": "send", "subjects": ["r:mod", "g:g1"]}))
                .ends_with(&format!("{}, Crew", t("core.acl.modsUp")))
        );
        assert_eq!(
            say(serde_json::json!({"k": "file_move", "from": "/a", "folder": "/", "name": "b"})),
            tp("dialogs.audit.fileMove", &[("from", "/a"), ("to", "/b")])
        );
        // What this program does not know, or what is no action at all.
        let unknown = t("dialogs.audit.unknown");
        assert_eq!(
            say(serde_json::json!({"k": "teleport", "user": ida})),
            unknown
        );
        assert_eq!(say(serde_json::json!({"k": 7})), unknown);
        assert_eq!(say(serde_json::json!([1, 2])), unknown);
        assert_eq!(say(serde_json::json!("leave")), unknown);
        let raw = |act: &str| describe(act, &names);
        assert_eq!(raw("{"), unknown);
        assert_eq!(raw(""), unknown);
        // A name of any length, and fields that are not what they should be.
        let long = say(serde_json::json!({"k": "group_create", "name": "x".repeat(5000)}));
        assert!(long.chars().count() < 200, "{}", long.len());
        let _ = say(serde_json::json!({"k": "timeout", "user": 4, "until": 1e300, "reason": []}));
        let _ = say(serde_json::json!({"k": "channel_create", "kind": {}, "name": [1]}));
    }

    #[test]
    fn a_channel_has_the_lists_the_web_client_gives_it() {
        let of = |kind, voice_text| {
            perms_for(kind, voice_text)
                .into_iter()
                .map(|(perm, _)| perm)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            of(Some(ChannelKind::Text), false),
            [
                "view",
                "send",
                "react",
                "mention_everyone",
                "manage_messages",
                "attach"
            ]
        );
        assert_eq!(
            of(Some(ChannelKind::Voice), false),
            ["view", "speak", "share"]
        );
        assert_eq!(of(Some(ChannelKind::Voice), true).len(), 8);
        assert_eq!(of(None, false).len(), 8);
        // The same lists, in the same order, as the web client's.
        let web = include_str!("../../../client/src/components/ChannelSettings.svelte");
        let mut at = 0;
        for (perm, label, text, voice, everyone) in PERMS {
            let kinds = match (text, voice) {
                (true, true) => "['text', 'voice']",
                (true, false) => "['text']",
                _ => "['voice']",
            };
            let line = format!(
                "{{ perm: '{perm}', label: '{label}', kinds: {kinds}, everyone: {everyone} }}"
            );
            let found = web[at..].find(&line).unwrap_or_else(|| panic!("{line}"));
            at += found;
            assert_ne!(t(label), label);
        }
        let state = a_server();
        assert_eq!(subject_name(&state, "g:g1"), "Crew");
        assert_eq!(subject_name(&state, "g:gone"), t("core.acl.deletedGroup"));
        assert_eq!(subject_name(&state, "r:member"), t("core.acl.everyone"));
        assert_eq!(
            subject_name(&state, &format!("u:{}", "b".repeat(64))),
            "Ida"
        );
        assert!(subject_name(&state, &"x".repeat(900)).chars().count() < 40);
    }

    #[test]
    fn a_number_of_sounds_steps_within_its_bounds_whatever_a_server_said() {
        assert_eq!(stepped(3, 1), 4);
        assert_eq!(stepped(0, -1), 0);
        assert_eq!(stepped(64, 1), 64);
        assert_eq!(stepped(i32::MAX as u32, 1), 64);
        assert_eq!(stepped(u32::MAX, -1), 63);
    }

    #[test]
    fn the_folders_listed_have_an_end() {
        let mut folders = vec!["/".to_owned()];
        add_folders(&mut folders, "/a/b/");
        add_folders(&mut folders, "a");
        assert_eq!(folders, ["/", "/a", "/a/b"]);
        for n in 0..2 * MAX_FOLDERS {
            add_folders(&mut folders, &format!("/x/{n}"));
        }
        assert_eq!(folders.len(), MAX_FOLDERS);
    }

    #[test]
    fn what_is_typed_for_a_server_is_read_as_the_web_reads_it() {
        let key = |s: &str| parse_address(s).map(|(k, _, _)| k);
        assert_eq!(
            key("chat.example.org").as_deref(),
            Some("https://chat.example.org")
        );
        assert_eq!(
            key("  https://Chat.example.org/ ").as_deref(),
            Some("https://chat.example.org")
        );
        assert_eq!(
            key("localhost:8080").as_deref(),
            Some("http://localhost:8080")
        );
        assert_eq!(
            key("LOCALHOST:8080").as_deref(),
            Some("http://localhost:8080")
        );
        assert_eq!(
            key("192.168.1.4:9000").as_deref(),
            Some("http://192.168.1.4:9000")
        );
        // Without HTTPS only this computer or a network of one's own.
        assert_eq!(key("http://chat.example.org:81"), None);
        assert_eq!(key("http://10.example.org"), None);
        assert_eq!(
            key("10.example.org").as_deref(),
            Some("https://10.example.org")
        );
        assert_eq!(key("nas.local:81").as_deref(), Some("http://nas.local:81"));
        assert_eq!(
            key("http://172.20.0.4:81").as_deref(),
            Some("http://172.20.0.4:81")
        );
        assert_eq!(
            parse_address("https://chat.example.org/#invite=abc123"),
            Some((
                "https://chat.example.org".into(),
                Some("abc123".into()),
                None
            ))
        );
        assert_eq!(
            parse_address("chat.example.org/#/claim=tok&x=1"),
            Some(("https://chat.example.org".into(), None, Some("tok".into())))
        );
        assert_eq!(
            parse_address("http://127.0.0.1:4000#claim=tok"),
            Some(("http://127.0.0.1:4000".into(), None, Some("tok".into())))
        );
        // No code where none is given, and no address where none is.
        assert_eq!(
            parse_address("chat.example.org#invite="),
            Some(("https://chat.example.org".into(), None, None))
        );
        for bad in [
            "",
            "   ",
            "#invite=abc",
            "ftp://chat.example.org",
            "https://",
            "a b",
        ] {
            assert_eq!(parse_address(bad), None, "{bad:?}");
        }
        // Long, odd, hostile: an answer, not a panic.
        let _ = parse_address(&"#&=".repeat(10_000));
        let _ = parse_address(&format!("é://{}", "ü".repeat(5_000)));
    }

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
