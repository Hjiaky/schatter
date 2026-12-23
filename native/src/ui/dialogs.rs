//! What opens over the window (`Dialogs.svelte`, `Moderation.svelte`,
//! `ChannelSettings.svelte`, `FileBrowser.svelte`), the menus, and what
//! stands where a channel would when there is none.

use std::time::{Duration, Instant};

use rune::{
    Align, Cursor, Cx, El, FileDialogOptions, PointerButton, PointerEvent, ScrollSpec, Side,
    SurfaceFit, TextEdit, Tx, col, el, row, text, text_input,
};
use schatter_core::wire::{
    Action, AuditEntry, Ban, ChannelKind, FileEntry, InviteInfo, Request, Role,
};

use super::i18n::{t, tn, tp};
use super::icons::icon;
use super::parts::{self, Kind, Named};
use super::theme::*;
use super::{Acting, Client, Dialog, MenuKind, cut, time};
use crate::fetch::{Progress, Wanted};
use crate::net::{Cmd, ConnStatus, Key};

/// Where a dialog's field is in the state, if the dialog is still open.
type Pick = fn(&mut Client) -> Option<&mut TextEdit>;

/// What a field holds, without the room around it.
fn trimmed(field: &TextEdit) -> String {
    field.text.trim().to_owned()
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
}

pub struct CreateChannel {
    pub server: Key,
    pub kind: ChannelKind,
    pub name: TextEdit,
    /// Who is to see it, on a server that has guests; `None` where it
    /// does not, or where nothing was chosen.
    pub sees: Option<Sees>,
}

/// Who may see a channel, as the settings offer it. It is the channel's
/// `view` list, said in words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sees {
    All,
    Members,
    Mods,
    /// Any other list: people and groups.
    Some,
}

impl Sees {
    /// The list that says it; none for [`Sees::Some`], which is chosen.
    fn list(self) -> Option<Vec<String>> {
        let role = match self {
            Sees::All => "r:member",
            Sees::Members => "r:regular",
            Sees::Mods => "r:mod",
            Sees::Some => return None,
        };
        Some(vec![role.to_owned()])
    }

    /// What a list says. Without one of its own a channel is for members
    /// while guest mode is on, and for all while it is off, unless the
    /// server's default is another (`restricted`), which is none of these.
    fn of(list: Option<&Vec<String>>, mode: bool, restricted: bool) -> Option<Self> {
        let Some(list) = list.filter(|l| !l.is_empty()) else {
            return match (restricted, mode) {
                (true, _) => None,
                (false, true) => Some(Sees::Members),
                (false, false) => Some(Sees::All),
            };
        };
        // A role stands for itself and everyone above it.
        let has = |role: &str| list.iter().any(|s| s == role);
        Some(if has("r:member") {
            Sees::All
        } else if list.len() > 1 {
            Sees::Some
        } else if has("r:regular") {
            Sees::Members
        } else if has("r:mod") {
            Sees::Mods
        } else {
            Sees::Some
        })
    }

    fn label(self) -> String {
        t(match self {
            Sees::All => "native.guests.seesAll",
            Sees::Members => "native.guests.seesMembers",
            Sees::Mods => "native.guests.seesMods",
            Sees::Some => "native.guests.seesSome",
        })
    }
}

/// What is asked before guest mode is switched on.
pub struct GuestMode {
    pub server: Key,
    pub promote: bool,
    pub lobby: bool,
    pub name: TextEdit,
}

impl GuestMode {
    pub fn new(client: &Client, server: Key) -> Self {
        // One that guests see already does as a lobby.
        let open = client
            .server(&server)
            .and_then(|s| s.state.as_ref())
            .is_some_and(|st| st.channels.iter().any(|c| c.guests));
        Self {
            server,
            promote: true,
            lobby: !open,
            name: TextEdit::new("Lobby"),
        }
    }
}

impl CreateChannel {
    pub fn new(server: Key, kind: ChannelKind) -> Self {
        let mut name = TextEdit::new("");
        name.focused = true;
        Self {
            server,
            kind,
            name,
            sees: None,
        }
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
            reason: TextEdit::new(""),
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
        let name = TextEdit::new(
            s.and_then(|s| s.state.as_ref())
                .map_or("", |state| state.server.name.as_str()),
        );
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
    /// The channel in view; `""` for all of them, which admins see.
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
    /// What the names in the list of all channels are to hold.
    pub filter: TextEdit,
    /// The list of all channels was cut at its newest.
    pub more: bool,
    /// When that list was asked for and has not come yet, and whether
    /// something changed since: any channel changes it, so it is asked
    /// for again only once it is there.
    pub asked: Option<Instant>,
    pub again: bool,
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
            filter: TextEdit::new(""),
            more: false,
            asked: None,
            again: false,
        }
    }

    /// Whether the files of all channels are in view.
    fn all(&self) -> bool {
        self.channel.as_deref() == Some("")
    }

    /// Whether to ask for the list of all channels now that something in
    /// it changed. An answer that never comes (a refusal) is not waited
    /// for longer than this.
    fn ask_all_again(&mut self, now: Instant) -> bool {
        let waiting = self
            .asked
            .is_some_and(|at| now.duration_since(at) < Duration::from_secs(5));
        self.again = waiting;
        if !waiting {
            self.asked = Some(now);
        }
        !waiting
    }

    /// Turns to another channel, or with `""` to all of them. All are
    /// sorted by date, one by name.
    fn turn_to(&mut self, channel: String) {
        self.sort = if channel.is_empty() { 2 } else { 0 };
        self.asked = channel.is_empty().then(Instant::now);
        self.channel = Some(channel);
        self.folder = "/".into();
        self.entries.clear();
        self.made.clear();
        self.ask = None;
        self.problem = None;
        self.filter = TextEdit::new("");
        self.more = false;
        self.again = false;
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
        let host = address.to_ascii_lowercase();
        let local = ["localhost", "127.", "10.", "192.168.", "[::1]"]
            .iter()
            .any(|p| host.starts_with(p));
        format!("{}://{address}", if local { "http" } else { "https" })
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
                d.error = Some(t("core.add.notAddress"));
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
        };
        self.open(Dialog::Invite(d), tx);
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

    pub(super) fn create_channel_go(&mut self, tx: &mut Tx) {
        let Some(Dialog::CreateChannel(d)) = &self.dialog else {
            return;
        };
        let name = trimmed(&d.name);
        if name.is_empty() {
            return;
        }
        let (server, kind, view) = (d.server.clone(), d.kind, d.sees.and_then(Sees::list));
        self.act(
            &server,
            Action::ChannelCreate { name, kind, view },
            Acting::Other,
        );
        self.close(tx);
    }

    /// Switches guest mode on, as was chosen.
    fn guest_mode_go(&mut self, tx: &mut Tx) {
        let Some(Dialog::GuestMode(d)) = &self.dialog else {
            return;
        };
        let name = trimmed(&d.name);
        if d.lobby && name.is_empty() {
            return;
        }
        let action = Action::Guests {
            on: true,
            promote: d.promote,
            lobby: d.lobby.then_some(name),
        };
        let server = d.server.clone();
        self.act(&server, action, Acting::Other);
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

    pub(super) fn open_files(&mut self, mut d: FileBrowser, tx: &mut Tx) {
        let channel = d.channel.clone().or_else(|| {
            let s = self.server(&d.server)?;
            if s.all_files() {
                return Some(String::new());
            }
            s.state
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
        if let Some(channel) = channel {
            d.turn_to(channel);
        }
        self.open(Dialog::Files(d), tx);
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
            (
                Dialog::Files(d),
                Frame::Files {
                    channel,
                    entries,
                    more,
                },
            ) if d.server == key && d.channel.as_deref() == Some(channel) => {
                d.asked = None;
                d.more = *more;
                if std::mem::take(&mut d.again) && d.ask_all_again(Instant::now()) {
                    let _ = self.net.send(Cmd::Request {
                        server: key.to_owned(),
                        request: Request::FilesList {
                            channel: String::new(),
                        },
                    });
                }
                d.entries = entries.iter().take(10_000).cloned().collect();
                let listed: Vec<String> = d.entries.iter().take(20).map(place_of).collect();
                self.trace(|| format!("files {}", listed.join(" ")));
            }
            // Of all channels: a file anywhere changes the list.
            (Dialog::Files(d), frame)
                if d.server == key
                    && d.all()
                    && match frame {
                        Frame::Message { m } => m
                            .meta
                            .as_deref()
                            .is_some_and(|meta| meta.contains("\"files\"")),
                        Frame::FileChanged { .. }
                        | Frame::Deleted { .. }
                        | Frame::Purged { .. }
                        | Frame::ChannelDeleted { .. } => true,
                        _ => false,
                    } =>
            {
                if d.ask_all_again(Instant::now()) {
                    let _ = self.net.send(Cmd::Request {
                        server: key.to_owned(),
                        request: Request::FilesList {
                            channel: String::new(),
                        },
                    });
                }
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
        // Nothing wide at the place itself, and the menu hung from it:
        // that keeps it eight pixels inside the window.
        Some(
            el().key("menu-at")
                .absolute(x, y)
                .child(self.menu_popover(items, cx).anchored(
                    "menu-at",
                    Side::Bottom,
                    Align::Start,
                    0.0,
                )),
        )
    }

    fn menu_items(&self, kind: &MenuKind, cx: &mut Cx<Client>) -> Vec<El> {
        match kind {
            MenuKind::Server(key) => self.server_menu(key, cx),
            MenuKind::Member { server, user } => self.member_card(server, user, cx),
            MenuKind::Volume(user) => self.volume_menu(user, cx),
            MenuKind::Games(key) => self.games_menu(key, cx),
            MenuKind::Share => self.share_menu(cx),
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
        // A window is read from the screen where it stands (X11, Windows):
        // said where one is chosen, so nobody takes it for the window alone.
        let windows = schatter_video::capture::targets()
            .iter()
            .any(|t| matches!(t, schatter_video::capture::Target::Window { .. }));
        if windows {
            targets_list = targets_list.child(parts::hint(t("native.share.windowNote"), th));
        }
        vec![
            col()
                .w(288.0)
                .padding(S2)
                .gap(S3)
                .child(parts::field(t("native.share.what"), targets_list, th))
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
                    }),
                ),
        ]
    }

    /// The dialog open over everything, if one is.
    pub(super) fn dialog_view(&self, cx: &mut Cx<Client>) -> Option<El> {
        let th = &self.th;
        let dialog = self.dialog.as_ref()?;
        let (body, width) = match dialog {
            Dialog::AddServer(d) => (self.add_server_view(d, cx), 416.),
            Dialog::Confirm(c) => (self.confirm_view(c, cx), 416.),
            Dialog::Invite(d) => (self.invite_view(d, cx), 520.),
            Dialog::CreateChannel(d) => (self.create_channel_view(d, cx), 416.),
            Dialog::Notifications(key) => (self.notifications_view(key, cx), 520.),
            Dialog::Moderate(d) => (self.moderate_view(d, cx), 520.),
            Dialog::Moderation(d) => (self.moderation_view(d, cx), 720.),
            Dialog::Groups(d) => (self.groups_view(d, cx), 520.),
            Dialog::ChannelSettings(d) => (self.channel_settings_view(d, cx), 720.),
            Dialog::ServerSettings(d) => (self.server_settings_view(d, cx), 520.),
            Dialog::GuestMode(d) => (self.guest_mode_view(d, cx), 520.),
            Dialog::Files(d) => (self.files_view(d, cx), 920.),
            Dialog::Picture(w) => (self.picture_view(w, cx), 920.),
            Dialog::Settings(d) => (self.settings_view(d, cx), 720.),
            Dialog::Emoji(p) => (self.emoji_view(p, cx), 0.),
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
                        }
                        s.make_invite();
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
                        }
                        s.make_invite();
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
                            .child(
                                text(link.unwrap_or_else(|| t("dialogs.invite.creating")))
                                    .font(TEXT_S.mono())
                                    .color(th.text)
                                    .nowrap(),
                            ),
                    )
                    .child(
                        parts::btn("dlg-copy-invite", t("common.copy"), Kind::Primary, th)
                            .on_press_tx(move |s: &mut Client, tx| {
                                if let Some(link) = &copy {
                                    tx.copy(link.clone());
                                    s.say_notice(t("common.copied"));
                                }
                            }),
                    ),
                th,
            ))
            .child(parts::field(t("dialogs.invite.expiresLabel"), expires, th))
            .child(parts::field(t("dialogs.invite.usesLabel"), uses, th))
    }

    fn create_channel_view(&self, d: &CreateChannel, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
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
        // Who is to see it, where there are guests to tell apart.
        let sees = self
            .server(&d.server)
            .and_then(|s| s.state.as_ref())
            .filter(|st| st.server.has("guests"))
            .map(|st| {
                let chosen = d.sees.or(Sees::of(None, st.server.guests, false));
                let mut seg = parts::seg(th);
                for (i, sees) in [Sees::All, Sees::Members, Sees::Mods]
                    .into_iter()
                    .enumerate()
                {
                    seg = seg.child(
                        parts::seg_option(
                            format!("dlg-create-sees-{i}"),
                            sees.label(),
                            chosen == Some(sees),
                            th,
                        )
                        .on_press(move |s: &mut Client| {
                            if let Some(Dialog::CreateChannel(d)) = &mut s.dialog {
                                d.sees = Some(sees);
                            }
                        }),
                    );
                }
                parts::field(
                    t("native.guests.sees"),
                    col()
                        .gap(S1)
                        .child(seg)
                        .child(parts::hint(t("native.guests.seesLater"), th)),
                    th,
                )
            });
        col()
            .gap(S4)
            .child(self.title(t("dialogs.newChannel.title"), cx))
            .child(parts::field(t("dialogs.newChannel.typeLabel"), kinds, th))
            .child(parts::field(
                t("common.name"),
                boxed(
                    &d.name,
                    "dlg-create-name",
                    t("common.name"),
                    48,
                    |s| match &mut s.dialog {
                        Some(Dialog::CreateChannel(d)) => Some(&mut d.name),
                        _ => None,
                    },
                    th,
                )
                .on_submit(|s: &mut Client, tx| s.create_channel_go(tx)),
                th,
            ))
            .children(sees)
            .child(
                row().justify_end().child(
                    parts::btn("dlg-create-go", t("common.create"), Kind::Primary, th)
                        .on_press_tx(|s: &mut Client, tx| s.create_channel_go(tx)),
                ),
            )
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
        .child(row().justify_end().gap(S2).child(
            parts::btn("dlg-moderate-go", t(action), Kind::Danger, th).on_press_tx(
                |s: &mut Client, tx| {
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
                },
            ),
        ))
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
                for (i, e) in d.audit.iter().enumerate() {
                    let what = describe(e, &name_of);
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
                if d.audit_more
                    && let Some(oldest) = d.audit.last().map(|e| e.seq)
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
                            s.send(Cmd::Request {
                                server: k.clone(),
                                request: Request::AuditGet {
                                    before: Some(oldest),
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
                        parts::icon_btn(format!("dlg-gdel-{i}"), "trash", false, th)
                            .named(t("common.delete"))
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
                        32,
                        |s| match &mut s.dialog {
                            Some(Dialog::Groups(d)) => Some(&mut d.name),
                            _ => None,
                        },
                        th,
                    )))
                    .child(
                        parts::btn("dlg-group-add", t("common.add"), Kind::Primary, th).on_press(
                            move |s: &mut Client| {
                                let Some(Dialog::Groups(d)) = &mut s.dialog else {
                                    return;
                                };
                                let name = trimmed(&d.name);
                                if name.is_empty() {
                                    return;
                                }
                                let color = Some(COLOURS[d.colour % COLOURS.len()].to_owned());
                                d.name.clear();
                                s.act(&k, Action::GroupCreate { name, color }, Acting::Other);
                            },
                        ),
                    ),
                th,
            ))
            .child(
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
        let title = match channel {
            Some(c) => tp("dialogs.channel.title", &[("name", &cut(&c.name, 48))]),
            None => t("dialogs.accessDefaults"),
        };
        let mut perms: Vec<(&str, &str)> = vec![("view", "dialogs.perm.view")];
        if kind == ChannelKind::Voice {
            perms.push(("speak", "dialogs.perm.speak"));
            perms.push(("share", "dialogs.perm.share"));
        }
        // A voice channel is written in too, where the server has that.
        if kind != ChannelKind::Voice || state.server.has("voice_text") {
            perms.extend([
                ("send", "dialogs.perm.send"),
                ("react", "dialogs.perm.react"),
                ("mention_everyone", "dialogs.perm.mentionEveryone"),
                ("attach", "dialogs.perm.attach"),
            ]);
        }
        // Whether guests are told apart from members here, and are now.
        let guests = state.server.has("guests");
        let mode = guests && state.server.guests;
        let subject_name = |s: &str| -> String {
            if s == "r:mod" {
                t("dialogs.acl.modsAndUp")
            } else if s == "r:member" {
                Sees::All.label()
            } else if s == "r:regular" {
                Sees::Members.label()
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
                        t("common.name"),
                        48,
                        |s| match &mut s.dialog {
                            Some(Dialog::ChannelSettings(d)) => Some(&mut d.name),
                            _ => None,
                        },
                        th,
                    ),
                    th,
                ))
                .child(parts::field(
                    t("dialogs.channel.topic"),
                    boxed(
                        &d.topic,
                        "dlg-chan-topic",
                        t("dialogs.channel.topic"),
                        200,
                        |s| match &mut s.dialog {
                            Some(Dialog::ChannelSettings(d)) => Some(&mut d.topic),
                            _ => None,
                        },
                        th,
                    ),
                    th,
                ))
                .child(
                    row()
                        .gap(S2)
                        .child(
                            parts::btn("dlg-chan-save", t("common.save"), Kind::Primary, th)
                                .on_press(move |s: &mut Client| {
                                    let Some(Dialog::ChannelSettings(d)) = &s.dialog else {
                                        return;
                                    };
                                    let (name, topic) = (trimmed(&d.name), trimmed(&d.topic));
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
                                }),
                        )
                        .child(
                            parts::btn("dlg-chan-up", t("dialogs.channel.moveUp"), Kind::Plain, th)
                                .on_press_tx(move |s: &mut Client, tx| {
                                    s.move_channel(&k2, &c2, -1, tx)
                                }),
                        )
                        .child(
                            parts::btn(
                                "dlg-chan-down",
                                t("dialogs.channel.moveDown"),
                                Kind::Plain,
                                th,
                            )
                            .on_press_tx(move |s: &mut Client, tx| s.move_channel(&k3, &c3, 1, tx)),
                        ),
                );
        }
        body = body
            .child(
                text(t("dialogs.acl.heading"))
                    .font(TEXT_L)
                    .color(th.text)
                    .wrap(),
            )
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
                    if perm == "mention_everyone" {
                        t("dialogs.acl.modsAndUp")
                    } else if perm == "view" && mode {
                        Sees::Members.label()
                    } else {
                        t("dialogs.acl.everyone")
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
            // Who sees one channel has words of its own below.
            let in_words = perm == "view" && guests && channel.is_some();
            if editing.is_none() && !in_words {
                let (p, current) = (perm.to_owned(), list.cloned().unwrap_or_default());
                head = head.child(
                    parts::small_btn(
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
            let mut entry = col()
                .key(format!("dlg-acl-{perm}"))
                .gap(S2)
                .padding(S3)
                .radius(RADIUS)
                .fill(th.fill)
                .child(head);
            // People and groups are picked as for everything else, below.
            // What the server has set is known once its lists are here.
            if in_words && let Some(c) = channel.filter(|_| d.lists.is_some()) {
                let now = match editing {
                    Some(_) => Some(Sees::Some),
                    None => Sees::of(list, mode, c.restricted),
                };
                let mut seg = parts::seg(th);
                let all = [Sees::All, Sees::Members, Sees::Mods, Sees::Some];
                for (i, sees) in all.into_iter().enumerate() {
                    let (k, c) = (key.clone(), d.channel.clone());
                    let current = list.cloned().unwrap_or_default();
                    let on = now == Some(sees);
                    seg = seg.child(
                        parts::seg_option(format!("dlg-sees-{i}"), sees.label(), on, th).on_press(
                            move |s: &mut Client| {
                                let Some(Dialog::ChannelSettings(d)) = &mut s.dialog else {
                                    return;
                                };
                                let Some(subjects) = sees.list() else {
                                    d.editing = Some(("view".into(), current.clone()));
                                    return;
                                };
                                d.editing = None;
                                if !on {
                                    s.act(
                                        &k,
                                        Action::AclSet {
                                            channel: c.clone(),
                                            perm: "view".into(),
                                            subjects: Some(subjects),
                                        },
                                        Acting::Other,
                                    );
                                }
                            },
                        ),
                    );
                }
                entry = entry.child(seg);
            }
            if let Some(chosen) = editing {
                let mut subjects: Vec<String> = vec!["r:mod".into()];
                if guests {
                    subjects.insert(0, "r:regular".into());
                }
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
                    .child(
                        parts::btn("dlg-icon-remove", t("common.remove"), Kind::Quiet, th)
                            .on_press(move |s: &mut Client| {
                                s.send(Cmd::Request {
                                    server: k2.clone(),
                                    request: Request::SetIcon { data: None },
                                });
                            }),
                    ),
                th,
            ));
        }
        body = body.child(parts::field(
            t("common.name"),
            row()
                .gap(S2)
                .child(row().grow(1.0).min_w(0.0).child(boxed(
                    &d.name,
                    "dlg-server-name",
                    t("common.name"),
                    32,
                    |s| match &mut s.dialog {
                        Some(Dialog::ServerSettings(d)) => Some(&mut d.name),
                        _ => None,
                    },
                    th,
                )))
                .child(
                    parts::btn("dlg-server-rename", t("common.save"), Kind::Primary, th).on_press(
                        move |s: &mut Client| {
                            let Some(Dialog::ServerSettings(d)) = &s.dialog else {
                                return;
                            };
                            let name = trimmed(&d.name);
                            if !name.is_empty() {
                                s.act(
                                    &k3,
                                    Action::ServerUpdate {
                                        name: Some(name),
                                        invites_by: None,
                                    },
                                    Acting::Other,
                                );
                            }
                        },
                    ),
                ),
            th,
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
        // Guest mode is the owner's. On is asked about, off is not.
        let guests = self
            .server(&key)
            .filter(|s| s.role() == Role::Owner && s.has("guests"))
            .and_then(|s| s.state.as_ref())
            .map(|st| st.server.guests);
        if let Some(on) = guests {
            let k = key.clone();
            body = body.child(
                col()
                    .gap(S1)
                    .child(
                        parts::check("dlg-guests-switch", t("native.guests.mode"), on, th)
                            .on_press_tx(move |s: &mut Client, tx| {
                                if on {
                                    let off = Action::Guests {
                                        on: false,
                                        promote: false,
                                        lobby: None,
                                    };
                                    s.act(&k, off, Acting::Other);
                                } else {
                                    let d = GuestMode::new(s, k.clone());
                                    s.open(Dialog::GuestMode(d), tx);
                                }
                            }),
                    )
                    .child(parts::hint(t("native.guests.modeNote"), th)),
            );
        }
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
            body = body.child(parts::field(t("dialogs.sound.lead"), slots, th));
        }
        body
    }

    fn guest_mode_view(&self, d: &GuestMode, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let guests = self
            .server(&d.server)
            .and_then(|s| s.state.as_ref())
            .map_or(0, |st| {
                let plain = |m: &&schatter_core::wire::Member| m.role == Role::Member;
                st.members.values().filter(plain).count()
            });
        let ready = !d.lobby || !trimmed(&d.name).is_empty();
        let go = parts::btn(
            "dlg-guests-go",
            t("native.guests.turnOn"),
            Kind::Primary,
            th,
        );
        col()
            .gap(S4)
            .child(self.title(t("native.guests.mode"), cx))
            .child(parts::words(t("native.guests.about"), th.text_2).wrap())
            .children((guests > 0).then(|| {
                parts::check(
                    "dlg-guests-promote",
                    tn(
                        "native.guests.promote",
                        i64::try_from(guests).unwrap_or(i64::MAX),
                        &[],
                    ),
                    d.promote,
                    th,
                )
                .on_press(|s: &mut Client| {
                    if let Some(Dialog::GuestMode(d)) = &mut s.dialog {
                        d.promote = !d.promote;
                    }
                })
            }))
            .child(
                parts::check("dlg-guests-lobby", t("native.guests.lobby"), d.lobby, th).on_press(
                    |s: &mut Client| {
                        if let Some(Dialog::GuestMode(d)) = &mut s.dialog {
                            d.lobby = !d.lobby;
                        }
                    },
                ),
            )
            .children(d.lobby.then(|| {
                parts::field(
                    t("native.guests.lobbyName"),
                    boxed(
                        &d.name,
                        "dlg-guests-name",
                        t("common.name"),
                        48,
                        |s| match &mut s.dialog {
                            Some(Dialog::GuestMode(d)) => Some(&mut d.name),
                            _ => None,
                        },
                        th,
                    )
                    .on_submit(|s: &mut Client, tx| s.guest_mode_go(tx)),
                    th,
                )
            }))
            .child(
                row()
                    .justify_end()
                    .gap(S2)
                    .child(
                        parts::btn("dlg-guests-cancel", t("common.cancel"), Kind::Quiet, th)
                            .on_press_tx(|s: &mut Client, tx| s.close(tx)),
                    )
                    .child(if ready {
                        go.on_press_tx(|s: &mut Client, tx| s.guest_mode_go(tx))
                    } else {
                        go.disabled(true)
                            .opacity(0.5)
                            .hover_fill(th.accent)
                            .cursor(Cursor::Default)
                    }),
            )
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
        // An admin no longer: nothing of what only admins are shown.
        let all = d.all();
        let listed: &[FileEntry] = match all && !s.all_files() {
            true => &[],
            false => &d.entries,
        };
        // Of all channels, only those of the file that is being moved.
        let of = match d.ask.as_deref() {
            Some((FileAsk::Move(f), _)) => f.channel.as_deref(),
            _ => None,
        };
        // Folders of this channel, as the files name them.
        // What was made here comes first, so that a server's many do not
        // crowd it out.
        let mut folders: Vec<String> = vec!["/".into()];
        for folder in d.made.iter().chain(
            listed
                .iter()
                .filter(|e| !all || (of.is_some() && e.channel.as_deref() == of))
                .map(|e| &e.folder),
        ) {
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
        let first = s
            .all_files()
            .then(|| (String::new(), t("files.allChannels")));
        for (i, (id, name)) in first.into_iter().chain(channels).enumerate() {
            let active = d.channel.as_deref() == Some(id.as_str());
            let (k, c) = (key.clone(), id.clone());
            let glyph = if id.is_empty() { "file" } else { "hash" };
            let mut item = parts::menu_item(format!("dlg-ft-{i}"), Some(glyph), name, false, th);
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
                        d.turn_to(c.clone());
                    }
                }
            }));
            if active && !all {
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
        let wanted = trimmed(&d.filter).to_lowercase();
        let mut entries: Vec<&FileEntry> = listed
            .iter()
            .filter(|e| match all {
                true => e.name.to_lowercase().contains(&wanted),
                false => folder_of(&e.folder) == d.folder,
            })
            .collect();
        // Where a file of the list of all channels is.
        let channel_name = |e: &FileEntry| {
            let c = e.channel.as_deref().and_then(|c| state.channel(c));
            c.map(|c| cut(&c.name, 48)).unwrap_or_default()
        };
        match d.sort {
            1 => entries.sort_by_key(|e| std::cmp::Reverse(e.size)),
            2 => entries.sort_by_key(|e| std::cmp::Reverse(e.ts)),
            3 => entries.sort_by_key(|e| state.name_of(&e.uploader).to_lowercase()),
            4 => entries.sort_by_cached_key(|e| channel_name(e).to_lowercase()),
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
        .chain(all.then(|| t("files.channel")))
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
                !all && f.as_str() != "/"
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
            let in_channel = e.channel.clone().or_else(|| d.channel.clone());
            let (channel, msg) = (in_channel.unwrap_or_default(), e.msg.clone());
            // In the list of all channels, which one it is in: pressed, it
            // opens that channel's files.
            let place = all.then(|| {
                let (k, c) = (key.clone(), channel.clone());
                parts::small_btn(
                    format!("dlg-fchan-{i}"),
                    format!("#{}", channel_name(e)),
                    Kind::Quiet,
                    th,
                )
                .on_press(move |s: &mut Client| {
                    s.send(Cmd::Request {
                        server: k.clone(),
                        request: Request::FilesList { channel: c.clone() },
                    });
                    if let Some(Dialog::Files(d)) = &mut s.dialog {
                        d.turn_to(c.clone());
                    }
                })
            });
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
                .children(place)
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
        let mut top = row().center_y().gap(S2).child(sorts).child(if all {
            boxed(
                &d.filter,
                "dlg-files-filter",
                t("files.filter"),
                255,
                |s| match &mut s.dialog {
                    Some(Dialog::Files(d)) => Some(&mut d.filter),
                    _ => None,
                },
                th,
            )
            .grow(1.0)
            .min_w(0.0)
        } else {
            parts::words(path, th.text_3)
                .truncate()
                .grow(1.0)
                .min_w(0.0)
        });
        if d.channel.is_some() && !all {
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
            .children((all && d.more).then(|| {
                let count = tp("files.onlyNewest", &[("count", &listed.len().to_string())]);
                parts::hint(count, th)
            }))
            .children(ask)
            .child(row().grow(1.0).min_h(0.0).gap(S4).child(tree).child(list))
    }

    fn picture_view(&self, wanted: &Wanted, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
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
        col().gap(S3).child(self.title(name, cx)).child(
            row()
                .w_full()
                .h(h.max(120.))
                .fill(th.media)
                .radius(RADIUS)
                .center()
                .child(match picture {
                    Some(p) => el().size(w, h).pixels_fit(&p, SurfaceFit::Fill),
                    None if self.picture_failed(wanted) => {
                        parts::words(t("core.picture.notRead"), th.on_media)
                    }
                    None => parts::words(t("chat.loading"), th.on_media),
                }),
        )
    }

    /// What stands where a channel would: adding a server, connecting,
    /// a server that wants an invite, one that cannot be reached.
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
        match s.status.clone() {
            ConnStatus::Online if s.is_guest() => center.child(
                parts::words(t("native.guests.waiting"), th.text_2)
                    .wrap()
                    .max_w(480.0),
            ),
            ConnStatus::Online => {
                center.child(parts::words(t("sidebar.conn.noChannels"), th.text_2))
            }
            ConnStatus::Connecting | ConnStatus::Reconnecting => center.child(parts::words(
                tp("sidebar.conn.connecting", &[("name", &name)]),
                th.text_2,
            )),
            ConnStatus::Offline(why) => center
                .child(parts::words(
                    tp("sidebar.conn.offline", &[("name", &name)]),
                    th.text_2,
                ))
                .child(parts::hint(cut(&why, 300), th))
                .child(
                    parts::btn(
                        "dlg-conn-try-now",
                        t("sidebar.conn.tryNow"),
                        Kind::Plain,
                        th,
                    )
                    .on_press(move |s: &mut Client| {
                        s.send(Cmd::Retry {
                            server: key.clone(),
                            trust: false,
                            invite: None,
                        });
                    }),
                ),
            // As the web's: the invite is asked for where the channel would be.
            ConnStatus::NeedsInvite => {
                let join = parts::btn("dlg-conn-join", t("sidebar.conn.join"), Kind::Primary, th);
                center
                    .child(parts::words(t("sidebar.conn.inviteOnly"), th.text_2))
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
            }
            ConnStatus::Failed { why, changed } => {
                let (k1, k2) = (key.clone(), key.clone());
                let mut tries = row().gap(S2).child(
                    parts::btn(
                        "dlg-conn-retry",
                        t("sidebar.conn.tryAgain"),
                        Kind::Plain,
                        th,
                    )
                    .on_press(move |s: &mut Client| {
                        s.send(Cmd::Retry {
                            server: k1.clone(),
                            trust: false,
                            invite: None,
                        });
                    }),
                );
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
            &[("name", &user()), ("role", &cut(&s("role"), 16))],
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
        "guests" if action.get("on").and_then(|v| v.as_bool()) == Some(true) => {
            t("native.audit.guestsOn")
        }
        "guests" => t("native.audit.guestsOff"),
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

    // fix-06: an audit entry nobody signed is not shown like a signed one
    #[test]
    fn an_entry_nobody_signed_is_shown_as_the_servers_word() {
        assert_eq!(audit_mark(Some(true)), ("dialogs.audit.signed", false));
        let (unsigned, warn) = audit_mark(None);
        assert!(warn, "shown like a signed entry");
        assert_ne!(t(unsigned), unsigned, "no words for it");
        assert!(audit_mark(Some(false)).1);
    }

    #[test]
    fn who_sees_a_channel_is_read_from_its_list() {
        let of = |l: &[&str], mode| {
            let list: Vec<String> = l.iter().map(|s| (*s).to_owned()).collect();
            Sees::of(Some(&list), mode, true)
        };
        for sees in [Sees::All, Sees::Members, Sees::Mods] {
            let list = sees.list();
            assert_eq!(Sees::of(list.as_ref(), true, false), Some(sees));
        }
        assert_eq!(of(&["u:a"], true), Some(Sees::Some));
        assert_eq!(of(&["r:mod", "g:a"], true), Some(Sees::Some));
        assert_eq!(of(&["g:a", "r:member"], true), Some(Sees::All));
        assert_eq!(of(&["r:captain"], false), Some(Sees::Some));
        // No list: as the mode has it, unless the server's default says
        // something else, which is not guessed at.
        assert_eq!(Sees::of(None, true, false), Some(Sees::Members));
        assert_eq!(Sees::of(None, false, false), Some(Sees::All));
        assert_eq!(Sees::of(None, true, true), None);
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
        assert_eq!(
            key("http://chat.example.org:81").as_deref(),
            Some("http://chat.example.org:81")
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
            channel: None,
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
    fn the_list_of_all_channels_is_asked_for_one_at_a_time() {
        let mut d = FileBrowser::new("s".into(), None);
        d.turn_to(String::new());
        assert!(d.all() && d.sort == 2);
        let now = Instant::now();
        // The answer to opening it is still out: noted, not asked.
        assert!(!d.ask_all_again(now));
        assert!(d.again);
        // Never answered: not waited for without end.
        assert!(d.ask_all_again(now + Duration::from_secs(6)));
        assert!(!d.again);
        d.turn_to("c".into());
        assert!(!d.all() && d.sort == 0 && d.asked.is_none());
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
