//! What opens over the window (`Dialogs.svelte`, `Moderation.svelte`,
//! `ChannelSettings.svelte`, `FileBrowser.svelte`), the menus, and what
//! stands where a channel would when there is none.

use std::time::{Duration, Instant};

use rune::{
    Align, Cursor, Cx, El, FileDialogOptions, PointerButton, PointerEvent, ScrollSpec, Side,
    TextEdit, Tx, col, el, row, text, text_input,
};
use schatter_core::wire::{
    Action, AuditEntry, Ban, ChannelKind, FileEntry, InviteInfo, Request, Role,
};

use schatter_core::State;

use super::i18n::{t, tn, tp};
use super::parts::{self, Kind, Named, Reach, small};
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
pub(super) fn faded(button: El, th: &Theme) -> El {
    button
        .disabled(true)
        .opacity(0.5)
        .hover_fill(th.accent)
        .cursor(Cursor::Default)
}

/// `parts::field` around a box: the words above it are also its name
/// for a screen reader, as a `<label>` is on the web.
fn boxed_field(label: impl Into<String>, control: El, th: &Theme) -> El {
    let label: String = label.into();
    parts::field(label.clone(), control.label(label), th)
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

/// A dialog's field of a number (`<input type="number">`): one line of
/// digits, at most `max_digits` of them, narrow. What is done with the
/// number is for the caller to say (`on_submit`, `on_focus_change`).
pub(super) fn number_box(
    field: &TextEdit,
    key: &str,
    label: impl Into<String>,
    max_digits: usize,
    pick: Pick,
    th: &Theme,
) -> El {
    parts::input(
        text_input(field, TEXT_M)
            .key(key)
            .role("spinbutton")
            .label(label)
            .single_line()
            .on_edit(rune::edit_access(move |s: &mut Client| s.edit(pick)))
            .on_input_change(move |s: &mut Client, _tx| {
                parts::digits(s.edit(pick), max_digits);
            }),
        th,
    )
    .w(72.0)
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
    /// Who goes there: the key of one of one's identities, or `None` for
    /// a new one made for this server alone.
    pub who: Option<String>,
    /// What the new one is called.
    pub new_name: TextEdit,
}

impl AddServer {
    /// `who`: the identity offered first, the one of the server in view.
    pub fn new(who: &str) -> Self {
        let mut address = TextEdit::new("");
        address.focused = true;
        Self {
            address,
            error: None,
            who: Some(who.to_owned()),
            new_name: TextEdit::new(""),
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
    /// Keep this identity (from a file) beside one's others.
    ImportIdentity(Box<schatter_core::Identity>),
    /// Forget this identity (its key); `exported`, where it was just
    /// written to a file, says where.
    RemoveIdentity {
        id: String,
        exported: Option<String>,
    },
    /// Let go of an encrypted channel that is missing, with its keys.
    ForgetChannel {
        server: Key,
        channel: String,
    },
    /// Switch guest mode off.
    GuestsOff(Key),
    /// Keep the keys here as they are, and leave the keyring alone.
    SealOff,
    /// A notice with a button to close it.
    Nothing,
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
    /// The link shown: one made earlier for these options, or the one asked for.
    pub code: Option<String>,
    pub expires: Option<i64>,
    pub uses: Option<u32>,
    /// A link was asked for with these options, and is on its way.
    pub asked: bool,
    pub copied: bool,
    /// Why the server refused the link that was asked for, as it said it.
    pub error: Option<String>,
    /// The dropdown that is open, if one is.
    pub open: Option<&'static str>,
    /// The link, as a field that can be read, chosen and copied but not
    /// changed (the web's `<input readonly>`).
    pub field: TextEdit,
    /// The links we made ourselves that still let someone in, to be ended
    /// here without a moderator.
    pub mine: Vec<InviteInfo>,
}

/// Of the invites a server lists, those `me` made that still let someone
/// in. A server may list anything: a thousand at most.
fn open_invites(all: &[InviteInfo], me: Option<&str>, now: i64) -> Vec<InviteInfo> {
    all.iter()
        .filter(|i| {
            Some(i.created_by.as_str()) == me
                && i.max_uses.is_none_or(|max| i.uses < max)
                && i.expires_at.is_none_or(|at| at > now)
        })
        .take(1000)
        .cloned()
        .collect()
}

/// How often an invite was used, of how many times it may be.
fn invite_uses(i: &InviteInfo) -> String {
    match i.max_uses {
        Some(max) => tn(
            "dialogs.modInvites.usedOf",
            i64::from(i.uses),
            &[("max", &max.to_string())],
        ),
        None => tn("dialogs.modInvites.used", i64::from(i.uses), &[]),
    }
}

/// When an invite ends, or that it did.
fn invite_end(i: &InviteInfo, now: i64) -> String {
    match i.expires_at {
        Some(at) if at < now => t("dialogs.modInvites.expired"),
        Some(at) => tp("dialogs.modInvites.expires", &[("date", &time::full(at))]),
        None => t("dialogs.modInvites.never"),
    }
}

impl InviteDialog {
    /// The link shown, and its field.
    pub fn set_code(&mut self, code: Option<String>) {
        self.field = TextEdit::new(
            code.as_ref()
                .map(|c| format!("{}/#invite={c}", self.server))
                .unwrap_or_default(),
        );
        self.code = code;
    }
}

/// The invite dialog's link, for [`Client::edit`].
fn invite_field(s: &mut Client) -> Option<&mut TextEdit> {
    match &mut s.dialog {
        Some(Dialog::Invite(d)) => Some(&mut d.field),
        _ => None,
    }
}

/// The notifications of a server, and the dropdown open in them.
pub struct Notify {
    pub server: Key,
    pub open: Option<String>,
}

pub struct CreateChannel {
    pub server: Key,
    pub kind: ChannelKind,
    pub name: TextEdit,
    /// Who is to see it, on a server that has guests; `None` where it
    /// does not, or where nothing was chosen.
    pub sees: Option<Sees>,
    /// Whether the dropdown of who is to see it is open.
    pub open: bool,
    /// It is to be encrypted: chosen here, and never again.
    pub encrypt: bool,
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
    /// What it is in a dropdown: the one entry of its list, or `some`.
    fn value(self) -> &'static str {
        match self {
            Sees::All => "r:member",
            Sees::Members => "r:regular",
            Sees::Mods => "r:mod",
            Sees::Some => "some",
        }
    }

    /// The list that says it; none for [`Sees::Some`], which is chosen.
    fn list(self) -> Option<Vec<String>> {
        (self != Sees::Some).then(|| vec![self.value().to_owned()])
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
            open: false,
            encrypt: false,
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
    /// The colour of the next group, `#rrggbb`, and its picker while open.
    pub colour: String,
    pub picking: Option<super::colour::Picker>,
}

impl Groups {
    pub fn new(server: Key) -> Self {
        Self {
            server,
            name: TextEdit::new(""),
            colour: "#5b8c5a".to_owned(),
            picking: None,
        }
    }
}

pub struct ChannelSettings {
    pub server: Key,
    pub channel: String,
    pub name: TextEdit,
    pub topic: TextEdit,
    pub lists: Option<std::collections::BTreeMap<String, Vec<String>>>,
    /// The server's defaults (the lists of `""`), which a channel without
    /// a list of its own falls back on; only asked for by a channel's own
    /// dialog.
    pub defaults: Option<std::collections::BTreeMap<String, Vec<String>>>,
    /// The permission whose list is being changed, and what is chosen.
    pub editing: Option<(String, Vec<String>)>,
    /// Whether the dropdown of who sees the channel is open.
    pub open: bool,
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
        // As the web client's dialog does: a channel's summary names what
        // the server's defaults say where it has no list of its own.
        if !channel.is_empty() {
            client.send(Cmd::Request {
                server: server.clone(),
                request: Request::AclGet {
                    channel: String::new(),
                },
            });
        }
        Self {
            server,
            channel,
            name,
            topic,
            lists: None,
            defaults: None,
            editing: None,
            open: false,
        }
    }
}

pub struct ServerSettings {
    pub server: Key,
    pub name: TextEdit,
    pub slots: [u32; 3],
    /// What is typed in each slot's field, kept as a number when it is
    /// let go of or Return is pressed.
    pub slot_text: [TextEdit; 3],
    /// Why the picture chosen last could not be used: said under the
    /// picture, as on the web, until another is chosen.
    pub icon_error: Option<String>,
}

impl ServerSettings {
    pub fn new(client: &mut Client, server: Key) -> Self {
        let s = client.server(&server);
        let mut name = TextEdit::new(
            s.and_then(|s| s.state.as_ref())
                .map_or("", |state| state.server.name.as_str()),
        );
        // The name has the keys when the dialog opens, all of it chosen,
        // so that what is typed replaces it, as on the web (`select()`).
        name.focused = true;
        name.set_selection(0, name.text.len());
        let slots = s.map_or([0; 3], |s| {
            let sl = s.soundboard.slots;
            [sl.member, sl.moderator, sl.admin]
        });
        Self {
            server,
            name,
            slots,
            slot_text: slots.map(|n| TextEdit::new(n.to_string())),
            icon_error: None,
        }
    }
}

pub struct FileBrowser {
    pub server: Key,
    /// The channel in view; `""` for all of them, which admins see.
    pub channel: Option<String>,
    pub folder: String,
    pub entries: Vec<FileEntry>,
    /// What the files are sorted by (name, size, date, uploader, channel),
    /// and whether up or down.
    pub sort: u8,
    pub sort_up: bool,
    /// The file whose menu is open, by its id.
    pub menu: Option<String>,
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
            sort_up: true,
            menu: None,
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
    /// sorted by date, the newest first, one by name.
    fn turn_to(&mut self, channel: String) {
        (self.sort, self.sort_up) = if channel.is_empty() {
            (2, false)
        } else {
            (0, true)
        };
        self.asked = channel.is_empty().then(Instant::now);
        self.channel = Some(channel);
        self.folder = "/".into();
        self.entries.clear();
        self.menu = None;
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

/// `%XX` read as the bytes it stands for, as the web client's
/// `decodeURIComponent` does for the code of a link. What is not a
/// well-formed escape, or does not make UTF-8, is taken as written.
fn percent_decoded(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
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
    for part in hash.split('&').take(8) {
        match part.split_once('=') {
            Some(("invite", v)) if !v.is_empty() => invite = Some(percent_decoded(v)),
            Some(("claim", v)) if !v.is_empty() => claim = Some(percent_decoded(v)),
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

/// Where a server's settings hold what is typed in a slot's field.
fn slot_text(c: &mut Client, i: usize) -> Option<&mut TextEdit> {
    match &mut c.dialog {
        Some(Dialog::ServerSettings(d)) => d.slot_text.get_mut(i),
        _ => None,
    }
}

/// The most sounds a role may be given room for.
const MOST_SLOTS: u32 = 64;

/// The number of sounds that is typed: none where there is nothing, at
/// most 64 (`Dialogs.svelte`).
fn typed_slots(text: &str) -> u32 {
    parts::number_in(text, MOST_SLOTS)
}

/// Where a file is, as the server names it in a move or a delete.
/// Whether one may rename, move or delete a file (`canActOnFile`): the
/// rule for deleting messages. One's own; those of anyone below; and among
/// members (guests, where the server has the role between) each other's.
/// Someone who left counts as the lowest.
fn may_act_on_file(me: Role, own: bool, theirs: Option<Role>) -> bool {
    let theirs = theirs.unwrap_or(Role::Member);
    own || theirs < me || (me == Role::Member && theirs == Role::Member)
}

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
        // Who goes: one of one's own, or one made now for this server.
        let (chosen, typed) = (d.who.clone(), trimmed(&d.new_name));
        let who = match chosen {
            Some(who) => who,
            None => {
                let limit = self.own_name_limit();
                let name = if typed.is_empty() {
                    self.self_in_view().name.clone()
                } else {
                    typed
                };
                let Some(name) = crate::names::sendable(&name, limit) else {
                    if let Some(Dialog::AddServer(d)) = &mut self.dialog {
                        d.error = crate::names::error(&name, limit);
                    }
                    return;
                };
                if self.selves.len() > crate::store::MAX_IDENTITIES {
                    if let Some(Dialog::AddServer(d)) = &mut self.dialog {
                        d.error = Some(t("native.identity.tooMany"));
                    }
                    return;
                }
                let Ok(identity) = schatter_core::Identity::generate(&name) else {
                    return;
                };
                let id = identity.id().to_owned();
                self.send(Cmd::AddIdentity(identity));
                id
            }
        };
        // A server that is here and online is only gone to, as on the web:
        // connecting again would close its session first. Unless another
        // goes there now.
        let online = self
            .server(&key)
            .is_some_and(|s| s.status == ConnStatus::Online);
        let another = self.server(&key).is_some() && self.me_on(&key) != who;
        if !online || another || invite.is_some() || claim.is_some() {
            self.send(Cmd::Connect {
                address: key.clone(),
                invite,
                claim,
                who: Some(who),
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
            who: None,
        });
    }

    pub(super) fn confirmed(&mut self, tx: &mut Tx) {
        let Some(Dialog::Confirm(c)) = self.dialog.take() else {
            return;
        };
        let back = self.back_to_under();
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
            Then::GuestsOff(server) => {
                let off = Action::Guests {
                    on: false,
                    promote: false,
                    lobby: None,
                };
                self.act(&server, off, Acting::Other);
            }
            Then::ForgetChannel { server, channel } => {
                self.ask_enc(&server, &channel, crate::net::EncAsk::Forget);
            }
            Then::ImportIdentity(identity) => self.keep_identity(*identity),
            Then::RemoveIdentity { id, .. } => self.send(Cmd::RemoveIdentity(id)),
            Then::SealOff => self.seal_off(),
            Then::Nothing => {}
        }
        if !back {
            self.dialog_opener = None;
            self.focused = false;
        }
    }

    pub(super) fn open_invite(&mut self, server: Key, tx: &mut Tx) {
        // A link that never runs out is a standing door; a week is the
        // default. One made here for that and still good is shown again.
        let expires = Some(7 * 86400);
        let code = self.made_invite(&server, expires, None);
        let mut d = InviteDialog {
            server: server.clone(),
            code: None,
            expires,
            uses: None,
            asked: false,
            copied: false,
            error: None,
            open: None,
            field: TextEdit::new(""),
            mine: Vec::new(),
        };
        d.set_code(code);
        // Nothing is made by opening it: a link is one more way in, and
        // one more line in the audit log.
        self.open(Dialog::Invite(d), tx);
        if self.server(&server).is_some_and(|s| s.has("mod")) {
            self.send(Cmd::Request {
                server,
                request: Request::InviteList,
            });
        }
    }

    /// Ends an invite. A link that lets nobody in is not shown or handed
    /// out again (`made_invite`).
    fn revoke_invite(&mut self, server: &str, code: &str) {
        if let Some(s) = self.server_mut(server) {
            s.invites.retain(|_, (made, _)| made != code);
        }
        if let Some(Dialog::Invite(d)) = &mut self.dialog
            && d.server == server
            && d.code.as_deref() == Some(code)
        {
            d.set_code(None);
            d.asked = false;
            d.copied = false;
        }
        let code = code.to_owned();
        self.act(server, Action::InviteRevoke { code }, Acting::Other);
    }

    /// The link a new one would be for these options, made here earlier
    /// and good for more than half its life still (`madeInvite`). Asks
    /// for nothing.
    fn made_invite(&self, server: &str, expires: Option<i64>, uses: Option<u32>) -> Option<String> {
        if uses.is_some() {
            return None;
        }
        let life = expires.unwrap_or(0);
        let (code, until) = self.server(server)?.invites.get(&life)?;
        let left = until.saturating_sub(time::now_ms());
        (life == 0 || left > life.saturating_mul(1000) / 2).then(|| code.clone())
    }

    /// Other options: the link for them if one was made, else none until
    /// Create is pressed.
    fn invite_options(&mut self) {
        let Some(Dialog::Invite(d)) = &self.dialog else {
            return;
        };
        let code = self.made_invite(&d.server.clone(), d.expires, d.uses);
        if let Some(Dialog::Invite(d)) = &mut self.dialog {
            d.set_code(code);
            d.asked = false;
            d.copied = false;
            d.error = None;
        }
    }

    fn make_invite(&mut self) {
        let Some(Dialog::Invite(d)) = &mut self.dialog else {
            return;
        };
        d.set_code(None);
        d.asked = true;
        d.copied = false;
        d.error = None;
        let (server, expires, uses) = (d.server.clone(), d.expires, d.uses);
        if let Some(s) = self.server_mut(&server) {
            let life = expires.unwrap_or(0);
            s.invite_asked = uses.is_none().then(|| {
                let until = if life == 0 {
                    i64::MAX
                } else {
                    time::now_ms().saturating_add(life.saturating_mul(1000))
                };
                (life, until)
            });
        }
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

    /// Saves a channel's name and topic, sending only what changed: a name
    /// left as it is, or emptied, is not changed, and one that changed and
    /// that the server would refuse stops the save.
    fn save_channel(&mut self) {
        let Some(Dialog::ChannelSettings(d)) = &self.dialog else {
            return;
        };
        let (key, id) = (d.server.clone(), d.channel.clone());
        let (name, topic) = (crate::names::clean(&d.name.text), trimmed(&d.topic));
        let limit = self.name_limit(&key, NameOf::Channel);
        let Some(c) = self
            .server(&key)
            .and_then(|s| s.state.as_ref())
            .and_then(|st| st.channel(&id))
        else {
            return;
        };
        let name = Some(name).filter(|n| !n.is_empty() && *n != c.name);
        if name
            .as_deref()
            .is_some_and(|n| crate::names::problem(n, limit).is_some())
        {
            return;
        }
        let topic = Some(topic).filter(|t| *t != c.topic);
        if name.is_none() && topic.is_none() {
            return;
        }
        self.act(
            &key,
            Action::ChannelUpdate {
                id,
                name,
                topic,
                position: None,
            },
            Acting::Other,
        );
    }

    /// Renames the server as its settings say, and closes them, as the
    /// web's form does; a name left as it is is not sent.
    fn rename_server_go(&mut self, tx: &mut Tx) {
        let Some(Dialog::ServerSettings(d)) = &self.dialog else {
            return;
        };
        let key = d.server.clone();
        let limit = self.name_limit(&key, NameOf::Server);
        // What a server would refuse is said under the field, not sent.
        let Some(name) = crate::names::sendable(&d.name.text, limit) else {
            return;
        };
        let same = self
            .server(&key)
            .and_then(|s| s.state.as_ref())
            .is_some_and(|st| st.server.name == name);
        if !same {
            self.trace(|| format!("server name {name}"));
            self.act(
                &key,
                Action::ServerUpdate {
                    name: Some(name),
                    invites_by: None,
                },
                Acting::Other,
            );
        }
        self.close(tx);
    }

    /// Makes the group named in the groups' dialog, in its colour.
    fn group_go(&mut self) {
        let Some(Dialog::Groups(d)) = &mut self.dialog else {
            return;
        };
        // A group's name is held to a person's limit.
        let server = d.server.clone();
        let limit = self.name_limit(&server, NameOf::Person);
        let Some(Dialog::Groups(d)) = &mut self.dialog else {
            return;
        };
        let Some(name) = crate::names::sendable(&d.name.text, limit) else {
            return;
        };
        if let Some(p) = d.picking.take() {
            d.colour = p.colour();
        }
        let color = super::colour::parse(&d.colour).map(|_| d.colour.clone());
        d.name.clear();
        self.act(&server, Action::GroupCreate { name, color }, Acting::Other);
    }

    pub(super) fn create_channel_go(&mut self, tx: &mut Tx) {
        let Some(Dialog::CreateChannel(d)) = &self.dialog else {
            return;
        };
        let limit = self.name_limit(&d.server, NameOf::Channel);
        let Some(name) = crate::names::sendable(&d.name.text, limit) else {
            return;
        };
        let (server, kind, view) = (d.server.clone(), d.kind, d.sees.and_then(Sees::list));
        if d.encrypt
            && kind == ChannelKind::Text
            && self.server(&server).is_some_and(super::Server::can_encrypt)
        {
            self.ask_enc(&server, "", crate::net::EncAsk::Create(name));
            return self.close(tx);
        }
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
        let limit = self.name_limit(&d.server, NameOf::Channel);
        let name = crate::names::sendable(&d.name.text, limit);
        if d.lobby && name.is_none() {
            return;
        }
        let action = Action::Guests {
            on: true,
            promote: d.promote,
            lobby: name.filter(|_| d.lobby),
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
        // A list of folders to move into has no field to write in. The
        // name to change is chosen whole, as on the web.
        field.focused = !matches!(ask, FileAsk::Move(_));
        field.set_selection(0, field.text.len());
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
        // Escape, or a press beside it, takes back the question, not the
        // browser: the web's question is a modal of its own.
        let panel = col()
            .gap(S2)
            .padding(S3)
            .radius(RADIUS)
            .fill(th.fill)
            .modal(true, |s: &mut Client| {
                if let Some(Dialog::Files(d)) = &mut s.dialog {
                    d.ask = None;
                    d.problem = None;
                }
            });
        let cancel = parts::btn("dlg-files-ask-cancel", t("common.cancel"), Kind::Quiet, th)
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
                // A folder, with a folder's icon (native: the web's has
                // a file's, which says the wrong thing).
                let key = format!("dlg-files-move-to-{i}");
                // Where the file is: not a place to move it to.
                list = list.child(if here {
                    parts::menu_item_off(key, Some("folder"), cut(target, 120), th)
                } else {
                    parts::menu_item(key, Some("folder"), cut(target, 120), false, th).on_press_tx(
                        move |s: &mut Client, tx| s.files_move_to(file.clone(), to.clone(), tx),
                    )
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
        // Made to move a file into, it says so (native: the web's asks
        // for a "New folder" as though nothing were moved).
        let label = match ask {
            FileAsk::Rename(_) => t("files.renameTitle"),
            FileAsk::Folder(Some(f)) => {
                tp("native.files.moveToNew", &[("name", &cut(&f.name, 64))])
            }
            _ => t("files.newFolder"),
        };
        let field_label = match ask {
            FileAsk::Rename(_) => t("common.name"),
            FileAsk::Folder(Some(_)) => tp(
                "native.files.folderInside",
                &[("folder", &cut(&d.folder, 80))],
            ),
            _ => tp("files.nameInside", &[("folder", &cut(&d.folder, 80))]),
        };
        let empty = field.text.trim().is_empty();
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
            .child(boxed_field(field_label, field, th))
            .children(d.problem.clone().map(|p| parts::error_text(p, th)))
            .child(row().justify_end().gap(S2).child(cancel).child({
                let ok = parts::btn("dlg-files-prompt-ok", t("files.ok"), Kind::Primary, th);
                // Nothing to press with no name, as the web's
                // `disabled={!text.trim()}`.
                if empty {
                    faded(ok, th)
                } else {
                    ok.on_press_tx(|s: &mut Client, tx| s.files_ask_go(tx))
                }
            }))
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
                if let Some(paths) = s.file_picked(paths) {
                    s.upload_into(server, channel, folder, paths, tx);
                }
            },
        );
    }

    pub(super) fn open_files(&mut self, mut d: FileBrowser, tx: &mut Tx) {
        // The channel asked for, else all of them for an admin, else the
        // one in view, else the first whose files one may manage.
        let channel = d.channel.clone().or_else(|| {
            let s = self.server(&d.server)?;
            if s.all_files() {
                return Some(String::new());
            }
            let state = s.state.as_ref()?;
            let managed = |c: &&schatter_core::wire::Channel| {
                super::has_chat(state, c)
                    && c.can("manage_messages")
                    && !schatter_proto::is_enc_channel(&c.id)
            };
            s.selected
                .as_deref()
                .and_then(|id| state.channel(id))
                .filter(managed)
                .or_else(|| state.channels.iter().find(managed))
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

    /// Turns the file browser to a channel, or with `""` to all of them,
    /// and asks for its files; where it is there already, to its top.
    fn files_turn(&mut self, channel: &str) {
        let Some(Dialog::Files(d)) = &mut self.dialog else {
            return;
        };
        d.menu = None;
        if d.channel.as_deref() == Some(channel) {
            d.go("/".into());
            return;
        }
        d.turn_to(channel.to_owned());
        let server = d.server.clone();
        self.send(Cmd::Request {
            server,
            request: Request::FilesList {
                channel: channel.to_owned(),
            },
        });
    }

    /// Frames that answer what a dialog asked for.
    pub(super) fn dialog_frame(&mut self, key: &str, frame: &schatter_core::wire::Frame) {
        use schatter_core::wire::Frame;
        let me = self
            .server(key)
            .and_then(|s| s.state.as_ref())
            .map(|st| st.me.id.clone());
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        match (dialog, frame) {
            (Dialog::Invite(d), Frame::Invites { invites }) if d.server == key => {
                d.mine = open_invites(invites, me.as_deref(), time::now_ms());
            }
            // One was made or ended.
            (Dialog::Invite(d), Frame::Acted { .. }) if d.server == key => {
                let _ = self.net.send(Cmd::Request {
                    server: key.to_owned(),
                    request: Request::InviteList,
                });
            }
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
                if d.server == key && (d.channel == *channel || channel.is_empty()) =>
            {
                let kept: std::collections::BTreeMap<String, Vec<String>> = lists
                    .iter()
                    .take(32)
                    .map(|(k, v)| (k.clone(), v.iter().take(500).cloned().collect()))
                    .collect();
                // The defaults' own dialog (`d.channel` empty) is the same
                // frame as its lists.
                let (which, n) = (
                    if d.channel == *channel {
                        "lists"
                    } else {
                        "defaults"
                    },
                    kept.len(),
                );
                if d.channel == *channel {
                    d.lists = Some(kept);
                } else {
                    d.defaults = Some(kept);
                }
                self.trace(|| format!("acl {which} {n}"));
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
        // What is shared, above the voice panel and as wide (`.share-menu`).
        if menu.at.is_none() && matches!(menu.kind, MenuKind::Share) {
            let items = self.share_start(cx);
            return Some(
                self.menu_popover(items, cx)
                    .min_w(0.0)
                    .w(SIDEBAR - 2.0 * S2)
                    .padding(S1)
                    .anchored_fit("voice-panel", Side::Top, Align::Start, S2),
            );
        }
        // Someone's menu from the button on their card: under the button,
        // the card behind it.
        if menu.at.is_none() && matches!(menu.kind, MenuKind::Member { .. }) {
            let items = self.menu_items(&menu.kind, cx);
            return Some(
                self.menu_popover(items, cx)
                    .w(272.0 + S2 * 2.0)
                    .anchored_fit("card-more", Side::Bottom, Align::Start, S2),
            );
        }
        if let (None, MenuKind::Size(key)) = (menu.at, &menu.kind) {
            let items = self.menu_items(&menu.kind, cx);
            // The buttons of a camera are on its left, those of a screen on
            // its right.
            let align = if key.starts_with("camera:") {
                Align::Start
            } else {
                Align::End
            };
            let menu = self.menu_popover(items, cx).padding(S1);
            return Some(menu.anchored_fit(format!("size-{key}"), Side::Bottom, align, S2));
        }
        let (x, y) = menu.at?;
        let items = self.menu_items(&menu.kind, cx);
        let popover = self.menu_popover(items, cx);
        // Someone's menu stands at the pointer, pushed in from the
        // window's edge where it would run past it (`placeMenu`): hung from
        // a place that reaches from the pointer to that edge.
        if matches!(menu.kind, MenuKind::Member { .. }) {
            return Some(
                el().key("menu-at")
                    .pin(Some(x), Some(y), Some(0.0), None)
                    .h(0.0)
                    .child(popover.anchored("menu-at", Side::Bottom, Align::Start, 0.0)),
            );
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
            MenuKind::Member { server, user, .. } => self.person_menu(
                server,
                user,
                self.menu.as_ref().is_some_and(|m| m.at.is_none()),
            ),
            MenuKind::Games(key) => self.games_menu(key, cx),
            MenuKind::Share => self.share_menu(cx),
            MenuKind::Inbox => self.inbox_panel(cx),
            MenuKind::Field(request) => self.field_menu_items(request),
            MenuKind::Message(menu) => self.message_menu(menu),
            MenuKind::Channel { server, channel } => self.channel_menu(server, channel),
            MenuKind::Size(key) => self.size_menu(key),
            MenuKind::Selection { text, all } => self.selection_menu(text, all),
        }
    }

    /// Copy text and Select all, for a selection outside the messages, where
    /// the desktop draws no menu of its own.
    fn selection_menu(&self, selected: &str, all: &str) -> Vec<El> {
        let th = &self.th;
        let (selected, all) = (selected.to_owned(), all.to_owned());
        vec![
            parts::menu_item("sel-copy", None, t("native.menu.copyText"), false, th)
                .px(S2)
                .on_press_tx(move |s: &mut Client, tx| {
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

    /// The entries of a text field's menu, as Rune made them; a pick is
    /// handed back to Rune, which does it on the field.
    fn field_menu_items(&self, request: &rune::FieldMenuRequest) -> Vec<El> {
        let th = &self.th;
        let mut out = Vec::new();
        for entry in request.menu().entries() {
            match entry {
                rune::PopupEntry::Item(item) => {
                    let id = item.id().to_owned();
                    let entry =
                        parts::menu_item(format!("field-{id}"), None, item.title(), false, th);
                    out.push(if item.is_enabled() {
                        entry.on_press_tx(move |s: &mut Client, tx| {
                            tx.resolve_field_menu(Some(&id));
                            s.menu = None;
                        })
                    } else {
                        entry.disabled(true).opacity(0.5).cursor(Cursor::Default)
                    });
                }
                rune::PopupEntry::Separator if !out.is_empty() => {
                    out.push(parts::menu_line(th));
                }
                // Spelling's languages, and what Rune may add: not offered
                // here.
                _ => {}
            }
        }
        out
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
                        s.menu_pressed_away = true;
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

    /// What is shared, as the web asks it when a share starts: text or a
    /// game, each of which starts it. Above them, always in view, what
    /// only this program asks (what is shown, the pointer, the sound) as it
    /// stands, with Change beside it, which opens those choices in place.
    fn share_start(&self, cx: &mut Cx<Client>) -> Vec<El> {
        let th = &self.th;
        let more = self.share_more;
        let mut out = vec![
            row()
                .key("share-now")
                .px(S2)
                .pt(S1)
                .gap(S2)
                .center_y()
                .child(
                    small(self.share_summary(), th.text_2)
                        .wrap()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                )
                .child(
                    parts::small_btn(
                        "share-more-toggle",
                        t("native.share.change"),
                        Kind::Plain,
                        th,
                    )
                    .expanded(more)
                    .on_press(|this: &mut Client| this.share_more = !this.share_more),
                ),
        ];
        if more {
            out.push(
                self.share_settings(false, cx)
                    .key("share-more")
                    .w_full()
                    .px(S2)
                    .py(S2),
            );
        }
        out.push(el().h(1.0).w_full().mt(S1).fill(th.line()));
        out.push(
            row()
                .px(S2)
                .pt(S1)
                .pb(S1)
                .child(small(t("sidebar.share.question"), th.text_3)),
        );
        for (value, label) in [
            ("detail", t("sidebar.share.detail")),
            ("motion", t("sidebar.share.motion")),
        ] {
            out.push(
                parts::menu_item(format!("share-{value}"), None, label, false, th)
                    .px(S2)
                    .on_press(move |this: &mut Client| {
                        this.menu = None;
                        if this.prefs.screen_hint != value {
                            this.prefs.screen_hint = value.into();
                            this.save_prefs();
                        }
                        this.trace(|| format!("share kind {value}"));
                        this.toggle_share();
                    }),
            );
        }
        out
    }

    /// What a share would show now, its pointer and its sound, in a line
    /// ("Shares: the whole screen · pointer · no sound").
    pub(super) fn share_summary(&self) -> String {
        use schatter_video::capture::Target;
        let what = self.share_target().and_then(|key| {
            schatter_video::capture::targets()
                .into_iter()
                .take(32)
                .find(|t| t.key() == key)
        });
        let what = match what {
            Some(Target::Screen) => t("native.share.summaryScreen"),
            Some(Target::Monitor {
                n, width, height, ..
            }) => tp(
                "native.share.monitor",
                &[
                    ("n", &n.to_string()),
                    ("size", &format!("{width} × {height}")),
                ],
            ),
            Some(Target::Window { title, .. }) => {
                tp("native.share.summaryWindow", &[("title", &cut(&title, 40))])
            }
            Some(Target::Portal) => t("native.share.summaryPortal"),
            None => t("native.share.summaryGone"),
        };
        share_summary_words(&what, self.prefs.share_pointer, self.prefs.share_sound)
    }

    /// What a share shows, its pointer and its sound: what only a desktop
    /// program is asked (a browser asks by itself). At a right click on
    /// the Share button.
    fn share_menu(&self, cx: &mut Cx<Client>) -> Vec<El> {
        vec![self.share_settings(true, cx).w(288.0).padding(S2)]
    }

    /// The choices of [`share_menu`](Self::share_menu): one of the targets,
    /// sharp or smooth (`kinds`; where a share starts, those start it and
    /// are not asked again here), the pointer and the sound.
    fn share_settings(&self, kinds: bool, _cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let p = &self.prefs;
        let mut targets_list = col()
            .gap(S1)
            .role("radiogroup")
            .label(t("native.share.what"));
        // The one that holds: the window chosen in this run, or what the
        // settings keep, if it is there; else none is marked.
        let holds = self.share_target();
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
            let chosen = holds.as_deref() == Some(value.as_str());
            targets_list = targets_list.child(
                parts::radio(format!("set-target-{value}"), cut(&label, 60), chosen, th).on_press(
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
                    // One that runs asks at once; else that it will is
                    // said below, as nothing else is to be seen of it.
                    this.share_asks = !this.voice.sharing;
                    this.send(Cmd::AskScreen);
                }),
            );
            let note = if self.share_asks && !self.voice.sharing {
                "native.share.portalAsks"
            } else {
                "native.share.portalAskNote"
            };
            targets_list = targets_list.child(parts::hint(t(note), th));
        }
        // Text or a game: asked where sharing starts, as the web client
        // asks it, and taken by a share that runs.
        let mut kinds_list = col()
            .gap(S1)
            .role("radiogroup")
            .label(t("native.share.kind"));
        for (value, label) in [
            ("detail", t("sidebar.share.detail")),
            ("motion", t("sidebar.share.motion")),
        ] {
            kinds_list = kinds_list.child(
                parts::radio(
                    format!("set-kind-{value}"),
                    label,
                    p.screen_hint == value,
                    th,
                )
                .on_press(move |this: &mut Client| {
                    if this.prefs.screen_hint != value {
                        this.prefs.screen_hint = value.into();
                        this.save_prefs();
                    }
                    this.trace(|| format!("share kind {value}"));
                }),
            );
        }
        // Whose sound: where the programs can be told apart (Linux with
        // PipeWire), those chosen under it; else everything this computer
        // plays, which its words say.
        let apart = self.share_playing.is_some();
        let from = self.programs_list("set-sound").filter(|_| p.share_sound);
        col()
            .gap(S3)
            .child(parts::field(t("native.share.what"), targets_list, th))
            .children(kinds.then(|| parts::field(t("native.share.kind"), kinds_list, th)))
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
                    if apart {
                        t("native.share.soundPrograms")
                    } else {
                        t("native.share.sound")
                    },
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
            }))
    }

    /// Which programs a share carries the sound of (`ShareSound.svelte`):
    /// "Every program", or those ticked, with the ones that play now
    /// listed first. Only where the programs can be told apart (Linux with
    /// PipeWire, `hear_programs`). In the share menu and on the Screen page,
    /// each under keys of its own.
    pub(super) fn programs_list(&self, key: &str) -> Option<El> {
        let th = &self.th;
        let p = &self.prefs;
        let playing = self.share_playing.as_ref()?;
        let pick = p.share_programs.as_ref();
        let mut from = col().gap(S1).child(
            parts::check(
                format!("{key}-every"),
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
        let Some(pick) = pick else {
            return Some(from);
        };
        // A program picked earlier stays in the list while it is quiet, so
        // that it can be let go.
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
                parts::check(format!("{key}-{name}"), cut(&label, 32), on, th)
                    .on_press(move |this: &mut Client| this.pick_program(&name, !on)),
            );
        }
        Some(from)
    }

    /// The dialog open over everything, if one is.
    pub(super) fn dialog_view(&self, cx: &mut Cx<Client>) -> Option<El> {
        let th = &self.th;
        let dialog = self.dialog.as_ref()?;
        // The viewer is the whole window, not a box in it.
        if let Dialog::Picture(v) = dialog {
            return Some(self.viewer_view(v, cx));
        }
        if let Dialog::Film(v) = dialog {
            return Some(self.film_view(v, cx));
        }
        self.dialog_label.take();
        let name = dialog.name();
        let (body, width) = match dialog {
            Dialog::AddServer(d) => (self.add_server_view(d, cx), 416.),
            Dialog::Confirm(c) => (self.confirm_view(c, cx), 416.),
            Dialog::Invite(d) => (self.invite_view(d, cx), 416.),
            Dialog::CreateChannel(d) => (self.create_channel_view(d, cx), 416.),
            Dialog::Readers(d) => (self.readers_view(d, cx), 520.),
            Dialog::Notifications(d) => (self.notifications_view(d, cx), 416.),
            Dialog::Moderate(d) => (self.moderate_view(d, cx), 520.),
            // The web's widths: `wide` 520 and the plain 416.
            Dialog::Moderation(d) => (self.moderation_view(d, cx), 520.),
            Dialog::Groups(d) => (self.groups_view(d, cx), 416.),
            Dialog::ChannelSettings(d) => (self.channel_settings_view(d, cx), 520.),
            Dialog::ServerSettings(d) => (self.server_settings_view(d, cx), 416.),
            Dialog::GuestMode(d) => (self.guest_mode_view(d, cx), 416.),
            Dialog::Files(d) => (self.files_view(d, cx), 920.),
            Dialog::Picture(_) | Dialog::Film(_) => return None,
            Dialog::Settings(d) => (self.settings_view(d, cx), 720.),
            Dialog::Emoji(p) => (self.emoji_view(p, cx), 0.),
            Dialog::NewDm(q) => (self.new_dm_view(q, cx), 416.),
            Dialog::IdentityExport(d) => (self.export_view(d, cx), 416.),
            Dialog::IdentityUnlock(d) => (self.unlock_view(d, cx), 416.),
            Dialog::Collection(d) => (self.collection_view(d, cx), super::cases::DIALOG.0),
            Dialog::GiftCases(d) => (self.gift_cases_view(d, cx), 416.),
            Dialog::Camera(d) => (self.camera_view(d, cx), 416.),
        };
        // The emoji picker floats over the window without a veil, beside
        // the button it was opened from: above it, its right edges in line,
        // below where there is no room. Where that button is not there
        // (its message scrolled away), at the window's foot on the right,
        // where the web client always puts it.
        // A dialog with no field to write in and no button to start on
        // has the keys itself when it opens, ringless and out of the Tab
        // order, as `Modal.svelte`'s panel (`tabindex="-1"`): Tab then
        // goes to its first control, and the close button is not where
        // Return or Space would close it. (What has them is what the
        // panel holds: Rune's modal gives the keys to an `autofocus`
        // inside it, not to itself.)
        let fieldless = matches!(
            dialog,
            Dialog::Invite(_)
                | Dialog::Notifications(_)
                | Dialog::Moderation(_)
                | Dialog::Groups(_)
                | Dialog::ChannelSettings(_)
                | Dialog::Readers(_)
                | Dialog::GuestMode(_)
                | Dialog::Files(_)
                | Dialog::Settings(_)
                | Dialog::Collection(_)
                | Dialog::GiftCases(_)
                | Dialog::Camera(_)
        );
        let body = if fieldless {
            col()
                .key("dlg-body")
                .w_full()
                .shrink()
                .min_h(0.0)
                .focusable(true)
                .tab_index(-1)
                .no_focus_ring()
                .autofocus()
                .child(body)
        } else {
            body
        };
        let float = width == 0.;
        let panel = if float {
            let mut panel = col().child(body);
            if let Dialog::Emoji(p) = dialog {
                panel = panel.anchored(p.opener.clone(), Side::Top, Align::End, S1);
            }
            panel
        } else {
            // `.panel`: the main surface, a larger corner than a float's.
            let panel = parts::float_r(true, RADIUS_L, th)
                .w(width)
                .shrink()
                .max_h(if matches!(dialog, Dialog::Collection(_)) {
                    super::cases::DIALOG.1
                } else {
                    720.0
                })
                .padding(S5)
                .gap(S4)
                .child(body);
            // The collection keeps its height whatever it shows (a case
            // that rolls, what was in it, a shelf that fills), so that its
            // buttons stay under the pointer: what it holds scrolls inside.
            if matches!(dialog, Dialog::Collection(_)) {
                panel.h_full()
            } else {
                panel
            }
        };
        // A key of its own for each, so that one opened from another is a
        // new dialog and not the old one changing its shape. Escape and a
        // press beside it close it; what is behind takes nothing.
        let panel = panel
            .key(format!("dlg-{}", dialog.name()))
            .label(cut(&self.dialog_label.take(), 120))
            // Where the keys are, said for the test that Tab stays in it.
            .on_focus_within_change(move |s: &mut Client, within, _tx| {
                s.trace(|| format!("dialog-focus {name} {within}"));
            })
            // (Out of what is picked to be fused first: the collection stays.)
            .modal_tx(true, |s: &mut Client, tx| {
                if !s.fuse_escape(tx) {
                    s.close(tx);
                }
            });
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
        // The panel is named by it (`aria-labelledby` on the web).
        let label: String = label.into();
        self.dialog_label.replace(label.clone());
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

    /// A dialog whose head stays and whose rest scrolls once the dialog
    /// is taller than the window lets it be (the web's `.panel` has
    /// `overflow: auto`); a dropdown stands over it, not inside it.
    pub(super) fn scrolled(&self, key: &'static str, head: El, rest: El) -> El {
        col().gap(S4).shrink().min_h(0.0).child(head).child(
            col()
                // Anew for each opening: it opens at its top.
                .key(format!("{key}-{}", self.dialog_opened))
                .shrink()
                .min_h(0.0)
                // Room for the focus ring of what is at its edges, which
                // the scrolling would cut, and for the last one below.
                .padding(S1)
                .pb(S3)
                .mx(-S1)
                .scroll(ScrollSpec::default())
                // That there is more, where there is: its edges fade
                // while something is under them.
                .scroll_edge_fade(EDGE_FADE)
                .scroll_margin(EDGE_FADE)
                .child(rest),
        )
    }

    fn add_server_view(&self, d: &AddServer, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        col()
            .gap(S4)
            .child(self.title(t("dialogs.addServer.title"), cx))
            .child(boxed_field(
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
            // What one gives a server by adding it (native: the web's
            // dialog does not say).
            .child(
                parts::hint(t("native.addServer.sees"), th)
                    .key("dlg-add-hint")
                    .mt(-S3),
            )
            .child(self.who_goes(d))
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

    /// Who goes to the server being added: one of one's identities, or a
    /// new one for it alone, with what it is called.
    fn who_goes(&self, d: &AddServer) -> El {
        let th = &self.th;
        let mut list = col().key("dlg-add-who").role("radiogroup").gap(S1);
        for v in &self.selves {
            let on = d.who.as_deref() == Some(v.id.as_str());
            let name = if v.name.trim().is_empty() {
                t("native.identity.unnamed")
            } else {
                cut(&v.name, 32)
            };
            let label = tp(
                "native.addServer.as",
                &[("name", &name), ("short", &parts::fingerprint(&v.id))],
            );
            let id = v.id.clone();
            list = list.child(
                parts::radio(
                    format!("dlg-add-who-{}", &v.id[..v.id.len().min(16)]),
                    label,
                    on,
                    th,
                )
                .on_press(move |s: &mut Client| {
                    if let Some(Dialog::AddServer(d)) = &mut s.dialog {
                        d.who = Some(id.clone());
                        d.error = None;
                    }
                }),
            );
        }
        let new = d.who.is_none();
        list = list.child(
            parts::radio("dlg-add-who-new", t("native.addServer.new"), new, th).on_press(
                |s: &mut Client| {
                    if let Some(Dialog::AddServer(d)) = &mut s.dialog {
                        d.who = None;
                        d.error = None;
                        d.new_name.focused = true;
                        d.address.focused = false;
                    }
                },
            ),
        );
        if new {
            list = list.child(
                col().w_full().pl(16.0 + S3).pt(S1).child(boxed_field(
                    t("common.name"),
                    boxed(
                        &d.new_name,
                        "dlg-add-new-name",
                        self.self_in_view().name.clone(),
                        crate::names::HARD,
                        |s| match &mut s.dialog {
                            Some(Dialog::AddServer(d)) => Some(&mut d.new_name),
                            _ => None,
                        },
                        th,
                    )
                    .on_submit(|s: &mut Client, tx| s.add_server_go(tx)),
                    th,
                )),
            );
        }
        parts::field(
            t("native.addServer.who"),
            list.label(t("native.addServer.who")),
            th,
        )
        .child(parts::hint(t("native.addServer.whoHint"), th))
    }

    fn confirm_view(&self, c: &Confirm, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        // Before an identity is replaced: a way to keep it first, at the
        // left, away from what replaces it.
        let (export, exported) = match &c.then {
            Then::RemoveIdentity { id, exported } => (
                Some({
                    let id = id.clone();
                    parts::btn(
                        "dlg-confirm-export",
                        t("native.identity.exportFirst"),
                        Kind::Plain,
                        th,
                    )
                    .on_press_tx(move |s: &mut Client, tx| s.export_identity(id.clone(), tx))
                }),
                exported.clone(),
            ),
            _ => (None, None),
        };
        col()
            .gap(S4)
            .child(self.title(c.title.clone(), cx))
            .child(parts::words(c.body.clone(), th.text_2).wrap())
            .children(exported.map(|said| {
                parts::small(said, th.text_2)
                    .wrap()
                    .key("dlg-confirm-exported")
                    .role("status")
            }))
            .child(
                row()
                    .justify_end()
                    .gap(S2)
                    .children(export.map(|b| row().grow(1.0).child(b)))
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

    /// A `.select` in a dialog, keyed `id`, and its options while it is
    /// open (`open`), put in `list` to be drawn over the dialog, where
    /// nothing cuts it. `pick` is told the value chosen; `toggle` opens it
    /// (`Some(id)`) and closes it (`None`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn dialog_select(
        &self,
        id: String,
        open: bool,
        options: Vec<(String, String)>,
        chosen: &str,
        list: &mut Option<El>,
        pick: impl Fn(&mut Client, String) + Clone + 'static,
        toggle: impl Fn(&mut Client, Option<String>) + Clone + 'static,
    ) -> El {
        let th = &self.th;
        let label = options
            .iter()
            .find(|(value, _)| value == chosen)
            .map_or_else(String::new, |(_, label)| label.clone());
        if open {
            let items = options
                .into_iter()
                .enumerate()
                .map(|(i, (value, label))| {
                    let picked = value == chosen;
                    let (pick, toggle) = (pick.clone(), toggle.clone());
                    parts::select_option(format!("{id}-{i}"), label, picked, th).on_press(
                        move |c: &mut Client| {
                            toggle(c, None);
                            pick(c, value.clone());
                        },
                    )
                })
                .collect();
            let close = toggle.clone();
            *list = Some(
                parts::select_list(&id, items, th)
                    .modal(true, move |c: &mut Client| close(c, None)),
            );
        }
        let me = id.clone();
        parts::select(id, label, th).on_press(move |c: &mut Client| toggle(c, Some(me.clone())))
    }

    fn invite_view(&self, d: &InviteDialog, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let s = self.server(&d.server);
        let name = s.map(|s| s.name()).unwrap_or_default();
        let online = s.is_some_and(|s| s.status == ConnStatus::Online);
        let link = d.code.as_ref().map(|c| format!("{}/#invite={c}", d.server));
        let creating = d.asked && d.code.is_none();
        let mut list = None;
        let toggle = |c: &mut Client, open: Option<String>| {
            if let Some(Dialog::Invite(d)) = &mut c.dialog {
                // Not while a link is being made (`disabled={creating}`).
                if open.is_some() && d.asked && d.code.is_none() {
                    return;
                }
                d.open = match open.as_deref() {
                    Some("dlg-invite-expires") => Some("dlg-invite-expires"),
                    Some("dlg-invite-uses") => Some("dlg-invite-uses"),
                    _ => None,
                };
            }
        };
        let expires = self.dialog_select(
            "dlg-invite-expires".into(),
            d.open == Some("dlg-invite-expires"),
            vec![
                ("3600".into(), t("dialogs.invite.expiresHour")),
                ("86400".into(), t("dialogs.invite.expiresDay")),
                ("604800".into(), t("dialogs.invite.expiresWeek")),
                ("0".into(), t("dialogs.invite.expiresNever")),
            ],
            &d.expires.unwrap_or(0).to_string(),
            &mut list,
            |c: &mut Client, value: String| {
                if let Some(Dialog::Invite(d)) = &mut c.dialog {
                    d.expires = value.parse::<i64>().ok().filter(|v| *v > 0);
                }
                c.invite_options();
            },
            toggle,
        );
        let uses = self.dialog_select(
            "dlg-invite-uses".into(),
            d.open == Some("dlg-invite-uses"),
            vec![
                ("0".into(), t("dialogs.invite.usesAny")),
                ("1".into(), t("dialogs.invite.usesOnce")),
                ("10".into(), t("dialogs.invite.usesTen")),
            ],
            &d.uses.unwrap_or(0).to_string(),
            &mut list,
            |c: &mut Client, value: String| {
                if let Some(Dialog::Invite(d)) = &mut c.dialog {
                    d.uses = value.parse::<u32>().ok().filter(|v| *v > 0);
                }
                c.invite_options();
            },
            toggle,
        );
        // Faded and out of the way of Tab while a link is being made.
        let (expires, uses) = if creating {
            let off = |e: El| e.disabled(true).opacity(0.5).cursor(Cursor::Default);
            (off(expires), off(uses))
        } else {
            (expires, uses)
        };
        // One button: Copy once there is a link, Create before.
        let button = match &link {
            Some(link) => {
                let link = link.clone();
                parts::btn(
                    "dlg-copy-invite",
                    if d.copied {
                        t("common.copied")
                    } else {
                        t("common.copy")
                    },
                    Kind::Primary,
                    th,
                )
                .on_press_tx(move |s: &mut Client, tx| {
                    tx.copy(link.clone());
                    if let Some(Dialog::Invite(d)) = &mut s.dialog {
                        d.copied = true;
                    }
                })
            }
            None if creating || !online => parts::btn(
                "dlg-create-invite",
                t("dialogs.invite.create"),
                Kind::Primary,
                th,
            )
            .disabled(true)
            .opacity(0.5)
            .hover_fill(th.accent)
            .cursor(Cursor::Default),
            None => parts::btn(
                "dlg-create-invite",
                t("dialogs.invite.create"),
                Kind::Primary,
                th,
            )
            .on_press(|s: &mut Client| s.make_invite()),
        };
        let shown = match &link {
            // Selectable, to be copied by hand as well (`user-select`); in
            // the web's `.mono`, the small size.
            // A field that can be read, reached with Tab, chosen whole as
            // it takes the keys, and copied, but not changed (the web's
            // `<input readonly>` that selects itself on focus).
            Some(_) => text_input(&d.field, TEXT_S.mono())
                .key("dlg-invite-field")
                .single_line()
                .read_only(true)
                .color(th.text)
                .selection_color(th.accent_soft)
                .label(t("dialogs.invite.linkLabel"))
                .on_edit(rune::edit_access(|s: &mut Client| s.edit(invite_field)))
                .on_focus_change(|s: &mut Client, focused, _tx| {
                    if focused && let Some(Dialog::Invite(d)) = &mut s.dialog {
                        let len = d.field.text.len();
                        d.field.set_selection(0, len);
                    }
                }),
            None => text(if creating {
                t("dialogs.invite.creating")
            } else {
                t("dialogs.invite.noLink")
            })
            .font(TEXT_S.mono())
            .color(th.text_3),
        };
        col()
            .gap(S4)
            .child(self.title(t("dialogs.invite.title"), cx))
            .child(parts::field(
                tp("dialogs.invite.lead", &[("name", &name)]),
                row()
                    .gap(S2)
                    .child(
                        // `.input`, read only: the link, cut where the box ends.
                        row()
                            .key("dlg-invite-link")
                            .grow(1.0)
                            .min_w(0.0)
                            .min_h(H_CONTROL)
                            .px(S3)
                            .center_y()
                            .radius(RADIUS_S)
                            .fill(th.fill)
                            .clip_rounded(RADIUS_S)
                            .label(t("dialogs.invite.linkLabel"))
                            .child(shown.nowrap()),
                    )
                    .child(button),
                th,
            ))
            // `.pair`: two fields side by side.
            .child(
                row()
                    .gap(S4)
                    .child(
                        parts::field(t("dialogs.invite.expiresLabel"), expires, th)
                            .w(0.0)
                            .grow(1.0)
                            .min_w(0.0),
                    )
                    .child(
                        parts::field(t("dialogs.invite.usesLabel"), uses, th)
                            .w(0.0)
                            .grow(1.0)
                            .min_w(0.0),
                    ),
            )
            .children(
                d.error
                    .as_ref()
                    .map(|e| parts::error_text(cut(e, 200), th).key("dlg-invite-error")),
            )
            .children(self.my_invites(d, online))
            .children(list)
    }

    /// The links we made ourselves (`MyInvites.svelte`), each with what
    /// ends it; nothing where there is none.
    fn my_invites(&self, d: &InviteDialog, online: bool) -> Option<El> {
        if d.mine.is_empty() {
            return None;
        }
        let th = &self.th;
        let now = time::now_ms();
        let mut rows = col()
            .key("dlg-my-invites")
            .gap(S2)
            .max_h(240.0)
            .scroll(ScrollSpec::default());
        for (n, i) in d.mine.iter().enumerate() {
            let button = parts::small_btn(
                format!("dlg-my-revoke-{n}"),
                t("dialogs.modInvites.revoke"),
                Kind::Danger,
                th,
            )
            .label(tp(
                "dialogs.invite.revokeOne",
                &[("code", &cut(&i.code, 40))],
            ));
            let (k, code) = (d.server.clone(), i.code.clone());
            rows = rows.child(
                row()
                    .key(format!("dlg-my-invite-{n}"))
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
                                    .truncate(),
                            )
                            .child(parts::hint(
                                format!("{} · {}", invite_uses(i), invite_end(i, now)),
                                th,
                            )),
                    )
                    .child(if online {
                        button.on_press(move |s: &mut Client| s.revoke_invite(&k, &code))
                    } else {
                        button.disabled(true).opacity(0.5).cursor(Cursor::Default)
                    }),
            );
        }
        Some(
            col()
                .gap(S2)
                .child(parts::hint(t("dialogs.invite.yours"), th))
                .child(rows),
        )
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
        let encrypt = (d.kind == ChannelKind::Text)
            .then(|| self.encrypt_choice(&d.server, d.encrypt))
            .flatten();
        // Who is to see it, where there are guests to tell apart. In an
        // encrypted one that is its maker alone.
        let mut list = None;
        let encrypting = d.encrypt && encrypt.is_some();
        let sees = self
            .server(&d.server)
            .filter(|_| !encrypting)
            .and_then(|s| s.state.as_ref())
            .filter(|st| st.server.has("guests"))
            .map(|st| {
                let chosen = d.sees.or(Sees::of(None, st.server.guests, false));
                let select = self.dialog_select(
                    "dlg-create-sees".into(),
                    d.open,
                    [Sees::All, Sees::Members, Sees::Mods]
                        .map(|s| (s.value().to_owned(), s.label()))
                        .to_vec(),
                    chosen.map_or("", Sees::value),
                    &mut list,
                    |c: &mut Client, value: String| {
                        if let Some(Dialog::CreateChannel(d)) = &mut c.dialog {
                            d.sees = [Sees::All, Sees::Members, Sees::Mods]
                                .into_iter()
                                .find(|s| s.value() == value);
                        }
                    },
                    |c: &mut Client, open: Option<String>| {
                        if let Some(Dialog::CreateChannel(d)) = &mut c.dialog {
                            d.open = open.is_some();
                        }
                    },
                );
                parts::field(
                    t("native.guests.sees"),
                    col()
                        .gap(S1)
                        .child(select)
                        .child(parts::hint(t("native.guests.seesLater"), th)),
                    th,
                )
            });
        col()
            .gap(S4)
            .child(self.title(t("dialogs.newChannel.title"), cx))
            // As the web's: the kinds without a label, the name's field
            // without a placeholder, Create faded while it is empty.
            .child(kinds.label(t("dialogs.newChannel.typeLabel")))
            .child(boxed_field(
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
            .children(encrypt)
            .children(sees)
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
            .children(list)
    }

    fn notifications_view(&self, d: &Notify, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let key = d.server.as_str();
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
        // The text channels, then the voice channels that have a chat.
        let channels: Vec<(String, String, bool, Option<String>)> = s
            .state
            .as_ref()
            .map(|st| {
                super::chat_channels(st)
                    .take(200)
                    .map(|c| {
                        (
                            c.id.clone(),
                            cut(&c.name, 48),
                            c.kind == ChannelKind::Voice,
                            s.prefs.get(&c.id).cloned(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let levels = || {
            vec![
                ("all".to_owned(), t("dialogs.notify.all")),
                ("mentions".to_owned(), t("dialogs.notify.mentions")),
                ("none".to_owned(), t("dialogs.notify.none")),
            ]
        };
        let set = |scope: String, key: String| {
            move |s: &mut Client, level: String| {
                s.send(Cmd::Request {
                    server: key.clone(),
                    request: Request::NotifySet {
                        scope: scope.clone(),
                        level: (!level.is_empty()).then(|| level.clone()),
                    },
                });
            }
        };
        let toggle = |c: &mut Client, open: Option<String>| {
            if let Some(Dialog::Notifications(d)) = &mut c.dialog {
                d.open = open;
            }
        };
        let mut list = None;
        let server_select = self.dialog_select(
            "dlg-n-server".into(),
            d.open.as_deref() == Some("dlg-n-server"),
            levels(),
            &server_level,
            &mut list,
            set("server".into(), key.to_owned()),
            toggle,
        );
        let mut rows = col().key("dlg-notify-channels").gap(S4);
        // Rows are told apart by their place: a list may name a channel twice.
        for (i, (id, cname, voice, level)) in channels.into_iter().enumerate() {
            let select_id = format!("dlg-n-{i}");
            let mut options = vec![(String::new(), t("dialogs.notify.sameAsServer"))];
            options.extend(levels());
            let select = self.dialog_select(
                select_id.clone(),
                d.open.as_deref() == Some(select_id.as_str()),
                options,
                level.as_deref().unwrap_or(""),
                &mut list,
                set(id, key.to_owned()),
                toggle,
            );
            let label = if voice {
                tp("dialogs.notify.voiceChannel", &[("name", &cname)])
            } else {
                format!("# {cname}")
            };
            rows = rows.child(parts::field(label, select, th).key(format!("dlg-n-row-{i}")));
        }
        let k = key.to_owned();
        let mut body = col()
            .gap(S4)
            .child(parts::words(tp("dialogs.notify.lead", &[("name", &name)]), th.text_2).wrap())
            .child(parts::field(
                t("dialogs.notify.serverLabel"),
                server_select,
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
        // The dialog scrolls as a whole once it is taller than it may be,
        // as the web's does; its dropdowns stand over it.
        col()
            .gap(S4)
            .shrink()
            .min_h(0.0)
            .child(self.title(t("dialogs.notify.title"), cx))
            .child(
                col()
                    .key("dlg-notify-page")
                    .shrink()
                    .min_h(0.0)
                    .scroll(ScrollSpec::default())
                    .child(body.child(rows)),
            )
            .children(list)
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
        let head = self.title(tp(title, &[("name", &d.name)]), cx);
        let mut body = col().gap(S4).child(parts::words(t(lead), th.text_2).wrap());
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
        let page = body
            .child(boxed_field(
                t("dialogs.moderate.reasonLabel"),
                boxed(
                    &d.reason,
                    "dlg-moderate-reason",
                    "",
                    self.reason_limit(&d.server),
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
                            .on_press_tx(|s: &mut Client, tx| s.moderate_go(tx)),
                    ),
            );
        self.scrolled("dlg-moderate-page", head, page)
    }

    /// How long a reason may be on this server: what it says, or what
    /// servers allowed before they said (`limitOf(info, 'reason')`), and
    /// never past what a field takes at most.
    fn reason_limit(&self, key: &str) -> usize {
        let told = self
            .server(key)
            .and_then(|s| s.state.as_ref())
            .map_or(0, |st| st.server.limits.reason);
        crate::names::limit(told, 200)
    }

    /// Does what the moderation dialog was opened for, with its reason.
    fn moderate_go(&mut self, tx: &mut Tx) {
        let s = self;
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
        // Tabs, as the web's `role="tablist"`, and as the settings' are.
        let mut tabs = parts::seg(th)
            .role("tablist")
            .label(t("dialogs.moderation.title"))
            .focus_group();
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
                parts::seg_option(format!("dlg-tab-{i}"), label, d.tab == tab, th)
                    .role("tab")
                    .focus_selected(d.tab == tab)
                    .on_press(move |s: &mut Client| {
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
                    }),
            );
        }
        // Rows are told apart by their place in the list: what a server
        // lists may name the same thing twice.
        let mut list = col()
            .key("dlg-mod-list")
            .gap(S2)
            .shrink()
            .min_h(0.0)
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
                    let (uses, expiry) = (invite_uses(i), invite_end(i, now));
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
                                .on_press(move |s: &mut Client| s.revoke_invite(&k, &code)),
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
                    guests: state.server.has("guests"),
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
        // The tabs stay and the list scrolls, in a window of any height.
        col()
            .gap(S4)
            .shrink()
            .min_h(0.0)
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
        let k2 = key.clone();
        fn picking(c: &mut Client) -> Option<&mut super::colour::Picker> {
            match &mut c.dialog {
                Some(Dialog::Groups(d)) => d.picking.as_mut(),
                _ => None,
            }
        }
        fn picking_hex(c: &mut Client) -> Option<&mut TextEdit> {
            picking(c).map(|p| &mut p.hex)
        }
        // The colour's picker, under its field, over the dialog; closing
        // it keeps what was chosen.
        let picker = d.picking.as_ref().map(|p| {
            super::colour::picker("dlg-group-colour", p, picking, picking_hex, th).modal(
                true,
                |c: &mut Client| {
                    if let Some(Dialog::Groups(d)) = &mut c.dialog
                        && let Some(p) = d.picking.take()
                    {
                        d.colour = p.colour();
                    }
                },
            )
        });
        let page = col()
            .gap(S4)
            .child(parts::words(t("dialogs.groups.lead"), th.text_2).wrap())
            .child(list)
            // `.copy-row`: the colour, the name and Create, as one form.
            .child(
                row()
                    .center_y()
                    .gap(S2)
                    .child(
                        super::colour::field("dlg-group-colour", &d.colour, th)
                            .named(t("dialogs.groups.colour"))
                            .on_press(|s: &mut Client| {
                                if let Some(Dialog::Groups(d)) = &mut s.dialog {
                                    d.picking = match d.picking.take() {
                                        Some(p) => {
                                            d.colour = p.colour();
                                            None
                                        }
                                        None => Some(super::colour::Picker::new(&d.colour)),
                                    };
                                }
                            }),
                    )
                    .child(
                        row().grow(1.0).min_w(0.0).child(
                            boxed(
                                &d.name,
                                "dlg-group-name",
                                t("dialogs.groups.newPlaceholder"),
                                crate::names::HARD,
                                |s| match &mut s.dialog {
                                    Some(Dialog::Groups(d)) => Some(&mut d.name),
                                    _ => None,
                                },
                                th,
                            )
                            .label(t("dialogs.groups.newLabel")),
                        ),
                    )
                    .child({
                        // Return in the name's field makes the group, as
                        // the web's form does.
                        let go = parts::btn("dlg-group-add", t("common.create"), Kind::Primary, th)
                            .default_button();
                        if trimmed(&d.name).is_empty() || problem.is_some() {
                            go.disabled(true)
                                .opacity(0.5)
                                .hover_fill(th.accent)
                                .cursor(Cursor::Default)
                        } else {
                            go.on_press(move |s: &mut Client| s.group_go())
                        }
                    }),
            )
            .children(problem.map(|p| parts::error_text(p, th).key("dlg-name-error")))
            .children(picker)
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
            );
        self.scrolled(
            "dlg-groups-page",
            self.title(t("dialogs.groups.title"), cx),
            page,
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
        // Whether guests are told apart from members here, and are now.
        let guests = state.server.has("guests");
        let mode = guests && state.server.guests;
        let voice_text = self.server(&key).is_some_and(|s| s.has("voice_text"));
        let mut perms = perms_for((!defaults).then_some(kind), voice_text);
        // Who reads an encrypted channel is decided in it, by its keepers, and
        // not by a list here; files are not taken there, and who calls everybody
        // the server cannot see.
        let encrypted = schatter_proto::is_enc_channel(&d.channel);
        if encrypted {
            perms.retain(|(p, _)| !["view", "attach", "mention_everyone"].contains(p));
        }
        let subject_name = |s: &str| subject_name(state, s);
        // As tall as the panel lets it be (720, or the window), then it
        // scrolls as a whole, as the web's `.panel` does.
        let mut body = col()
            .key("dlg-chan-settings")
            .gap(S4)
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec::default());
        body = body.child(self.title(title, cx));
        if !defaults {
            let (k2, c2) = (key.clone(), d.channel.clone());
            let (k3, c3) = (key.clone(), d.channel.clone());
            body = body
                .child(boxed_field(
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
                .child(boxed_field(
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
                            if problem.is_some() {
                                faded(save, th)
                            } else {
                                save.on_press(|s: &mut Client| s.save_channel())
                            }
                        }),
                );
        }
        if encrypted {
            let (k, c) = (key.clone(), d.channel.clone());
            body = body.child(
                row()
                    .center_y()
                    .gap(S2)
                    .py(S2)
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .child(parts::words(t("encrypted.readers"), th.text))
                            .child(parts::hint(t("encrypted.keeperWhy"), th)),
                    )
                    .child(
                        parts::btn("dlg-chan-readers", t("dialogs.acl.change"), Kind::Plain, th)
                            .on_press_tx(move |s: &mut Client, tx| s.open_readers(&k, &c, tx)),
                    ),
            );
        }
        body = body
            .child(parts::small(t("dialogs.acl.heading"), th.text_3).mt(S2))
            .child(parts::hint(t("dialogs.acl.hint"), th));
        let no_lists = std::collections::BTreeMap::new();
        let lists = d.lists.as_ref().unwrap_or(&no_lists);
        let mut open_list = None;
        for (perm, label) in perms {
            let list = lists.get(perm);
            // The server's own list for all channels, where it has one.
            let fallback = (!defaults)
                .then(|| d.defaults.as_ref().and_then(|m| m.get(perm)))
                .flatten()
                .filter(|l| !l.is_empty());
            let summary = acl_summary(
                list.map(Vec::as_slice),
                fallback.map(Vec::as_slice),
                if mode && MEMBERS_ONLY.contains(&perm) {
                    "dialogs.acl.membersAndUp"
                } else if PERMS
                    .iter()
                    .any(|(p, .., everyone)| *p == perm && *everyone)
                {
                    "dialogs.acl.everyone"
                } else {
                    "dialogs.acl.modsAndUp"
                },
                &subject_name,
            );
            let editing = d
                .editing
                .as_ref()
                .filter(|(p, _)| p == perm)
                .map(|(_, chosen)| chosen);
            // Who sees one channel is one choice, in words, where guests are
            // told apart (the web's `VisibleTo`). What the server has set is
            // known once its lists are here.
            let in_words = perm == "view" && guests && channel.is_some();
            let own = list.is_some_and(|l| !l.is_empty());
            let set = channel.filter(|_| in_words && d.lists.is_some()).map(|c| {
                if !own && fallback.is_some() {
                    SERVER_DEFAULT
                } else {
                    Sees::of(list, mode, c.restricted).map_or("", Sees::value)
                }
            });
            let sees = set.map(|v| editing.map_or(v, |_| Sees::Some.value()));
            // Whom a list of people and groups names is said under it.
            let named = sees.is_none_or(|v| v == Sees::Some.value());
            let mut head = row().center_y().gap(S2).child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .child(parts::words(t(label), th.text).wrap())
                    .children(named.then(|| parts::hint(summary, th))),
            );
            if editing.is_none() && named && (!in_words || sees.is_some()) {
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
            // People and groups are picked as for everything else, below.
            if let Some(now) = sees {
                let mut options: Vec<(String, String)> =
                    [Sees::All, Sees::Members, Sees::Mods, Sees::Some]
                        .map(|s| (s.value().to_owned(), s.label()))
                        .to_vec();
                // The server's own list is a choice only where it has one.
                if let Some(l) = fallback {
                    let names: Vec<String> = l.iter().map(|s| subject_name(s)).collect();
                    let words = tp("dialogs.acl.serverDefault", &[("names", &names.join(", "))]);
                    options.insert(0, (SERVER_DEFAULT.to_owned(), words));
                }
                let (k, c) = (key.clone(), d.channel.clone());
                // Everyone is no one to pick: beside them, whoever is picked
                // would be named for nothing.
                let mut current = list.cloned().unwrap_or_default();
                current.retain(|s| s != Sees::All.value());
                entry = entry.child(self.dialog_select(
                    "dlg-sees".into(),
                    d.open,
                    options,
                    now,
                    &mut open_list,
                    move |s: &mut Client, value: String| {
                        let Some(Dialog::ChannelSettings(d)) = &mut s.dialog else {
                            return;
                        };
                        if value == Sees::Some.value() {
                            if !d.editing.as_ref().is_some_and(|(p, _)| p == "view") {
                                d.editing = Some(("view".into(), current.clone()));
                            }
                            return;
                        }
                        d.editing = None;
                        // What it is already is not asked for again.
                        if set != Some(value.as_str()) {
                            let subjects = (value != SERVER_DEFAULT).then(|| vec![value]);
                            s.act(
                                &k,
                                Action::AclSet {
                                    channel: c.clone(),
                                    perm: "view".into(),
                                    subjects,
                                },
                                Acting::Other,
                            );
                        }
                    },
                    |c: &mut Client, open: Option<String>| {
                        if let Some(Dialog::ChannelSettings(d)) = &mut c.dialog {
                            d.open = open.is_some();
                        }
                    },
                ));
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
                // "Only these" with nobody chosen would shut everyone out:
                // it waits for someone, as the web client's button does.
                let nobody = d.editing.as_ref().is_none_or(|(_, c)| c.is_empty());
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
                            {
                                let only = parts::small_btn(
                                    "dlg-acl-only",
                                    t("dialogs.acl.onlyThese"),
                                    Kind::Primary,
                                    th,
                                );
                                if nobody {
                                    only.disabled(true).opacity(0.5).cursor(Cursor::Default)
                                } else {
                                    only
                                }
                            }
                            .on_press(move |s: &mut Client| {
                                let chosen = match &s.dialog {
                                    Some(Dialog::ChannelSettings(d)) => d
                                        .editing
                                        .as_ref()
                                        .map(|(_, c)| c.clone())
                                        .unwrap_or_default(),
                                    _ => return,
                                };
                                if chosen.is_empty() {
                                    return;
                                }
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
        // The dropdown stands over the page that scrolls, not inside it.
        col().shrink().min_h(0.0).child(body).children(open_list)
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
        // One action, as the web client sends it: one audit entry.
        if let Some(position) = moved_position(&same, channel, by) {
            self.trace(|| format!("channel {channel} moved to {position}"));
            self.act(
                key,
                Action::ChannelUpdate {
                    id: channel.to_owned(),
                    name: None,
                    topic: None,
                    position: Some(position),
                },
                Acting::Other,
            );
        }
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
        let (k1, k2) = (key.clone(), key.clone());
        let mut body = col().gap(S4);
        if has_avatar {
            body = body.child(parts::field(
                t("dialogs.serverSettings.picture"),
                row()
                    .gap(S2)
                    .center_y()
                    // The picture as it is, as on the web.
                    .children(self.server_icon_preview(&key))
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
            if let Some(why) = &d.icon_error {
                body = body.child(
                    parts::error_text(why.clone(), th)
                        .key("dlg-icon-error")
                        .role("alert"),
                );
            }
        }
        // As the web's form: the name's field, and Save under it on the right.
        let problem = name_problem(&d.name, self.name_limit(&key, NameOf::Server));
        body = body
            .child(boxed_field(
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
                    .default_button();
                // An empty name has nothing to save either (the web's
                // `disabled={!name.trim()}`), nor the name it has.
                let same = self
                    .server(&key)
                    .and_then(|s| s.state.as_ref())
                    .is_some_and(|st| st.server.name == crate::names::clean(&d.name.text));
                if problem.is_some() || d.name.text.trim().is_empty() || same {
                    faded(save, th)
                } else {
                    save.on_press_tx(|s: &mut Client, tx| s.rename_server_go(tx))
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
        // Guest mode is the owner's. Both ways are asked about: on, it
        // takes things away from guests; off, it shows them everything.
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
                                    let confirm = Confirm {
                                        title: t("dialogs.guests.offTitle"),
                                        body: t("dialogs.guests.offBody"),
                                        action: t("dialogs.guests.offAction"),
                                        danger: true,
                                        then: Then::GuestsOff(k.clone()),
                                    };
                                    s.open_over(Dialog::Confirm(confirm), tx);
                                } else {
                                    let d = GuestMode::new(s, k.clone());
                                    s.open(Dialog::GuestMode(d), tx);
                                }
                            }),
                    )
                    .child(parts::hint(t("native.guests.modeNote"), th)),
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
                const PICKS: [Pick; 3] = [
                    |c| slot_text(c, 0),
                    |c| slot_text(c, 1),
                    |c| slot_text(c, 2),
                ];
                let Some(text) = d.slot_text.get(i) else {
                    continue;
                };
                slots = slots.child(parts::field(
                    label.clone(),
                    number_box(text, &format!("dlg-slot-{i}"), label, 2, PICKS[i], th)
                        .on_submit(move |s: &mut Client, tx| s.slot(i, tx))
                        .on_focus_change(move |s: &mut Client, focused, tx| {
                            if !focused {
                                s.slot(i, tx);
                            }
                        }),
                    th,
                ));
            }
            body = body
                .child(parts::field(t("dialogs.sound.lead"), slots, th))
                .child(parts::hint(t("dialogs.sound.note"), th));
        }
        self.scrolled(
            "dlg-server-settings-page",
            self.title(t("dialogs.serverSettings.title"), cx),
            body,
        )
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
        // As for a channel made by hand: what the server would refuse in
        // its name is said here.
        let limit = self.name_limit(&d.server, NameOf::Channel);
        let problem = name_problem(&d.name, limit).filter(|_| d.lobby);
        let ready = !d.lobby || (problem.is_none() && !trimmed(&d.name).is_empty());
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
                boxed_field(
                    t("native.guests.lobbyName"),
                    boxed(
                        &d.name,
                        "dlg-guests-name",
                        String::new(),
                        crate::names::HARD,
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
            .children(problem.map(|p| parts::error_text(p, th).key("dlg-name-error")))
            .child(
                row()
                    .justify_end()
                    .gap(S2)
                    .child(
                        parts::btn("dlg-guests-cancel", t("common.cancel"), Kind::Quiet, th)
                            .on_press_tx(|s: &mut Client, tx| s.close(tx)),
                    )
                    .child({
                        let go = parts::btn(
                            "dlg-guests-go",
                            t("native.guests.turnOn"),
                            Kind::Primary,
                            th,
                        );
                        if ready {
                            go.on_press_tx(|s: &mut Client, tx| s.guest_mode_go(tx))
                        } else {
                            faded(go, th)
                        }
                    }),
            )
    }

    /// Takes the number typed in a slot's field (`setSoundSlots`): held to
    /// 0 to 64, put in the field as it is kept, and asked of the server
    /// only where it is not what was kept.
    fn slot(&mut self, i: usize, _tx: &mut Tx) {
        let Some(Dialog::ServerSettings(d)) = &mut self.dialog else {
            return;
        };
        let (Some(slot), Some(text)) = (d.slots.get_mut(i), d.slot_text.get_mut(i)) else {
            return;
        };
        let typed = typed_slots(&text.text);
        if text.text != typed.to_string() {
            text.replace_text(typed.to_string());
            text.set_caret(text.text.len());
        }
        if *slot == typed {
            return;
        }
        *slot = typed;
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
        // In the server's order, as the web lists them (`managedChannels`).
        let channels: Vec<(String, String, ChannelKind, bool)> = state
            .channels
            .iter()
            .filter(|c| super::has_chat(state, c) && c.can("manage_messages"))
            .filter(|c| !schatter_proto::is_enc_channel(&c.id))
            .take(200)
            .map(|c| (c.id.clone(), cut(&c.name, 48), c.kind, c.restricted))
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
        // As in chat: no uploads where the server takes none, or where one
        // may not attach.
        let can_upload = s.has("files")
            && state.server.limits.upload > 0
            && d.channel
                .as_deref()
                .is_some_and(|c| state.channel(c).is_some_and(|c| c.can("attach")));
        // `.tree`: the channels, and under the one open its folders.
        // Rows are told apart by their place: what a server lists may name
        // the same thing twice.
        let node = |key: String, on: bool| {
            row()
                .key(key)
                .reachable()
                .center_y()
                .gap(S2)
                .min_h(H_ICON)
                .px(S2)
                .radius(RADIUS_S)
                .cursor(Cursor::Pointer)
                .hover_fill(th.fill)
                .hover_group()
                .fill(if on { th.fill } else { transparent() })
        };
        let mut tree = col()
            .key("dlg-file-tree")
            .w(200.0)
            .min_h(0.0)
            .gap(2.0)
            .scroll(ScrollSpec::default());
        // Before the channels, the files of all of them, for admins.
        if s.all_files() {
            let colour = if all { th.text } else { th.text_2 };
            tree = tree.child(
                node("dlg-ft-all".into(), all)
                    .child(super::icons::icon_hover("file", 16.0, colour, th.text))
                    .child(
                        text(t("files.allChannels"))
                            .font(TEXT_M)
                            .color(colour)
                            .group_color(th.text)
                            .truncate()
                            .min_w(0.0),
                    )
                    .on_press(|s: &mut Client| s.files_turn("")),
            );
        }
        for (i, (id, name, kind, restricted)) in channels.into_iter().enumerate() {
            let active = d.channel.as_deref() == Some(id.as_str());
            let on = active && d.folder == "/";
            let sign = if kind == ChannelKind::Voice {
                "speaker"
            } else if restricted {
                "eye-off"
            } else {
                "hash"
            };
            let colour = if on { th.text } else { th.text_2 };
            tree = tree.child(
                node(format!("dlg-ft-{i}"), on)
                    .child(super::icons::icon_hover(sign, 16.0, colour, th.text))
                    .child(
                        text(name)
                            .font(TEXT_M)
                            .color(colour)
                            .group_color(th.text)
                            .truncate()
                            .min_w(0.0),
                    )
                    .on_press(move |s: &mut Client| s.files_turn(&id)),
            );
            if active && !all {
                for (n, f) in folders.iter().enumerate() {
                    let depth = if f == "/" { 0 } else { f.matches('/').count() };
                    let f2 = f.clone();
                    let on = d.folder == *f;
                    let colour = if on { th.text } else { th.text_2 };
                    let label = if f == "/" {
                        "/".to_owned()
                    } else {
                        cut(f.rsplit('/').next().unwrap_or(""), 64)
                    };
                    tree = tree.child(
                        node(format!("dlg-ff-{n}"), on)
                            .pl((depth as f32 + 2.0) * 12.0)
                            .child(
                                text(label)
                                    .font(TEXT_M)
                                    .color(colour)
                                    .group_color(th.text)
                                    .truncate()
                                    .min_w(0.0),
                            )
                            .on_press(move |s: &mut Client| {
                                if let Some(Dialog::Files(d)) = &mut s.dialog {
                                    d.menu = None;
                                    d.go(f2.clone());
                                }
                            }),
                    );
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
            1 => entries.sort_by_key(|e| e.size),
            2 => entries.sort_by_key(|e| e.ts),
            3 => entries.sort_by_cached_key(|e| state.name_of(&e.uploader).to_lowercase()),
            4 => entries.sort_by_cached_key(|e| channel_name(e).to_lowercase()),
            _ => entries.sort_by_cached_key(|e| e.name.to_lowercase()),
        }
        if !d.sort_up {
            entries.reverse();
        }
        // `.row`: a grid of a name, 72, 104, at most 96 and 36 pixels; of
        // all channels, with the channel (at most 120) after the name.
        let cells = |name: El, place: Option<El>, size: El, date: El, from: El, act: El| {
            row()
                .center_y()
                .min_h(H_ROW)
                .radius(RADIUS_S)
                .child(row().grow(1.0).w(0.0).min_w(0.0).px(S2).child(name))
                .children(place.map(|c| row().w(120.0).min_w(0.0).px(S2).child(c)))
                .child(row().w(72.0).px(S2).child(size))
                .child(row().w(104.0).px(S2).child(date))
                .child(row().w(96.0).min_w(0.0).px(S2).child(from))
                .child(row().w(36.0).center().child(act))
        };
        let cell = |words: String| small(words, th.text_2).truncate().min_w(0.0);
        // Each head in the same small, faint words; the column the list
        // is sorted by has a small chevron, up or down (native: the web's
        // name head is as large as the names, its mark an arrow of text).
        let head = |i: u8, label: String| {
            let mark = (d.sort == i).then(|| {
                let chevron = super::icons::icon("chevron", 12.0, th.text_3);
                if d.sort_up {
                    chevron.rotate(std::f32::consts::PI)
                } else {
                    chevron
                }
            });
            row()
                .center_y()
                .gap(2.0)
                .child(small(label, th.text_3).nowrap())
                .children(mark)
                .key(format!("dlg-sort-{i}"))
                .reachable()
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut Client| {
                    if let Some(Dialog::Files(d)) = &mut s.dialog {
                        if d.sort == i {
                            d.sort_up = !d.sort_up;
                        } else {
                            d.sort = i;
                            d.sort_up = true;
                        }
                    }
                })
        };
        let heads = cells(
            head(0, t("common.name")),
            all.then(|| head(4, t("files.channel"))),
            head(1, t("files.size")),
            head(2, t("files.date")),
            head(3, t("files.from")),
            el(),
        );
        let mut table = col()
            .key("dlg-file-list")
            .grow(1.0)
            .min_h(0.0)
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
            table = table.child(
                cells(
                    named_row(
                        "folder",
                        parts::words(cut(f.rsplit('/').next().unwrap_or(""), 64), th.text)
                            .truncate()
                            .min_w(0.0),
                        th,
                    ),
                    None,
                    el(),
                    el(),
                    el(),
                    el(),
                )
                .key(format!("dlg-fsub-{i}"))
                .reachable()
                .label(cut(f.rsplit('/').next().unwrap_or(""), 64))
                .cursor(Cursor::Pointer)
                .hover_fill(th.fill)
                .on_press(move |s: &mut Client| {
                    if let Some(Dialog::Files(d)) = &mut s.dialog {
                        d.menu = None;
                        d.go(f2.clone());
                    }
                }),
            );
        }
        for (i, (name, progress)) in uploads.iter().enumerate() {
            let done = match progress {
                Progress::Sending { sent, total } if *total > 0 => {
                    format!("{}%", sent.saturating_mul(100) / total)
                }
                _ => "…".into(),
            };
            table = table.child(
                cells(
                    named_row(
                        "upload",
                        parts::words(cut(name, 120), th.text).truncate().min_w(0.0),
                        th,
                    ),
                    None,
                    cell(done),
                    el(),
                    el(),
                    el(),
                )
                .key(format!("dlg-fup-{i}")),
            );
        }
        let none = entries.is_empty() && subfolders.is_empty() && uploads.is_empty();
        // The heads only over rows to head.
        if !none {
            table = table.child(heads);
        }
        let mut menu = None;
        for (i, e) in entries.into_iter().take(2000).enumerate() {
            let may = may_act_on_file(
                me.role,
                e.uploader == me.id,
                state.members.get(&e.uploader).map(|m| m.role),
            );
            let id = e.id.clone();
            let open = d.menu.as_deref() == Some(e.id.as_str());
            let opener = format!("dlg-fmenu-{i}");
            if open {
                menu = Some(self.file_menu(&key, d, e, may, &opener));
            }
            // In the list of all channels, which one it is in: pressed, it
            // opens that channel's files.
            let place = all.then(|| {
                let Some(c) = e.channel.clone().filter(|c| state.channel(c).is_some()) else {
                    return el();
                };
                cell(format!("#{}", channel_name(e)))
                    .key(format!("dlg-fchan-{i}"))
                    .reachable()
                    .cursor(Cursor::Pointer)
                    .radius(RADIUS_S)
                    .hover_fill(th.fill_hover)
                    .on_press(move |s: &mut Client| s.files_turn(&c))
            });
            table = table.child(
                cells(
                    named_row(
                        "file",
                        parts::words(cut(&crate::fetch::safe_name(&e.name), 120), th.text)
                            .truncate()
                            .min_w(0.0)
                            // Of all channels, with the folder it is in.
                            .help(cut(&if all { place_of(e) } else { e.name.clone() }, 255)),
                        th,
                    ),
                    place,
                    cell(super::chat::size(e.size.max(0) as u64)),
                    cell(time::day_short(e.ts)).help(time::full(e.ts)),
                    cell(cut(&state.name_of(&e.uploader), 32)),
                    el().key(opener.clone())
                        .reachable()
                        .has_popup(rune::HasPopup::Menu)
                        .expanded(open)
                        .center()
                        .size(H_ICON, H_ICON)
                        .radius(RADIUS_S)
                        .hover_fill(th.fill_hover)
                        .cursor(Cursor::Pointer)
                        .named(tp("files.actionsFor", &[("name", &cut(&e.name, 64))]))
                        .child(small("⋯", th.text_2))
                        .press_on_down()
                        .on_press(move |s: &mut Client| {
                            if let Some(Dialog::Files(d)) = &mut s.dialog {
                                d.menu = (!open).then(|| id.clone());
                            }
                        }),
                )
                .key(format!("dlg-file-{i}"))
                .hover_fill(th.fill),
            );
        }
        // Said once: a folder made here and still empty says what becomes
        // of it, anywhere else that nothing is here.
        let placeholder = d.folder != "/" && none;
        if none && !placeholder {
            table = table.child(parts::hint(t("files.noneHere"), th));
        }
        // Where one is, "#general › maps › old", each step back pressable
        // (native: the web's line is "#general /maps/old", words only).
        let mut path = row()
            .key("dlg-files-path")
            .center_y()
            .gap(S1)
            .grow(1.0)
            .min_w(0.0);
        if let Some(c) = d.channel.as_deref().and_then(|c| state.channel(c)) {
            let steps = crumbs(&d.folder);
            let step = |key: String, words: String, to: Option<String>| {
                let last = to.is_none();
                let el = parts::words(words, if last { th.text } else { th.text_2 })
                    .nowrap()
                    .key(key);
                match to {
                    None => el.truncate().min_w(0.0),
                    Some(to) => el
                        .reachable()
                        .cursor(Cursor::Pointer)
                        .px(2.0)
                        .radius(RADIUS_S)
                        .hover_fill(th.fill)
                        .on_press(move |s: &mut Client| {
                            if let Some(Dialog::Files(d)) = &mut s.dialog {
                                d.menu = None;
                                d.go(to.clone());
                            }
                        }),
                }
            };
            path = path.child(step(
                "dlg-files-crumb-root".into(),
                format!("#{}", cut(&c.name, 48)),
                (!steps.is_empty()).then(|| "/".to_owned()),
            ));
            let n = steps.len();
            for (i, (name, to)) in steps.into_iter().enumerate() {
                path = path.child(small("›", th.text_3)).child(step(
                    format!("dlg-files-crumb-{i}"),
                    cut(&name, 48),
                    (i + 1 < n).then_some(to),
                ));
            }
        }
        // `.bar`: where one is, Upload with its icon, New folder.
        // Of all channels, the names looked for instead.
        let mut bar = row().center_y().gap(S2).child(if all {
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
            .label(t("files.filter"))
            .grow(1.0)
            .min_w(0.0)
        } else {
            path
        });
        if can_upload {
            bar = bar.child(
                parts::btn_icon(
                    "dlg-files-upload",
                    "upload",
                    t("files.upload"),
                    Kind::Plain,
                    th,
                )
                .on_press_tx(|s: &mut Client, tx| s.files_upload_pick(tx)),
            );
        }
        if d.channel.is_some() && !all {
            bar = bar.child(
                parts::btn(
                    "dlg-files-new-folder",
                    t("files.newFolder"),
                    Kind::Plain,
                    th,
                )
                .on_press_tx(|s: &mut Client, tx| s.files_ask(FileAsk::Folder(None), tx)),
            );
        }
        let ask = d
            .ask
            .as_ref()
            .map(|a| self.files_ask_view(&a.0, &a.1, &folders, d, cx));
        let mut pane = col()
            .key("dlg-files-pane")
            .grow(1.0)
            .min_w(0.0)
            .min_h(0.0)
            .gap(S2)
            .child(bar)
            .children(ask);
        // A notice is said in the dialog, which covers the chat where it
        // is said otherwise.
        if let Some(notice) = self.notice() {
            pane = pane.child(if notice.error {
                parts::status_text("dlg-files-notice", notice.text.clone(), th)
            } else {
                parts::info_text("dlg-files-notice", notice.text.clone(), th)
            });
        }
        if placeholder {
            pane = pane.child(parts::hint(t("files.emptyFolder"), th));
        }
        if all && d.more {
            let count = listed.len().to_string();
            pane = pane.child(parts::hint(
                tp("files.onlyNewest", &[("count", &count)]),
                th,
            ));
        }
        pane = pane.child(table);
        // Files dropped on the list go into the folder open, where one may
        // upload.
        if can_upload {
            pane = pane.on_drop_files(|s: &mut Client, paths: &[std::path::PathBuf], tx| {
                s.files_dropped(paths.to_vec(), tx);
            });
        }
        col()
            .gap(S4)
            .child(self.title(title, cx))
            .child(row().h(520.0).gap(S4).child(tree).child(pane))
            .children(menu)
    }

    /// The menu of one file, under the button that opened it.
    fn file_menu(&self, key: &str, d: &FileBrowser, e: &FileEntry, may: bool, opener: &str) -> El {
        let th = &self.th;
        let close = |s: &mut Client| {
            if let Some(Dialog::Files(d)) = &mut s.dialog {
                d.menu = None;
            }
        };
        let (k, hash, name, size) = (
            key.to_owned(),
            e.hash.clone(),
            e.name.clone(),
            e.size.max(0) as u64,
        );
        let mut items = vec![
            parts::menu_item("dlg-fdl", None, t("files.download"), false, th).on_press_tx(
                move |s: &mut Client, tx| {
                    close(s);
                    s.save_file(k.clone(), hash.clone(), name.clone(), size, tx);
                },
            ),
        ];
        if may {
            let (r, m) = (e.clone(), e.clone());
            items.push(
                parts::menu_item("dlg-fren", None, t("common.rename"), false, th).on_press_tx(
                    move |s: &mut Client, tx| {
                        close(s);
                        s.files_ask(FileAsk::Rename(r.clone()), tx);
                    },
                ),
            );
            items.push(
                parts::menu_item("dlg-fmove", None, t("files.moveTo"), false, th).on_press_tx(
                    move |s: &mut Client, tx| {
                        close(s);
                        s.files_ask(FileAsk::Move(m.clone()), tx);
                    },
                ),
            );
        }
        // In the list of all channels, a file says which one it is in.
        let channel = e.channel.clone().or_else(|| d.channel.clone());
        let (k, channel, msg) = (key.to_owned(), channel.unwrap_or_default(), e.msg.clone());
        items.push(
            parts::menu_item("dlg-fshow", None, t("files.showInChat"), false, th).on_press_tx(
                move |s: &mut Client, tx| {
                    s.dialog = None;
                    s.go_to(k.clone(), tx);
                    s.jump(&k, &channel, &msg, tx);
                },
            ),
        );
        if may {
            let (k, file, name, from) = (key.to_owned(), e.id.clone(), e.name.clone(), place_of(e));
            items.push(
                parts::menu_item("dlg-fdel", None, t("common.delete"), true, th).on_press_tx(
                    move |s: &mut Client, tx| {
                        let confirm = Confirm {
                            title: tp("files.deleteTitle", &[("name", &cut(&name, 64))]),
                            body: t("files.deleteHint"),
                            action: t("common.delete"),
                            danger: true,
                            then: Then::DeleteFile {
                                server: k.clone(),
                                file: file.clone(),
                                name: from.clone(),
                            },
                        };
                        // Over the browser, which comes back after it.
                        s.open_over(Dialog::Confirm(confirm), tx);
                    },
                ),
            );
        }
        parts::popover(th)
            .key("dlg-file-menu")
            .children(items)
            .anchored(opener.to_owned(), Side::Bottom, Align::End, S1)
            .modal(true, close)
    }

    /// Files dropped on the file browser: into the folder open.
    fn files_dropped(&mut self, paths: Vec<std::path::PathBuf>, tx: &mut Tx) {
        let Some(Dialog::Files(d)) = &self.dialog else {
            return;
        };
        let Some(channel) = d.channel.clone() else {
            return;
        };
        let (server, folder) = (d.server.clone(), d.folder.clone());
        // A few at a time, as the picker hands them.
        let paths: Vec<_> = paths.into_iter().take(64).collect();
        if !paths.is_empty() {
            self.upload_into(server, channel, folder, paths, tx);
        }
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
                            let who = s.self_in_view().id.clone();
                            s.open(Dialog::AddServer(AddServer::new(&who)), tx);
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
            ConnStatus::Online if s.is_guest() => center.child(
                parts::words(t("native.guests.waiting"), th.text_2)
                    .wrap()
                    .max_w(480.0),
            ),
            ConnStatus::Online => {
                center.child(parts::words(t("sidebar.conn.noChannels"), th.text_2))
            }
            ConnStatus::Connecting | ConnStatus::Reconnecting => center
                .child(parts::breath(self.system_calm.get(), th))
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
        None => ("dialogs.audit.unsigned", true),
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

/// What nobody but members and up may while guest mode is on and nothing
/// is set (`summary` on the web).
const MEMBERS_ONLY: [&str; 3] = ["view", "attach", "share"];

/// The choice of who sees a channel that leaves it to the server's own
/// list for all channels.
const SERVER_DEFAULT: &str = "default";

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

/// What a permission's summary says, as the web client's does: the names of
/// the list the channel has, else those of the server's defaults ("Server
/// default: …"), else who may where nothing says otherwise (`otherwise`,
/// the key of the words for them).
fn acl_summary(
    list: Option<&[String]>,
    defaults: Option<&[String]>,
    otherwise: &str,
    name: &dyn Fn(&str) -> String,
) -> String {
    let names = |l: &[String]| l.iter().map(|s| name(s)).collect::<Vec<_>>().join(", ");
    if let Some(l) = list.filter(|l| !l.is_empty()) {
        return names(l);
    }
    if let Some(l) = defaults.filter(|l| !l.is_empty()) {
        return tp("dialogs.acl.serverDefault", &[("names", &names(l))]);
    }
    t(otherwise)
}

/// The position that moves a channel by one among those of its kind (`same`,
/// in order, with their positions): the neighbour's own going up, one past it
/// going down, as the web client's `moveChannel` computes it. `None` at an end
/// or for a channel that is not there.
fn moved_position(same: &[(String, i64)], channel: &str, by: i64) -> Option<i64> {
    let at = same.iter().position(|(id, _)| id == channel)?;
    let other = same.get(usize::try_from(at as i64 + by).ok()?)?;
    Some(if by < 0 {
        other.1
    } else {
        other.1.saturating_add(1)
    })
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
        // Where guests are told apart, everyone means them too.
        "r:member" if state.server.has("guests") => t("core.acl.guestsUp"),
        "r:member" => t("core.acl.everyone"),
        "r:regular" => t("core.acl.membersUp"),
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
    /// Whether the server tells guests apart, whom "everyone" means too.
    guests: bool,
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
            Some("member") if self.guests => t("core.acl.guestsUp"),
            Some("member") => t("core.acl.everyone"),
            Some("regular") => t("core.acl.membersUp"),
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
        "bot" if yes("on") => tp("dialogs.audit.botOn", &[("name", &user())]),
        "bot" => tp("dialogs.audit.botOff", &[("name", &user())]),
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
        "guests" if yes("on") && yes("promote") => t("dialogs.audit.guestsOnPromote"),
        "guests" if yes("on") => t("dialogs.audit.guestsOn"),
        "guests" => t("dialogs.audit.guestsOff"),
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

/// The steps of a folder's path, each with the folder it goes to:
/// "/maps/old" is `maps` (to "/maps") and `old` (to "/maps/old"); "/" has
/// none.
fn crumbs(folder: &str) -> Vec<(String, String)> {
    let mut to = String::new();
    folder
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|name| {
            to.push('/');
            to.push_str(name);
            (name.to_owned(), to.clone())
        })
        .collect()
}

/// A name in the file browser's list after its icon of 16 pixels: a
/// folder's, a file's, or an upload's (native: the web's list has none).
fn named_row(icon_name: &str, name: El, th: &Theme) -> El {
    row()
        .center_y()
        .gap(S2)
        // No wider than its column: a long name is cut, not let out.
        .shrink()
        .min_w(0.0)
        .child(super::icons::icon(icon_name, 16.0, th.text_3))
        .child(name)
}

/// The line over the share menu: what is shown (`what`, said already),
/// whether the pointer is in the picture and whether the sound goes with
/// it.
fn share_summary_words(what: &str, pointer: bool, sound: bool) -> String {
    tp(
        "native.share.summary",
        &[
            ("what", what),
            (
                "pointer",
                &t(if pointer {
                    "native.share.summaryPointer"
                } else {
                    "native.share.summaryNoPointer"
                }),
            ),
            (
                "sound",
                &t(if sound {
                    "native.share.summarySound"
                } else {
                    "native.share.summaryNoSound"
                }),
            ),
        ],
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn of_the_invites_a_server_lists_ones_own_open_ones_are_shown() {
        let invite = |code: &str, by: &str, max: Option<u32>, uses: u32, end: Option<i64>| {
            schatter_core::wire::InviteInfo {
                code: code.into(),
                created_by: by.into(),
                created_at: 0,
                max_uses: max,
                uses,
                expires_at: end,
            }
        };
        let all = [
            invite("good", "me", None, 9, None),
            invite("once", "me", Some(1), 0, Some(200)),
            invite("used", "me", Some(1), 1, None),
            invite("over", "me", None, 0, Some(100)),
            invite("theirs", "mo", None, 0, None),
        ];
        let codes = |me: Option<&str>| -> Vec<String> {
            super::open_invites(&all, me, 100)
                .into_iter()
                .map(|i| i.code)
                .collect()
        };
        assert_eq!(codes(Some("me")), ["good", "once"]);
        assert!(codes(None).is_empty());
        // However many a server lists, there is an end.
        let many = vec![all[0].clone(); 5000];
        assert_eq!(super::open_invites(&many, Some("me"), 0).len(), 1000);
    }

    #[test]
    fn a_folder_path_is_cut_into_steps() {
        assert!(crumbs("/").is_empty());
        assert_eq!(crumbs("/maps"), vec![("maps".into(), "/maps".into())]);
        assert_eq!(
            crumbs("/maps/old"),
            vec![
                ("maps".to_owned(), "/maps".to_owned()),
                ("old".to_owned(), "/maps/old".to_owned())
            ]
        );
    }

    use super::*;

    #[test]
    fn the_share_menu_says_what_a_share_would_carry() {
        let said = share_summary_words(&t("native.share.summaryScreen"), true, false);
        assert_eq!(
            said,
            tp(
                "native.share.summary",
                &[
                    ("what", &t("native.share.summaryScreen")),
                    ("pointer", &t("native.share.summaryPointer")),
                    ("sound", &t("native.share.summaryNoSound")),
                ]
            )
        );
        assert!(!said.contains('{'), "{said}");
        let other = share_summary_words("x", false, true);
        assert!(
            other.contains(&t("native.share.summaryNoPointer")),
            "{other}"
        );
        assert!(other.contains(&t("native.share.summarySound")), "{other}");
    }

    #[test]
    fn a_summary_falls_back_on_the_servers_defaults() {
        let name = |s: &str| s.to_uppercase();
        let own = ["g:a".to_owned()];
        let default = ["r:mod".to_owned(), "g:b".to_owned()];
        let all = "dialogs.acl.everyone";
        let said =
            |l: Option<&[String]>, d: Option<&[String]>, e: &str| acl_summary(l, d, e, &name);
        assert_eq!(said(Some(&own), Some(&default), all), "G:A");
        assert_eq!(
            said(None, Some(&default), all),
            tp("dialogs.acl.serverDefault", &[("names", "R:MOD, G:B")])
        );
        // An empty list says nothing, as on the web.
        assert_eq!(
            said(Some(&[]), Some(&default), all),
            said(None, Some(&default), all)
        );
        assert_eq!(said(None, Some(&[]), all), t("dialogs.acl.everyone"));
        assert_eq!(
            said(None, None, "dialogs.acl.modsAndUp"),
            t("dialogs.acl.modsAndUp")
        );
    }

    #[test]
    fn a_channel_moves_by_one_position_in_one_action() {
        let same: Vec<(String, i64)> = [("a", 0), ("b", 1), ("c", 5)]
            .iter()
            .map(|(i, p)| ((*i).to_owned(), *p))
            .collect();
        // Up: the neighbour's own place; down: one past it.
        assert_eq!(moved_position(&same, "b", -1), Some(0));
        assert_eq!(moved_position(&same, "a", 1), Some(2));
        assert_eq!(moved_position(&same, "b", 1), Some(6));
        // No neighbour, or no such channel.
        assert_eq!(moved_position(&same, "a", -1), None);
        assert_eq!(moved_position(&same, "c", 1), None);
        assert_eq!(moved_position(&same, "x", 1), None);
        let edge = [("a".to_owned(), i64::MAX)];
        assert_eq!(moved_position(&edge, "a", 1), None);
    }

    #[test]
    fn files_are_acted_on_by_the_rule_for_deleting_messages() {
        use Role::*;
        // One's own, always.
        assert!(may_act_on_file(Member, true, Some(Owner)));
        // Those of anyone below, and of someone who left.
        assert!(may_act_on_file(Mod, false, Some(Regular)));
        assert!(may_act_on_file(Regular, false, None));
        assert!(!may_act_on_file(Mod, false, Some(Mod)));
        assert!(!may_act_on_file(Regular, false, Some(Regular)));
        // Guests among each other, as on the web.
        assert!(may_act_on_file(Member, false, Some(Member)));
        assert!(!may_act_on_file(Member, false, Some(Regular)));
    }

    // fix-06: an audit entry nobody signed is not shown like a signed one
    #[test]
    fn an_entry_nobody_signed_is_shown_as_the_servers_word() {
        assert_eq!(audit_mark(Some(true)), ("dialogs.audit.signed", false));
        let (unsigned, warn) = audit_mark(None);
        assert!(warn, "shown like a signed entry");
        assert_eq!(unsigned, "dialogs.audit.unsigned", "the web client's words");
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
        guests: false,
    };

    fn said(act: serde_json::Value) -> String {
        describe(&act.to_string(), &NAMES)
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
            (
                json!({"k": "guests", "on": true, "promote": false, "lobby": "Lobby"}),
                "switched guest mode on",
            ),
            (
                json!({"k": "guests", "on": true, "promote": true}),
                "switched guest mode on and made every guest there was a member",
            ),
            (
                json!({"k": "guests", "on": false}),
                "switched guest mode off",
            ),
            (
                json!({"k": "acl_set", "channel": "c1", "perm": "view", "subjects": ["r:regular"]}),
                "changed access to the channel general — See the channel: Members and up",
            ),
            (
                json!({"k": "bot", "user": "u", "on": true}),
                "marked <u> as a bot",
            ),
            (
                json!({"k": "bot", "user": "u", "on": false}),
                "said <u> is not a bot",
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
            guests: false,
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
            j(serde_json::json!({"k": "bot", "user": ida, "on": true})),
            j(serde_json::json!({"k": "bot", "user": ida, "on": false})),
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
        assert_eq!(subject_name(&state, "r:regular"), t("core.acl.membersUp"));
        assert_eq!(
            subject_name(&state, &format!("u:{}", "b".repeat(64))),
            "Ida"
        );
        assert!(subject_name(&state, &"x".repeat(900)).chars().count() < 40);
    }

    #[test]
    fn a_number_of_sounds_is_typed_within_its_bounds_whatever_is_typed() {
        // As the web's field: nothing is none, too many are the most.
        assert_eq!(typed_slots("3"), 3);
        assert_eq!(typed_slots("0"), 0);
        assert_eq!(typed_slots(""), 0);
        assert_eq!(typed_slots(" 12 "), 12);
        assert_eq!(typed_slots("064"), 64);
        assert_eq!(typed_slots("65"), 64);
        assert_eq!(typed_slots("99999999999999999999"), 64);
        assert_eq!(typed_slots("-3"), 0);
        assert_eq!(typed_slots("1.5"), 0);
        assert_eq!(typed_slots("abc"), 0);
        // What is typed is held to digits, as many as a number of sounds has.
        let mut field = TextEdit::new("1a-2.3");
        assert!(parts::digits(&mut field, 2));
        assert_eq!(field.text, "12");
        let mut field = TextEdit::new("é٣9");
        assert!(parts::digits(&mut field, 2));
        assert_eq!(field.text, "9");
        let mut field = TextEdit::new("64");
        assert!(!parts::digits(&mut field, 2));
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
        // A code is percent-decoded as the web client decodes it; a broken
        // escape is left as written.
        assert_eq!(
            parse_address("chat.example.org#invite=a%2Fb%20c&claim=100%"),
            Some((
                "https://chat.example.org".into(),
                Some("a/b c".into()),
                Some("100%".into())
            ))
        );
        assert_eq!(percent_decoded("%zz%4"), "%zz%4");
        assert_eq!(percent_decoded("%C3%A9"), "é");
        assert_eq!(percent_decoded("%FF"), "%FF");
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
        // The newest first.
        assert!(d.all() && d.sort == 2 && !d.sort_up);
        let now = Instant::now();
        // The answer to opening it is still out: noted, not asked.
        assert!(!d.ask_all_again(now));
        assert!(d.again);
        // Never answered: not waited for without end.
        assert!(d.ask_all_again(now + Duration::from_secs(6)));
        assert!(!d.again);
        d.turn_to("c".into());
        assert!(!d.all() && d.sort == 0 && d.sort_up && d.asked.is_none());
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
