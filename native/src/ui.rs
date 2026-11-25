//! The window, laid out as the web client is: the rail of servers, the
//! channels of the server looked at, its messages with a line to write
//! in, and who is there; the screens being watched over the messages;
//! dialogs over everything.
//!
//! It keeps a [`State`] per server, built from what the network thread
//! passes on, and draws from those. What a server sends is shown, never
//! obeyed, and cut to lengths a window can show.

pub mod chat;
pub mod dialogs;
pub mod emoji;
pub mod game;
pub mod i18n;
pub mod icons;
pub mod markup;
pub mod members;
pub mod parts;
pub mod rail;
pub mod rich;
pub mod screens;
pub mod settings;
pub mod sidebar;
pub mod soundboard;
pub mod theme;
pub mod time;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    App, Context, Entity, FocusHandle, Focusable, ImageSource, ListAlignment, ListState,
    RenderImage, SharedString, Subscription, Window, actions, div, prelude::*, px,
};
use schatter_core::State;
use schatter_core::wire::{
    ChannelKind, Frame, Message, Presence, Request, Role, Soundboard, Storage,
};
use schatter_input::{InputEvent, TextInput};
use tokio::sync::mpsc;

use crate::fetch::{self, Progress, Wanted};
use crate::net::{Cmd, ConnStatus, Key, Update, VoiceStatus};
use crate::stage::Stage;
use crate::store::{Prefs, Store};
use i18n::{t, tp};
use theme::{Look, Theme, theme};

actions!(
    schatter,
    [
        ToggleVoice,
        ToggleMute,
        ToggleDeafen,
        ToggleGate,
        ToggleEphemeral,
        ToggleShare,
        ToggleWatch,
        NextChannel,
        NextVoice,
        NextServer,
        NextField,
        Cancel,
        EditLast,
        OpenSettings,
        TogglePool,
        InvitePool,
        JoinGame,
        ToggleGameSound,
        Quit
    ]
);

/// What the window starts with.
#[derive(Debug, Clone, Default)]
pub struct Start {
    pub name: String,
    /// A server to go to now, with an invite or a claim.
    pub address: String,
    pub invite: String,
    /// The voice gate as it was left.
    pub gate: schatter_gate::Settings,
}

/// A message written here that the server has not confirmed yet.
#[derive(Debug, Clone)]
pub struct Pending {
    pub id: String,
    pub channel: String,
    pub text: String,
    pub meta: Option<String>,
    pub at: Instant,
    pub failed: Option<String>,
}

/// How long the server has to confirm a message before it is shown as not
/// sent.
const SEND_WITHIN: Duration = Duration::from_secs(15);

/// An ephemeral message: held in memory only, and gone at the time its
/// author chose, when dismissed, or when the program ends. Nothing of it is
/// written anywhere unless a file of it is saved by hand.
pub struct EphItem {
    pub id: String,
    pub channel: String,
    pub author: String,
    pub content: String,
    /// When the server passed it on, for its place among messages (ours:
    /// when we sent it, by this clock).
    pub at: i64,
    pub until: Instant,
    pub files: Vec<EphFile>,
    /// This program sent it.
    pub mine: bool,
    /// Ours: how many other people the server handed it to.
    pub to: Option<u64>,
    /// Ours: its files are still going out.
    pub sending: bool,
    /// Ours: why it was not (wholly) sent.
    pub failed: Option<String>,
}

pub struct EphFile {
    pub name: String,
    pub size: u64,
    pub spoiler: bool,
    /// Bytes that arrived (ours: went out).
    pub got: u64,
    /// The file, whole and as signed. Ours are not kept: they are on disk.
    pub data: Option<Arc<Vec<u8>>>,
    pub error: Option<String>,
}

/// Ephemeral messages one server's are held to, and bytes of their files
/// the window holds over all servers.
const EPH_ITEMS: usize = 200;
const EPH_BYTES: usize = 128 * 1024 * 1024;

/// What an ephemeral transfer ended with, in words.
fn eph_reason(reason: &str, mine: bool) -> String {
    t(match reason {
        "gone" if mine => "chat.eph.stopped",
        "gone" => "chat.eph.senderGone",
        "behind" => "chat.eph.behind",
        "access" if mine => "chat.eph.nobody",
        "access" => "chat.eph.access",
        "damaged" => "chat.eph.damaged",
        "nobody" => "chat.eph.nobody",
        _ => "chat.eph.stalled",
    })
}

/// What is known of one server.
pub struct Server {
    pub key: Key,
    /// The name it had when it was last reached.
    pub saved_name: String,
    pub status: ConnStatus,
    pub state: Option<State>,
    pub prefs: std::collections::BTreeMap<String, String>,
    pub blocked: Vec<String>,
    pub dm_open: bool,
    pub soundboard: Soundboard,
    pub storage: Option<Storage>,
    /// The channel looked at.
    pub selected: Option<String>,
    pub drafts: HashMap<String, String>,
    pub pending: Vec<Pending>,
    /// Messages replied to that are not in a log, by id: `None` while
    /// asked for, `Some(None)` when gone.
    pub previews: HashMap<String, Option<Message>>,
    pub asked_previews: HashSet<String>,
    /// The page of history asked for and not yet come, and since when: it
    /// is not asked for again meanwhile.
    pub paging: Option<(String, Instant)>,
    pub presence: HashMap<String, Presence>,
    /// Authors whose names were asked for.
    pub asked_names: HashSet<String>,
    /// Actions sent and not yet answered, by id: what they were.
    pub acting: HashMap<String, Acting>,
    /// A message to mark when it comes into view, and until when.
    pub marked: Option<(String, Instant)>,
    /// Ephemeral messages, in the order they came.
    pub ephemeral: Vec<EphItem>,
    /// Ephemeral messages that came while another channel was looked at.
    pub eph_unseen: HashMap<String, u32>,
}

/// What an action was for, to know what to do with its answer.
#[derive(Debug, Clone, PartialEq)]
pub enum Acting {
    Leave,
    Invite,
    Other,
}

impl Server {
    /// Whether the log of `channel` stops short of the newest messages:
    /// after a jump, or after scrolling far back (the core's log says).
    pub fn newer_missing(&self, channel: &str) -> bool {
        self.state
            .as_ref()
            .and_then(|s| s.log(channel))
            .is_some_and(|l| l.more_after)
    }

    fn new(key: Key, saved_name: String) -> Self {
        Self {
            key,
            saved_name,
            status: ConnStatus::Connecting,
            state: None,
            prefs: Default::default(),
            blocked: Vec::new(),
            dm_open: true,
            soundboard: Soundboard::default(),
            storage: None,
            selected: None,
            drafts: HashMap::new(),
            pending: Vec::new(),
            previews: HashMap::new(),
            asked_previews: HashSet::new(),
            paging: None,
            presence: HashMap::new(),
            asked_names: HashSet::new(),
            acting: HashMap::new(),
            marked: None,
            ephemeral: Vec::new(),
            eph_unseen: HashMap::new(),
        }
    }

    pub fn name(&self) -> String {
        match &self.state {
            Some(state) => cut(&state.server.name, 64),
            None if !self.saved_name.is_empty() => cut(&self.saved_name, 64),
            None => self.key.clone(),
        }
    }

    pub fn has(&self, feature: &str) -> bool {
        self.state.as_ref().is_some_and(|s| s.server.has(feature))
    }

    pub fn role(&self) -> Role {
        self.state.as_ref().map_or(Role::Member, |s| s.me.role)
    }

    /// Admins and the owner manage channels and groups.
    pub fn can_manage(&self) -> bool {
        self.role() >= Role::Admin
    }

    pub fn can_moderate(&self) -> bool {
        self.role() >= Role::Mod && self.has("mod")
    }

    pub fn timed_out(&self) -> bool {
        self.state
            .as_ref()
            .and_then(|s| s.me.muted_until)
            .is_some_and(|until| until > time::now_ms())
    }

    pub fn can_invite(&self) -> bool {
        let Some(state) = &self.state else {
            return false;
        };
        state.me.role >= Role::Mod || (state.server.member_invites && !self.timed_out())
    }

    /// How a channel notifies: `all`, `mentions` or `none`.
    pub fn level(&self, channel: &str) -> String {
        let dm = self
            .state
            .as_ref()
            .is_some_and(|s| s.dms.iter().any(|d| d.channel == channel));
        if let Some(level) = self.prefs.get(channel) {
            return level.clone();
        }
        if dm {
            return "all".into();
        }
        self.prefs
            .get("server")
            .cloned()
            .unwrap_or_else(|| "mentions".into())
    }

    /// Mentions waiting, over every channel and conversation.
    pub fn mentions(&self) -> u32 {
        let Some(state) = &self.state else { return 0 };
        let channels: u32 = state.channels.iter().map(|c| c.mentions).sum();
        let dms: u32 = state
            .dms
            .iter()
            .filter(|d| d.read_seq.is_none_or(|r| r < d.last_seq))
            .count() as u32;
        channels.saturating_add(dms)
    }

    pub fn unread(&self) -> bool {
        let Some(state) = &self.state else {
            return false;
        };
        !self.eph_unseen.is_empty()
            || state.channels.iter().any(|c| {
                c.kind == ChannelKind::Text
                    && c.read_seq.is_none_or(|r| r < c.last_seq)
                    && c.last_seq > 0
            })
    }

    pub fn eph_mut(&mut self, id: &str) -> Option<&mut EphItem> {
        self.ephemeral.iter_mut().find(|e| e.id == id)
    }

    /// The file `file` of the message `id` by `author`: its bytes are only
    /// ever its author's, whoever reuses the id later.
    pub fn eph_file(&mut self, id: &str, author: &str, file: usize) -> Option<&mut EphFile> {
        self.ephemeral
            .iter_mut()
            .find(|e| e.id == id && e.author == author)?
            .files
            .get_mut(file)
    }

    /// The peer of a conversation between two, if `channel` is one.
    pub fn dm_peer(&self, channel: &str) -> Option<String> {
        self.state
            .as_ref()?
            .dms
            .iter()
            .find(|d| d.channel == channel)
            .map(|d| d.peer.clone())
    }
}

/// A picture that was asked for.
enum Pic {
    Loading,
    Ready(fetch::Picture),
    Missing,
}

/// Screens watched at once: as many as there are decoders.
pub const MAX_WATCHED: usize = 4;

/// Pictures kept at once. Beyond that the one not drawn longest goes.
const MAX_PICTURES: usize = 400;

/// What is open over the window.
pub enum Dialog {
    AddServer(dialogs::AddServer),
    Confirm(dialogs::Confirm),
    Invite(dialogs::InviteDialog),
    CreateChannel(dialogs::CreateChannel),
    Notifications(Key),
    Moderate(dialogs::Moderate),
    Moderation(dialogs::Moderation),
    Groups(dialogs::Groups),
    ChannelSettings(dialogs::ChannelSettings),
    ServerSettings(dialogs::ServerSettings),
    Files(dialogs::FileBrowser),
    Picture(Wanted),
    Settings(settings::SettingsDialog),
    Emoji(emoji::Picker),
}

impl Dialog {
    /// What it is, for the trace.
    fn name(&self) -> &'static str {
        match self {
            Dialog::AddServer(_) => "add-server",
            Dialog::Confirm(_) => "confirm",
            Dialog::Invite(_) => "invite",
            Dialog::CreateChannel(_) => "create-channel",
            Dialog::Notifications(_) => "notifications",
            Dialog::Moderate(_) => "moderate",
            Dialog::Moderation(_) => "moderation",
            Dialog::Groups(_) => "groups",
            Dialog::ChannelSettings(_) => "channel-settings",
            Dialog::ServerSettings(_) => "server-settings",
            Dialog::Files(_) => "files",
            Dialog::Picture(_) => "picture",
            Dialog::Settings(_) => "settings",
            Dialog::Emoji(_) => "emoji",
        }
    }
}

/// A small menu at a place.
pub struct Menu {
    /// Where it opens; `None` for one drawn in place, under what opened it,
    /// as the web client's are (the server's menu under its name, a
    /// member's card under their row).
    pub at: Option<gpui::Point<gpui::Pixels>>,
    pub kind: MenuKind,
}

#[derive(Clone)]
pub enum MenuKind {
    Server(Key),
    /// The games, under the button in the channel's header.
    Games(Key),
    Member {
        server: Key,
        user: String,
    },
    Volume(String),
}

/// A file chosen to go with the next message.
pub struct Attachment {
    pub local: u64,
    pub server: Key,
    pub channel: String,
    pub name: String,
    pub progress: Progress,
    pub spoiler: bool,
    /// Put into this folder from the file browser, with a message of its
    /// own, rather than waiting in the composer.
    pub dir: Option<String>,
}

pub struct Client {
    net: mpsc::UnboundedSender<Cmd>,
    stage: Stage,
    store: Arc<Store>,
    trace: bool,
    focus: FocusHandle,
    prefs: Prefs,
    look: Look,
    me: String,
    my_name: String,

    servers: Vec<Server>,
    active: Option<Key>,

    rows: std::rc::Rc<Vec<chat::Row>>,
    rows_for: Option<(Key, String)>,
    list: ListState,
    composer: Entity<TextInput>,
    replying: Option<(String, bool)>,
    editing: Option<String>,
    attachments: Vec<Attachment>,
    next_local: u64,
    /// Writing an ephemeral message; how long it is to be shown; and the
    /// files picked for it (with their sizes), read only when it is sent.
    eph: bool,
    eph_ttl: u32,
    eph_picks: Vec<(crate::net::EphPick, u64)>,
    mention: Option<chat::Mention>,
    revealed: HashSet<String>,
    expanded: HashSet<String>,

    pictures: HashMap<Wanted, Pic>,
    picture_use: VecDeque<Wanted>,

    voice: VoiceStatus,
    muted: bool,
    deafened: bool,
    gate: schatter_gate::Settings,
    talk_held: bool,
    want_share: bool,
    levels: HashMap<String, f32>,
    /// Who is in the voice channel this client is in, and whose screen is
    /// shared there, as last seen: to play a tone for what changes.
    heard: HashSet<String>,
    /// The screens being watched, at most [`MAX_WATCHED`], and the picture
    /// of each that is drawn.
    watching: Vec<String>,
    shown: HashMap<String, (Arc<RenderImage>, u32, u32)>,
    /// One screen large, the others left out of the stage.
    stage_focus: Option<String>,
    /// Pictures that were replaced, with how many frames ago and when.
    retired: VecDeque<(Arc<RenderImage>, u8, Instant)>,

    dialog: Option<Dialog>,
    menu: Option<Menu>,
    /// A member's card shows the details of their connection.
    card_details: bool,
    /// The term whose explanation is open (`rich::term`).
    term_hover: Option<rich::TermHover>,
    notice: Option<(SharedString, Instant)>,
    /// The tray and the keys that work in other programs.
    desk: crate::desktop::Desk,
    /// Whether closing the window keeps the program in the tray.
    keep_in_tray: Arc<std::sync::atomic::AtomicBool>,
    /// The mentions the window's title counts.
    title_count: u32,
    /// Whether the soundboard is open, and in edit mode.
    board_open: bool,
    board_edit: bool,
    /// The sound being changed in the soundboard, and the field for its name.
    board_pad: Option<(soundboard::Pad, Entity<TextInput>)>,
    /// Whether the window is in front: only then is what it shows read.
    window_active: bool,
    /// Whether the line to write in was given the focus since a channel
    /// came into view.
    focused: bool,
    welcome: Entity<TextInput>,
    _subscriptions: Vec<Subscription>,
    /// The microphone's level and whether the gate lets it through, while a
    /// call or a test takes it; whether a test runs; whether it is heard.
    mic: Option<(f32, bool)>,
    mic_testing: bool,
    monitoring: bool,
    /// Notifications shown, by the number they were given, for when one
    /// is clicked: the newest few.
    notes: std::collections::VecDeque<(u32, Key, String)>,
    next_note: u32,
    /// The watched screens that come with sound, and those muted here (for
    /// now, as on the web: the volume is what is kept).
    screen_sound: std::collections::BTreeSet<String>,
    screen_muted: std::collections::BTreeSet<String>,
    /// The offer last traced, so that it is traced once.
    offer_traced: Option<String>,
    /// A game, and which one it is (a new game ends the look at the one
    /// before); whether one that came from the network wants the focus.
    play: Option<crate::play::Play>,
    focus_game: bool,
    play_focus: FocusHandle,
    play_count: u64,
    /// Whose turn the window last said it was, for `--trace`.
    play_turn: Option<(Option<u32>, bool)>,
    /// Whether each server had tables when the window last looked.
    tables: HashMap<Key, bool>,
    /// Whether games are heard (for this run of the program).
    game_sound: bool,
}

impl Client {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        net: mpsc::UnboundedSender<Cmd>,
        mut updates: mpsc::Receiver<Update>,
        stage: Stage,
        store: Arc<Store>,
        me: String,
        start: Start,
        trace: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let prefs = store.prefs();
        i18n::use_language(&prefs.language);
        let look = Look {
            theme: prefs.theme.clone(),
            accent: prefs.accent.map(|a| (a.hue, a.chroma)),
        };
        let fonts = theme::system_fonts(cx);
        cx.set_global(Theme::new(&look, window.appearance(), &fonts));
        // The system's light or dark is followed while the program runs.
        let follow = cx.observe_window_appearance(window, |this: &mut Self, window, cx| {
            this.restyle(window, cx);
        });

        let composer = cx.new(|cx| {
            TextInput::new(
                cx,
                tp("chat.composer.placeholder", &[("label", "")])
                    .trim()
                    .to_owned(),
            )
            .with_max_len(4000)
            .multiline(8)
        });
        let welcome = cx.new(|cx| TextInput::new(cx, t("sidebar.welcome.name")).with_max_len(32));
        welcome.update(cx, |input, cx| input.set_text(&start.name, cx));

        let mut subscriptions = vec![
            follow,
            cx.subscribe_in(
                &composer,
                window,
                |this, input, event: &InputEvent, window, cx| match event {
                    InputEvent::Submit(text) => {
                        if this.mention_pick(cx) {
                            return;
                        }
                        if this.submit(text, cx) {
                            input.update(cx, |input, cx| input.clear(cx));
                        }
                    }
                    InputEvent::Changed => this.composer_changed(window, cx),
                    InputEvent::Up => this.edit_last(window, cx),
                    InputEvent::Down => this.mention_down(cx),
                },
            ),
            cx.subscribe_in(
                &welcome,
                window,
                |this, input, event: &InputEvent, _w, cx| {
                    if let InputEvent::Submit(text) = event {
                        let name = text.trim().to_owned();
                        if !name.is_empty() {
                            this.my_name = name.clone();
                            this.send(Cmd::SetName(name));
                            input.update(cx, |input, cx| input.clear(cx));
                            cx.notify();
                        }
                    }
                },
            ),
        ];
        subscriptions.push(
            cx.observe_window_activation(window, |this: &mut Self, window, _| {
                this.window_active = window.is_window_active();
                if this.window_active {
                    this.mark_read();
                }
            }),
        );

        // What the network thread says, taken in on this one.
        cx.spawn(async move |this, cx| {
            while let Some(update) = updates.recv().await {
                if this.update(cx, |this, cx| this.took(update, cx)).is_err() {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.notice = Some((
                    "The program's connection ended unexpectedly. Start it again.".into(),
                    Instant::now(),
                ));
                cx.notify();
            });
        })
        .detach();
        // A clock for what times out: messages not confirmed, notices.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update(cx, |this, cx| this.second(cx)).is_err() {
                    return;
                }
            }
        })
        .detach();

        // The tray, and what it and keys outside the window ask for.
        let (desk, mut asks) = crate::desktop::Desk::start(tray_words());
        cx.spawn_in(window, async move |this, cx| {
            while let Some(ask) = asks.recv().await {
                let done = this.update_in(cx, |this, window, cx| this.asked(ask, window, cx));
                if done.is_err() {
                    return;
                }
            }
        })
        .detach();
        let keep_in_tray = Arc::new(std::sync::atomic::AtomicBool::new(
            prefs.tray && desk.has_tray(),
        ));
        {
            let keep = keep_in_tray.clone();
            window.on_window_should_close(cx, move |window, _| {
                if keep.load(std::sync::atomic::Ordering::Relaxed) {
                    window.minimize_window();
                    false
                } else {
                    true
                }
            });
        }

        let servers: Vec<Server> = store
            .list()
            .into_iter()
            .map(|(key, name)| Server::new(key, name))
            .collect();
        let active = store
            .active()
            .filter(|a| servers.iter().any(|s| s.key == *a))
            .or_else(|| servers.first().map(|s| s.key.clone()));

        let mut this = Self {
            net,
            stage,
            store,
            trace,
            focus: cx.focus_handle(),
            my_name: start.name.clone(),
            prefs,
            look,
            me,
            servers,
            active,
            rows: std::rc::Rc::new(Vec::new()),
            rows_for: None,
            list: ListState::new(0, ListAlignment::Bottom, px(800.)),
            composer,
            replying: None,
            editing: None,
            attachments: Vec::new(),
            next_local: 1,
            eph: false,
            eph_ttl: 600,
            eph_picks: Vec::new(),
            mention: None,
            revealed: HashSet::new(),
            expanded: HashSet::new(),
            pictures: HashMap::new(),
            picture_use: VecDeque::new(),
            voice: VoiceStatus::default(),
            muted: false,
            deafened: false,
            gate: start.gate,
            talk_held: false,
            want_share: false,
            levels: HashMap::new(),
            heard: HashSet::new(),
            watching: Vec::new(),
            shown: HashMap::new(),
            stage_focus: None,
            retired: VecDeque::new(),
            dialog: None,
            menu: None,
            card_details: false,
            term_hover: None,
            notice: None,
            focused: false,
            window_active: true,
            board_open: false,
            title_count: 0,
            screen_sound: Default::default(),
            offer_traced: None,
            play: None,
            focus_game: false,
            play_focus: cx.focus_handle(),
            play_count: 0,
            play_turn: None,
            tables: HashMap::new(),
            game_sound: true,
            screen_muted: Default::default(),
            notes: std::collections::VecDeque::new(),
            next_note: 0,
            mic: None,
            mic_testing: false,
            monitoring: false,
            desk,
            keep_in_tray: keep_in_tray.clone(),
            board_edit: false,
            board_pad: None,
            welcome,
            _subscriptions: subscriptions,
        };
        if this.prefs.push_to_talk {
            this.send(Cmd::PushToTalk {
                on: true,
                held: false,
            });
        }
        if !start.address.is_empty() {
            let (invite, claim) = split_code(&start.invite);
            this.send(Cmd::Connect {
                address: start.address.clone(),
                invite,
                claim,
            });
            if let Ok(key) = crate::store::canonical(&start.address) {
                this.add_server(key.clone(), String::new());
                this.go_to(key, cx);
            }
        }
        if this.my_name.trim().is_empty() {
            let field = this.welcome.read(cx).focus_handle(cx);
            window.focus(&field);
        }
        this.restyle(window, cx);
        this.take_keys();
        this
    }

    /// What the tray or a key outside the window asked for.
    fn asked(&mut self, ask: crate::desktop::Ask, window: &mut Window, cx: &mut Context<Self>) {
        use crate::desktop::Ask;
        match ask {
            Ask::Show => window.activate_window(),
            Ask::Open(tag) => {
                window.activate_window();
                if let Some((_, server, channel)) =
                    self.notes.iter().find(|(t, ..)| *t == tag).cloned()
                    && self.server(&server).is_some()
                {
                    self.close(cx);
                    self.go_to(server, cx);
                    self.open_channel(channel, window, cx);
                }
            }
            Ask::Mute => self.toggle_mute(),
            Ask::Deafen => self.toggle_deafen(),
            Ask::Leave => self.send(Cmd::LeaveVoice),
            Ask::Quit => cx.quit(),
        }
        cx.notify();
    }

    /// Takes the keys of the settings; says which the desktop refused.
    fn take_keys(&mut self) {
        let refused = self.desk.keys(
            self.prefs.global_mute.as_deref(),
            self.prefs.global_deafen.as_deref(),
        );
        if let Some(Dialog::Settings(d)) = &mut self.dialog {
            d.refused = refused;
        }
        self.keep_in_tray.store(
            self.prefs.tray && self.desk.has_tray(),
            std::sync::atomic::Ordering::Relaxed,
        );
    }

    fn send(&self, cmd: Cmd) {
        let _ = self.net.send(cmd);
    }

    fn trace(&self, line: impl FnOnce() -> String) {
        if self.trace {
            println!("TRACE {}", line());
        }
    }

    pub fn server(&self, key: &str) -> Option<&Server> {
        self.servers.iter().find(|s| s.key == key)
    }

    fn server_mut(&mut self, key: &str) -> Option<&mut Server> {
        self.servers.iter_mut().find(|s| s.key == key)
    }

    pub fn active_server(&self) -> Option<&Server> {
        self.server(self.active.as_deref()?)
    }

    fn add_server(&mut self, key: Key, name: String) {
        if self.server(&key).is_none() {
            self.servers.push(Server::new(key, name));
        }
    }

    /// Looks at another server.
    pub fn go_to(&mut self, key: Key, cx: &mut Context<Self>) {
        if self.active.as_ref() == Some(&key) {
            return;
        }
        self.stash_draft(cx);
        let _ = self.store.set_active(&key);
        self.active = Some(key);
        self.menu = None;
        self.focused = false;
        self.after_ready(cx);
        self.load_draft(cx);
        cx.notify();
    }

    fn save_prefs(&mut self) {
        self.prefs = self.prefs.clone().sane();
        if let Err(e) = self.store.save_prefs(&self.prefs) {
            self.notice = Some((cut(&e, 300).into(), Instant::now()));
        }
    }

    /// Takes the look from the settings.
    fn apply_look(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.look = Look {
            theme: self.prefs.theme.clone(),
            accent: self.prefs.accent.map(|a| (a.hue, a.chroma)),
        };
        i18n::use_language(&self.prefs.language);
        self.restyle(window, cx);
    }

    /// The theme as it now is, everywhere: also in the text fields, which
    /// draw their own colours.
    fn restyle(&mut self, window: &Window, cx: &mut Context<Self>) {
        let fonts = {
            let th = theme(cx);
            (th.font.clone(), th.mono.clone())
        };
        let mut th = Theme::new(&self.look, window.appearance(), &fonts);
        th.faces = self.prefs.faces;
        cx.set_global(th.clone());
        let style = schatter_input::InputStyle {
            text: th.text,
            placeholder: th.text_3,
            cursor: th.accent,
            selection: th.accent_soft,
        };
        let mut fields = vec![self.composer.clone(), self.welcome.clone()];
        fields.extend(self.board_pad.iter().map(|(_, f)| f.clone()));
        fields.extend(self.dialog_fields());
        for field in fields {
            field.update(cx, |f, cx| f.set_style(style.clone(), cx));
        }
        self.rebuild();
        cx.notify();
    }

    /// The text fields of the dialog that is open.
    fn dialog_fields(&self) -> Vec<Entity<TextInput>> {
        match &self.dialog {
            Some(Dialog::AddServer(d)) => vec![d.address.clone(), d.invite.clone()],
            Some(Dialog::CreateChannel(d)) => vec![d.name.clone()],
            Some(Dialog::Moderate(d)) => vec![d.reason.clone()],
            Some(Dialog::Groups(d)) => vec![d.name.clone()],
            Some(Dialog::ChannelSettings(d)) => vec![d.name.clone(), d.topic.clone()],
            Some(Dialog::ServerSettings(d)) => vec![d.name.clone()],
            Some(Dialog::Settings(d)) => vec![d.name.clone()],
            Some(Dialog::Emoji(p)) => vec![p.search.clone()],
            Some(Dialog::Files(d)) => d.ask.iter().map(|a| a.1.clone()).collect(),
            _ => Vec::new(),
        }
    }

    fn say_notice(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.trace(|| format!("notice {text}"));
        self.notice = Some((cut(&text, 300).into(), Instant::now()));
    }

    // ----------------------------------------------------- from the net

    fn took(&mut self, update: Update, cx: &mut Context<Self>) {
        match update {
            Update::Status { server, status } => {
                self.add_server(server.clone(), String::new());
                if let ConnStatus::Failed { why, .. } = &status {
                    self.trace(|| format!("failed {why}"));
                }
                if let Some(s) = self.server_mut(&server) {
                    s.status = status;
                }
            }
            Update::Online { server, ready } => {
                self.add_server(server.clone(), ready.server.name.clone());
                if self.active.is_none() {
                    self.active = Some(server.clone());
                }
                let me = ready.me.id.clone();
                if let Some(s) = self.server_mut(&server) {
                    s.prefs = ready.prefs.clone();
                    s.blocked = ready.blocked.clone();
                    s.dm_open = ready.dm_open;
                    s.soundboard = ready.soundboard.clone();
                    s.storage = ready.storage;
                    s.saved_name = ready.server.name.clone();
                    // The same server again after a lost connection: what
                    // was read stays. Another one: from nothing.
                    match &mut s.state {
                        Some(state) if state.server.id == ready.server.id => {
                            state.apply(&Frame::Ready(ready));
                        }
                        _ => s.state = Some(State::new(*ready)),
                    }
                    // Messages that were waiting for the connection.
                    for p in &mut s.pending {
                        if p.failed.is_none() {
                            p.failed = Some(t("core.conn.lostMessage"));
                        }
                    }
                }
                self.me = me;
                if let Some(s) = self.server(&server)
                    && let Some(state) = &s.state
                {
                    self.trace(|| {
                        format!(
                            "ready members={} channels={}",
                            state.members.len(),
                            state.channels.len()
                        )
                    });
                }
                if self.active.as_deref() == Some(server.as_str()) {
                    self.after_ready(cx);
                }
                self.tables_now(&server);
            }
            Update::Frame { server, frame } => {
                // Whether the server has tables shows in these.
                let tables = matches!(*frame, Frame::Server { .. } | Frame::Ready(_));
                self.frame(server.clone(), *frame, cx);
                if tables {
                    self.tables_now(&server);
                }
            }
            Update::Game(started) => self.game_started(*started, cx),
            Update::GameOver { server, table, why } => self.game_over(&server, &table, &why),
            Update::Voice(voice) => {
                if !voice.connected {
                    self.levels.clear();
                }
                if voice.channel.is_none() {
                    self.want_share = false;
                    self.screen_sound.clear();
                    self.screen_muted.clear();
                    self.unwatch();
                }
                // A call that was made again knows nothing of what was
                // watched on the one before: ask again.
                if voice.connected && !self.voice.connected {
                    for user in self.watching.clone() {
                        self.send(Cmd::Watch { user, on: true });
                    }
                }
                if voice.connected && !self.voice.connected {
                    self.cue(Cue::Join);
                    // Who is there already comes without a tone.
                    if let (Some(server), Some(channel)) = (&voice.server, &voice.channel)
                        && let Some(state) = self.server(server).and_then(|s| s.state.as_ref())
                    {
                        self.heard = state
                            .voices_in(channel)
                            .flat_map(|v| {
                                let screen = v.screen.then(|| format!("screen:{}", v.user));
                                std::iter::once(v.user.clone()).chain(screen)
                            })
                            .collect();
                    }
                }
                if voice.channel.is_none() {
                    self.heard.clear();
                }
                if !voice.connected && self.voice.connected && voice.channel.is_none() {
                    self.cue(Cue::Leave);
                }
                self.voice = voice;
            }
            Update::Levels(levels) => self.levels = levels.into_iter().collect(),
            Update::ScreenSound { user, on } => {
                self.trace(|| format!("screen-sound {} {on}", &user[..user.len().min(8)]));
                if !on {
                    self.screen_sound.remove(&user);
                    self.screen_muted.remove(&user);
                } else if self.screen_sound.len() < 64 {
                    self.screen_sound.insert(user);
                }
            }
            Update::Mic(mic) => {
                // Only the settings show it: nothing else is drawn again.
                let shown = matches!(self.dialog, Some(Dialog::Settings(_)));
                if mic.is_none() {
                    self.mic_testing = false;
                }
                self.mic = mic;
                if !shown {
                    return;
                }
            }
            Update::Notice(text) => self.say_notice(text),
            Update::NotSent { server, id, why } => {
                if let Some(s) = self.server_mut(&server)
                    && let Some(p) = s.pending.iter_mut().find(|p| p.id == id)
                {
                    p.failed = Some(cut(&why, 200));
                }
                self.rebuild();
            }
            Update::Picture { wanted, picture } => {
                let pic = match picture {
                    Some(p) => Pic::Ready(p),
                    None => Pic::Missing,
                };
                if let Some(Pic::Ready(old)) = self.pictures.insert(wanted, pic) {
                    self.retired.push_back((old.image, 0, Instant::now()));
                }
            }
            Update::Upload { local, progress } => {
                if let Some(a) = self.attachments.iter_mut().find(|a| a.local == local) {
                    a.progress = progress;
                }
                self.folder_uploads_done();
            }
            Update::EphFile {
                server,
                id,
                author,
                file,
                data,
            } => {
                let held: usize = self
                    .servers
                    .iter()
                    .flat_map(|s| &s.ephemeral)
                    .flat_map(|e| &e.files)
                    .filter_map(|f| f.data.as_ref().map(|d| d.len()))
                    .sum();
                let trace = self.trace;
                if let Some(f) = self
                    .server_mut(&server)
                    .and_then(|s| s.eph_file(&id, &author, file))
                    // Once whole it stays what it was.
                    && f.data.is_none()
                {
                    f.got = f.size;
                    if held.saturating_add(data.len()) > EPH_BYTES {
                        f.error = Some(t("chat.eph.tooMuch"));
                    } else {
                        if trace {
                            println!("TRACE eph-file {} {}", f.name, data.len());
                        }
                        f.data = Some(data);
                    }
                }
                self.rebuild();
            }
            Update::EphGot {
                server,
                id,
                author,
                file,
                got,
            } => {
                if let Some(f) = self
                    .server_mut(&server)
                    .and_then(|s| s.eph_file(&id, &author, file))
                {
                    f.got = got.min(f.size);
                }
                self.rebuild();
            }
            Update::EphBroken {
                server,
                id,
                author,
                file,
                why,
            } => {
                if let Some(f) = self
                    .server_mut(&server)
                    .and_then(|s| s.eph_file(&id, &author, file))
                    && f.data.is_none()
                {
                    f.error = Some(t(match why {
                        crate::net::EphWhy::Damaged => "chat.eph.damaged",
                        crate::net::EphWhy::NotSigned => "core.file.notSigned",
                        crate::net::EphWhy::TooMuch => "chat.eph.tooMuch",
                    }));
                }
                self.rebuild();
            }
            Update::EphFailed { server, id, why } => {
                if let Some(e) = self.server_mut(&server).and_then(|s| s.eph_mut(&id)) {
                    e.sending = false;
                    e.failed = Some(cut(&why, 200));
                }
                self.rebuild();
            }
            Update::EphLost { server } => {
                if let Some(s) = self.server_mut(&server) {
                    for e in &mut s.ephemeral {
                        if e.mine && (e.sending || e.to.is_none()) && e.failed.is_none() {
                            e.sending = false;
                            e.failed = Some(t("core.conn.brokeOff"));
                        }
                        if !e.mine {
                            for f in e.files.iter_mut().filter(|f| f.data.is_none()) {
                                f.error.get_or_insert_with(|| t("core.conn.brokeOff"));
                            }
                        }
                    }
                }
                self.rebuild();
            }
            Update::Saved { name, error } => match error {
                None => self.say_notice(tp("native.saved", &[("name", &cut(&name, 100))])),
                Some(e) => self.say_notice(format!("{}: {e}", cut(&name, 100))),
            },
        }
        cx.notify();
    }

    /// What is on screen after a server said what is there.
    fn after_ready(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.active.clone() else {
            return;
        };
        let Some(s) = self.server_mut(&key) else {
            return;
        };
        let Some(state) = &s.state else {
            self.rows = std::rc::Rc::new(Vec::new());
            self.rows_for = None;
            return;
        };
        let still_there = s.selected.as_ref().is_some_and(|id| {
            state.channel(id).is_some() || state.dms.iter().any(|d| d.channel == *id)
        });
        if !still_there {
            s.selected = state
                .channels_of(ChannelKind::Text)
                .next()
                .map(|c| c.id.clone());
        }
        if let Some(channel) = self.server(&key).and_then(|s| s.selected.clone()) {
            self.select(channel, cx);
        } else {
            self.rows = std::rc::Rc::new(Vec::new());
            self.rows_for = None;
        }
        // Someone watched who is gone, or whose share ended.
        self.drop_gone_watches();
    }

    /// Stops watching the screens that are no longer shared.
    fn drop_gone_watches(&mut self) {
        let gone: Vec<String> = self
            .watching
            .iter()
            .filter(|user| {
                !self
                    .voice_server_state()
                    .is_some_and(|st| st.voice.get(*user).is_some_and(|v| v.screen))
            })
            .cloned()
            .collect();
        for user in gone {
            self.unwatch_one(&user);
        }
    }

    /// The state of the server the voice call is on.
    pub fn voice_server_state(&self) -> Option<&State> {
        self.server(self.voice.server.as_deref()?)?.state.as_ref()
    }

    fn frame(&mut self, key: Key, frame: Frame, cx: &mut Context<Self>) {
        let active = self.active.as_deref() == Some(key.as_str());
        let selected = self.server(&key).and_then(|s| s.selected.clone());
        let viewing = active && cx.windows().iter().any(|w| w.downcast::<Self>().is_some());
        let me = self.me.clone();
        let trace = self.trace;
        self.dialog_frame(&key, &frame);
        let Some(s) = self.server_mut(&key) else {
            return;
        };
        let Some(state) = &mut s.state else { return };
        let changed = state.apply(&frame);
        // What `ready` says that the state does not keep.
        if let Frame::Ready(ready) = &frame {
            s.prefs = ready.prefs.clone();
            s.blocked = ready.blocked.clone();
            s.dm_open = ready.dm_open;
            s.soundboard = ready.soundboard.clone();
            s.storage = ready.storage;
            if trace {
                let sounds: Vec<String> = ready
                    .soundboard
                    .sounds
                    .iter()
                    .take(20)
                    .map(|s| {
                        format!(
                            "{}:{:?}:{}",
                            s.name,
                            s.role,
                            s.color.as_deref().unwrap_or("-")
                        )
                    })
                    .collect();
                println!("TRACE sounds {}", sounds.join(" "));
            }
        }
        let mut notify: Option<(String, String, String)> = None;
        match &frame {
            Frame::Message { m } => {
                // The message this client sent, confirmed.
                s.pending.retain(|p| p.id != m.id);
                // A conversation between two counts here too.
                if let Some(dm) = state.dms.iter_mut().find(|d| d.channel == m.channel) {
                    dm.last_seq = dm.last_seq.max(m.seq);
                }
                let seen = viewing && selected.as_deref() == Some(m.channel.as_str());
                let ping = m.author != me && pings(m, &me);
                let dm = state.dms.iter().any(|d| d.channel == m.channel);
                if !seen
                    && m.author != me
                    && (ping || dm)
                    && let Some(c) = state.channels.iter_mut().find(|c| c.id == m.channel)
                {
                    c.mentions = c.mentions.saturating_add(1);
                }
                if m.author != me && !s.blocked.contains(&m.author) {
                    let level = s.level(&m.channel);
                    let wanted = match level.as_str() {
                        "all" => true,
                        "mentions" => ping || dm,
                        _ => false,
                    };
                    if wanted && let Some(state) = &s.state {
                        let author = state.name_of(&m.author);
                        let place = match state.channel(&m.channel) {
                            Some(c) => tp(
                                "core.notify.inChannel",
                                &[
                                    ("channel", &cut(&c.name, 48)),
                                    ("server", &cut(&state.server.name, 48)),
                                ],
                            ),
                            None => tp(
                                "core.notify.inDm",
                                &[("server", &cut(&state.server.name, 48))],
                            ),
                        };
                        let body = markup::plain(&m.content, &|id| state.name_of(id));
                        notify = Some((
                            tp(
                                "core.notify.title",
                                &[("author", &author), ("where", &place)],
                            ),
                            cut(&body, 200),
                            m.channel.clone(),
                        ));
                    }
                }
                if self.trace
                    && let Some(state) = &self.server(&key).and_then(|s| s.state.as_ref())
                {
                    let channel = state.channel(&m.channel).map_or("?", |c| c.name.as_str());
                    println!(
                        "TRACE message {channel} {} {} {}",
                        state.name_of(&m.author),
                        if m.verified { "signed" } else { "UNSIGNED" },
                        m.content.replace('\n', " ")
                    );
                    if let Some(invitation) =
                        m.meta.as_deref().and_then(crate::play::Invitation::read)
                    {
                        println!(
                            "TRACE invitation {} from {} table={}",
                            invitation.name.to_lowercase(),
                            state.name_of(&m.author),
                            invitation.table
                        );
                    }
                }
            }
            Frame::Read { channel, seq } => {
                if let Some(dm) = state.dms.iter_mut().find(|d| d.channel == *channel) {
                    dm.read_seq = Some(*seq);
                }
            }
            // Signed by its author and of now, or the core would not have
            // passed it on.
            Frame::Eph { e } => {
                let Some(files) = schatter_core::ephemeral::files(e.meta.as_deref()) else {
                    return;
                };
                if s.blocked.contains(&e.author) || s.ephemeral.iter().any(|x| x.id == e.id) {
                    return;
                }
                // From someone we have no conversation with yet: it is
                // ours with them if its id says so; else no place of ours.
                let known = state.channel(&e.channel).is_some()
                    || state.dms.iter().any(|d| d.channel == e.channel);
                if !known {
                    let ours = e.author != me
                        && schatter_proto::dm_channel_id(&state.server.id, &me, &e.author)
                            == e.channel;
                    if !ours || state.dms.len() >= 1000 {
                        return;
                    }
                    state.dms.push(schatter_core::wire::Dm {
                        channel: e.channel.clone(),
                        peer: e.author.clone(),
                        last_seq: 0,
                        read_seq: Some(0),
                    });
                }
                if s.ephemeral.len() >= EPH_ITEMS {
                    s.ephemeral.remove(0);
                }
                s.ephemeral.push(EphItem {
                    id: cut(&e.id, 64),
                    channel: e.channel.clone(),
                    author: e.author.clone(),
                    content: cut(&e.content, markup::MAX_TEXT),
                    at: e.at,
                    until: Instant::now() + Duration::from_secs(u64::from(e.ttl)),
                    files: files
                        .into_iter()
                        .map(|f| EphFile {
                            name: cut(&f.name, 200),
                            size: f.size,
                            spoiler: f.spoiler,
                            got: 0,
                            data: None,
                            error: None,
                        })
                        .collect(),
                    mine: false,
                    to: None,
                    sending: false,
                    failed: None,
                });
                let seen = viewing && selected.as_deref() == Some(e.channel.as_str());
                if e.author != me && !seen {
                    *s.eph_unseen.entry(e.channel.clone()).or_default() += 1;
                }
                let dm = state.dms.iter().any(|d| d.channel == e.channel);
                let wanted = match s.level(&e.channel).as_str() {
                    "all" => true,
                    "mentions" => dm,
                    _ => false,
                };
                let Some(state) = &s.state else { return };
                if e.author != me && wanted {
                    let author = state.name_of(&e.author);
                    let place = match state.channel(&e.channel) {
                        Some(c) => tp(
                            "core.notify.inChannel",
                            &[
                                ("channel", &cut(&c.name, 48)),
                                ("server", &cut(&state.server.name, 48)),
                            ],
                        ),
                        None => tp(
                            "core.notify.inDm",
                            &[("server", &cut(&state.server.name, 48))],
                        ),
                    };
                    // Never what it says: a notification outlives it.
                    notify = Some((
                        tp(
                            "core.notify.title",
                            &[("author", &author), ("where", &place)],
                        ),
                        t("core.notify.ephemeral"),
                        e.channel.clone(),
                    ));
                }
                if trace {
                    println!(
                        "TRACE eph {} {} files={}",
                        state.name_of(&e.author),
                        e.content.replace('\n', " "),
                        e.meta.is_some()
                    );
                }
            }
            Frame::EphSent { id, to, relay } => {
                if let Some(e) = s.eph_mut(id).filter(|e| e.mine) {
                    e.to = Some(*to);
                    e.sending = *relay && e.failed.is_none();
                }
                if trace {
                    println!("TRACE eph-sent {to} relay={relay}");
                }
            }
            Frame::EphEnd { id, reason } => {
                if let Some(e) = s.eph_mut(id) {
                    let why = eph_reason(reason, e.mine);
                    if e.mine {
                        if e.sending {
                            e.sending = false;
                            e.failed = Some(why);
                        }
                    } else {
                        for f in e.files.iter_mut().filter(|f| f.data.is_none()) {
                            f.error.get_or_insert_with(|| why.clone());
                        }
                    }
                }
            }
            Frame::History { channel, .. }
                if s.paging
                    .as_ref()
                    .is_some_and(|(p, _)| p.contains(&format!(":{channel}:"))) =>
            {
                s.paging = None;
            }
            Frame::Messages { messages, gone, .. } => {
                for m in messages {
                    s.previews.insert(m.id.clone(), Some(m.clone()));
                }
                for id in gone {
                    s.previews.insert(id.clone(), None);
                }
            }
            Frame::Deleted { id, .. } => {
                if trace {
                    println!("TRACE deleted {id}");
                }
                if s.previews.contains_key(id) {
                    s.previews.insert(id.clone(), None);
                }
            }
            Frame::Notify { scope, level } => match level {
                Some(level) => {
                    s.prefs.insert(scope.clone(), level.clone());
                }
                None => {
                    s.prefs.remove(scope);
                }
            },
            Frame::DmSettings { blocked, dm_open } => {
                s.blocked = blocked.clone();
                s.dm_open = *dm_open;
            }
            Frame::Dm { dm } => {
                // A conversation that was asked for opens.
                if s.acting.remove(&format!("dm:{}", dm.peer)).is_some() {
                    s.selected = Some(dm.channel.clone());
                }
            }
            Frame::Presence { presence } => {
                if s.presence.len() < 1000 || s.presence.contains_key(&presence.user) {
                    s.presence.insert(presence.user.clone(), presence.clone());
                }
            }
            Frame::Acted { id } => {
                if let Some(what) = s.acting.remove(id)
                    && what == Acting::Leave
                {
                    self.remove_server(&key, cx);
                    return;
                }
            }
            Frame::Invite { code } => {
                if let Some(Dialog::Invite(d)) = &mut self.dialog
                    && d.server == key
                {
                    d.code = Some(cut(code, 200));
                }
            }
            Frame::Edited { id, content, .. } if trace => {
                println!("TRACE edited {id} {}", content.replace('\n', " "));
            }
            Frame::Reaction {
                id,
                emoji,
                on,
                user,
                ..
            } if trace => {
                println!("TRACE reaction {id} {emoji} {on} {}", state.name_of(user));
            }
            Frame::VoiceState { state: v } if trace => {
                println!(
                    "TRACE voicestate {} in={} screen={} viewers={}",
                    state.name_of(&v.user),
                    v.channel.is_some(),
                    v.screen,
                    v.viewers.len()
                );
            }
            Frame::Error {
                code,
                message,
                reference,
            } => {
                self.trace(|| format!("error {code} {message}"));
                let known = reference.as_deref().is_some_and(|r| {
                    self.server(&key).is_some_and(|s| {
                        s.pending.iter().any(|p| p.id == r)
                            || s.ephemeral.iter().any(|e| e.mine && e.id == r)
                    })
                });
                if let Some(r) = reference.as_deref()
                    && let Some(s) = self.server_mut(&key)
                {
                    if let Some(p) = s.pending.iter_mut().find(|p| p.id == r) {
                        p.failed = Some(cut(message, 200));
                    }
                    if let Some(e) = s
                        .eph_mut(r)
                        .filter(|e| e.mine && e.to.is_none() || e.sending)
                    {
                        e.sending = false;
                        e.failed = Some(cut(message, 200));
                    }
                    s.acting.remove(r);
                }
                if !known {
                    self.say_notice(message.clone());
                }
                self.rebuild();
            }
            _ => {}
        }
        if let Some((title, body, channel)) = notify
            && self.prefs.notifications
        {
            let body = if self.prefs.notify_preview {
                body
            } else {
                t("core.notify.newMessage")
            };
            let focused = cx
                .active_window()
                .is_some_and(|w| w.downcast::<Self>().is_some());
            if !focused || !viewing || selected.as_deref() != Some(channel.as_str()) {
                let tag = self.next_note;
                self.next_note = self.next_note.wrapping_add(1);
                if self.notes.len() >= 32 {
                    self.notes.pop_front();
                }
                self.notes.push_back((tag, key.clone(), channel.clone()));
                crate::desktop::notify(&title, &body, tag);
            }
        }
        if changed.all
            && let Some(state) = self.server(&key).and_then(|s| s.state.as_ref())
        {
            self.trace(|| {
                format!(
                    "ready members={} channels={}",
                    state.members.len(),
                    state.channels.len()
                )
            });
        }
        if active {
            if changed.all {
                self.after_ready(cx);
            } else if (changed.messages
                || changed.members
                || matches!(
                    frame,
                    Frame::Messages { .. }
                        | Frame::Error { .. }
                        | Frame::Eph { .. }
                        | Frame::EphSent { .. }
                        | Frame::EphEnd { .. }
                ))
                && touches(&frame, selected.as_deref())
            {
                self.rebuild();
            }
        }
        if changed.voice {
            self.voice_changed(&key, &frame);
        }
    }

    /// Someone came, went or started sharing in voice.
    fn voice_changed(&mut self, key: &str, frame: &Frame) {
        if self.voice.server.as_deref() != Some(key) {
            return;
        }
        if let Frame::VoiceState { state: v } = frame
            && v.user != self.me
        {
            let mine = self.voice.channel.clone();
            let screen = format!("screen:{}", v.user);
            if mine.is_some() && v.channel == mine {
                // Came, or changed what they do: a share that starts.
                if v.screen && self.heard.insert(screen.clone()) {
                    self.cue(Cue::Stream);
                }
                if self.heard.insert(v.user.clone()) {
                    self.cue(Cue::Join);
                }
            } else if self.heard.remove(&v.user) {
                self.cue(Cue::Leave);
            }
            if !v.screen {
                self.heard.remove(&screen);
            }
        }
        self.drop_gone_watches();
    }

    fn cue(&self, cue: Cue) {
        if self.prefs.sounds {
            let tone = match cue {
                Cue::Join => crate::net::Tone::Join,
                Cue::Leave => crate::net::Tone::Leave,
                Cue::Stream => crate::net::Tone::Stream,
            };
            self.send(Cmd::Cue {
                tone,
                volume: self.prefs.cue_volume,
            });
        }
    }

    /// How a share is made, as the settings say.
    fn share_options(&self) -> crate::net::ShareOptions {
        let p = &self.prefs;
        let motion = p.screen_hint == "motion";
        let max = match p.screen_res.as_str() {
            "720" => (1280, 720),
            "1440" => (2560, 1440),
            "source" => (4096, 2160),
            _ => (1920, 1080),
        };
        crate::net::ShareOptions {
            target: p.share_target.clone(),
            pointer: p.share_pointer,
            fps: if motion {
                p.screen_game_fps
            } else {
                p.screen_fps
            },
            max,
            mbit: p.screen_mbit,
            motion,
            sound: p.share_sound,
        }
    }

    fn remove_server(&mut self, key: &str, cx: &mut Context<Self>) {
        self.send(Cmd::Remove {
            server: key.to_owned(),
        });
        self.servers.retain(|s| s.key != key);
        if self.active.as_deref() == Some(key) {
            self.active = self.servers.first().map(|s| s.key.clone());
            self.after_ready(cx);
        }
        self.dialog = None;
        cx.notify();
    }

    /// Once a second: messages that were not confirmed in time, notices
    /// that were read, marks that faded.
    fn second(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;
        let now = Instant::now();
        let looking = self.rows_for.clone();
        for s in &mut self.servers {
            // What has had its time goes; where some are shown, their time
            // left is counted down.
            let before = s.ephemeral.len();
            s.ephemeral.retain(|e| e.until > now);
            let gone = s.ephemeral.len() != before;
            let ephemeral = &s.ephemeral;
            s.eph_unseen
                .retain(|c, _| ephemeral.iter().any(|e| e.channel == *c && !e.mine));
            if gone
                || looking.as_ref().is_some_and(|(k, c)| {
                    *k == s.key && s.ephemeral.iter().any(|e| e.channel == *c)
                })
            {
                changed = true;
            }
            for p in &mut s.pending {
                if p.failed.is_none() && p.at.elapsed() > SEND_WITHIN {
                    p.failed = Some(t("core.msg.sendingFailed"));
                    changed = true;
                }
            }
            if s.marked
                .as_ref()
                .is_some_and(|(_, until)| *until < Instant::now())
            {
                s.marked = None;
                changed = true;
            }
        }
        if changed {
            self.rebuild();
            cx.notify();
        }
        if self
            .notice
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() > Duration::from_secs(6))
        {
            self.notice = None;
            cx.notify();
        }
        // The presence of whoever's card is open, every four seconds.
        if let Some(Menu {
            kind: MenuKind::Member { server, user },
            ..
        }) = &self.menu
            && time::now_ms() / 1000 % 4 == 0
            && self.server(server).is_some_and(|s| s.has("presence"))
        {
            self.send(Cmd::Request {
                server: server.clone(),
                request: Request::PresenceGet { user: user.clone() },
            });
        }
        // Being here, as the web client says it: at most every 30 seconds.
        let _ = cx;
    }

    // ------------------------------------------------------- pictures

    /// The picture `wanted`, asked for if it was not.
    pub fn picture(&mut self, wanted: Wanted) -> Option<ImageSource> {
        if let Some(at) = self.picture_use.iter().position(|w| *w == wanted) {
            self.picture_use.remove(at);
        }
        self.picture_use.push_back(wanted.clone());
        match self.pictures.get(&wanted) {
            Some(Pic::Ready(p)) => Some(ImageSource::Render(p.image.clone())),
            Some(Pic::Loading | Pic::Missing) => None,
            None => {
                while self.pictures.len() >= MAX_PICTURES {
                    let Some(oldest) = self.picture_use.pop_front() else {
                        break;
                    };
                    if let Some(Pic::Ready(old)) = self.pictures.remove(&oldest) {
                        self.retired.push_back((old.image, 0, Instant::now()));
                    }
                }
                self.pictures.insert(wanted.clone(), Pic::Loading);
                self.send(Cmd::Fetch(wanted));
                None
            }
        }
    }

    pub fn picture_size(&self, wanted: &Wanted) -> Option<(u32, u32)> {
        match self.pictures.get(wanted) {
            Some(Pic::Ready(p)) => Some((p.width, p.height)),
            _ => None,
        }
    }

    /// The picture of a member of a server, if they have one.
    pub fn face(&mut self, server: &str, user: &str) -> Option<ImageSource> {
        let hash = self
            .server(server)?
            .state
            .as_ref()?
            .members
            .get(user)?
            .avatar
            .clone()?;
        self.picture(Wanted::Avatar {
            server: server.to_owned(),
            hash,
        })
    }

    // ---------------------------------------------------------- voice

    fn toggle_voice(&mut self, target: Option<(Key, String)>) {
        let target = target.or_else(|| {
            let s = self.active_server()?;
            let state = s.state.as_ref()?;
            state
                .channels_of(ChannelKind::Voice)
                .next()
                .map(|c| (s.key.clone(), c.id.clone()))
        });
        let current = self.voice.server.clone().zip(self.voice.channel.clone());
        match (current, target) {
            (Some(current), Some(wanted)) if current != wanted => {
                self.join_voice(wanted.0, wanted.1);
            }
            (Some(_), _) => self.send(Cmd::LeaveVoice),
            (None, Some(wanted)) => self.join_voice(wanted.0, wanted.1),
            (None, None) => {}
        }
    }

    fn join_voice(&mut self, server: Key, channel: String) {
        self.trace(|| format!("join {channel}"));
        if self.voice.channel.is_none() && self.prefs.join_muted && !self.muted {
            self.muted = true;
            self.send(Cmd::SetMuted(true));
        }
        self.send(Cmd::JoinVoice { server, channel });
    }

    /// Goes to the voice channel after the one this client is in.
    fn next_voice(&mut self) {
        let Some(s) = self.active_server() else {
            return;
        };
        let Some(state) = &s.state else { return };
        let ids: Vec<String> = state
            .channels_of(ChannelKind::Voice)
            .map(|c| c.id.clone())
            .collect();
        let here = (self.voice.server.as_deref() == Some(s.key.as_str()))
            .then(|| self.voice.channel.clone())
            .flatten();
        let at = ids.iter().position(|id| Some(id) == here.as_ref());
        let next = ids
            .get(at.map_or(0, |at| (at + 1) % ids.len().max(1)))
            .cloned();
        let key = s.key.clone();
        if let Some(next) = next
            && Some(&next) != here.as_ref()
        {
            self.join_voice(key, next);
        }
    }

    /// Stops watching every screen.
    fn unwatch(&mut self) {
        for user in std::mem::take(&mut self.watching) {
            self.send(Cmd::Watch { user, on: false });
        }
        self.stage_focus = None;
    }

    fn unwatch_one(&mut self, user: &str) {
        if let Some(at) = self.watching.iter().position(|w| w == user) {
            let user = self.watching.remove(at);
            self.send(Cmd::Watch { user, on: false });
        }
        if self.stage_focus.as_deref() == Some(user) {
            self.stage_focus = None;
        }
    }

    /// Watches `user`'s screen beside the others, or stops; without a
    /// user: the first screen shared in the channel, or stops watching all.
    fn toggle_watch(&mut self, user: Option<String>) {
        let Some(channel) = self.voice.channel.clone() else {
            return;
        };
        let Some(state) = self.voice_server_state() else {
            return;
        };
        let me = state.me.id.clone();
        let user = match user {
            Some(user) => user,
            None if !self.watching.is_empty() => {
                self.unwatch();
                return;
            }
            None => match state
                .voices_in(&channel)
                .find(|v| v.screen && v.user != me)
                .map(|v| v.user.clone())
            {
                Some(user) => user,
                None => return,
            },
        };
        if self.watching.contains(&user) {
            self.unwatch_one(&user);
        } else if self.watching.len() < MAX_WATCHED {
            self.send(Cmd::Watch {
                user: user.clone(),
                on: true,
            });
            self.watching.push(user);
        }
    }

    fn set_gate(&mut self, gate: schatter_gate::Settings) {
        let gate = schatter_gate::Settings::unpack(gate.pack());
        if gate != self.gate {
            self.gate = gate;
            self.send(Cmd::SetGate(gate));
        }
    }

    fn toggle_mute(&mut self) {
        // Unmuting while deafened also undeafens, as in the web client.
        if self.deafened && self.muted {
            self.deafened = false;
            self.send(Cmd::SetDeafened(false));
        }
        self.muted = !self.muted;
        self.send(Cmd::SetMuted(self.muted));
    }

    fn toggle_deafen(&mut self) {
        self.deafened = !self.deafened;
        self.send(Cmd::SetDeafened(self.deafened));
    }

    /// The push-to-talk key went down or up.
    fn talk(&mut self, held: bool) {
        if self.prefs.push_to_talk && self.talk_held != held {
            self.talk_held = held;
            self.send(Cmd::PushToTalk { on: true, held });
        }
    }

    fn next_server(&mut self, cx: &mut Context<Self>) {
        let keys: Vec<Key> = self.servers.iter().map(|s| s.key.clone()).collect();
        let at = keys.iter().position(|k| Some(k) == self.active.as_ref());
        if let Some(next) = keys.get(at.map_or(0, |at| (at + 1) % keys.len().max(1))) {
            self.go_to(next.clone(), cx);
        }
    }

    pub fn open(&mut self, dialog: Dialog, cx: &mut Context<Self>) {
        self.trace(|| format!("dialog {}", dialog.name()));
        self.end_mic_test();
        self.menu = None;
        self.dialog = Some(dialog);
        self.style_dialog_fields(cx);
        cx.notify();
    }

    /// The fields of the dialog in the colours of the theme.
    pub(super) fn style_dialog_fields(&mut self, cx: &mut Context<Self>) {
        let th = theme(cx).clone();
        let style = schatter_input::InputStyle {
            text: th.text,
            placeholder: th.text_3,
            cursor: th.accent,
            selection: th.accent_soft,
        };
        for field in self.dialog_fields() {
            field.update(cx, |f, cx| f.set_style(style.clone(), cx));
        }
    }

    /// The test of the microphone ends with the settings; a call goes on.
    pub(super) fn end_mic_test(&mut self) {
        if self.mic_testing {
            self.mic_testing = false;
            self.send(Cmd::MicTest(false));
        }
        if self.monitoring {
            self.monitoring = false;
            self.send(Cmd::Monitor(false));
        }
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        // An explanation open in it goes with it.
        self.term_hover = None;
        self.end_mic_test();
        self.dialog = None;
        self.focused = false;
        cx.notify();
    }

    fn act(
        &mut self,
        server: &str,
        action: schatter_core::wire::Action,
        what: Acting,
    ) -> Option<String> {
        let id = schatter_core::new_id().ok()?;
        if let Some(s) = self.server_mut(server) {
            s.acting.insert(id.clone(), what);
        }
        self.send(Cmd::Act {
            server: server.to_owned(),
            id: id.clone(),
            action,
        });
        Some(id)
    }
}

/// The tray's words in the language in use.
fn tray_words() -> crate::desktop::Words {
    crate::desktop::Words {
        show: t("core.desktop.show"),
        mute: t("core.desktop.mute"),
        deafen: t("core.desktop.deafen"),
        leave: t("core.desktop.leave"),
        quit: t("core.desktop.quit"),
        off: t("core.desktop.off"),
        live: t("core.desktop.live"),
        muted: t("core.desktop.muted"),
        deaf: t("core.desktop.deaf"),
    }
}

/// The tones of voice (`voice.svelte.ts`).
#[derive(Debug, Clone, Copy)]
pub enum Cue {
    Join,
    Leave,
    Stream,
}

/// Whether a message mentions `me`.
pub fn pings(m: &Message, me: &str) -> bool {
    if m.ping {
        return true;
    }
    let Some(meta) = m
        .meta
        .as_deref()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
    else {
        return false;
    };
    meta.get("all").and_then(|v| v.as_bool()) == Some(true)
        || meta.get("here").and_then(|v| v.as_bool()) == Some(true)
        || meta
            .get("at")
            .and_then(|v| v.as_array())
            .is_some_and(|at| at.iter().take(20).any(|v| v.as_str() == Some(me)))
}

/// An invite field: what a server prints at its first start is a claim,
/// what a member hands out is an invite (a code or a link with one).
pub fn split_code(code: &str) -> (Option<String>, Option<String>) {
    let code = code.trim();
    if let Some(claim) = code.strip_prefix("claim:") {
        return (None, Some(claim.to_owned()));
    }
    if let Some(at) = code.find("claim=") {
        let claim = code[at + 6..].split(['&', '#', ' ']).next().unwrap_or("");
        return (None, Some(claim.to_owned()));
    }
    let invite = match code.find("invite=") {
        Some(at) => code[at + 7..].split(['&', '#', ' ']).next().unwrap_or(""),
        None => code,
    };
    ((!invite.is_empty()).then(|| invite.to_owned()), None)
}

/// Whether a frame is about the channel on screen.
fn touches(frame: &Frame, selected: Option<&str>) -> bool {
    let channel = match frame {
        Frame::Message { m } => &m.channel,
        Frame::Eph { e } => &e.channel,
        Frame::History { channel, .. }
        | Frame::Edited { channel, .. }
        | Frame::Deleted { channel, .. }
        | Frame::FileChanged { channel, .. }
        | Frame::Reaction { channel, .. } => channel,
        // About several channels, or none in particular.
        _ => return true,
    };
    selected == Some(channel.as_str())
}

/// At most `max` characters of what a server sent, for showing: the
/// server's own limits are far below these, and a server that ignores them
/// does not get to fill the window.
pub fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

impl Render for Client {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.screens_frame(window);
        // The title says how many mentions wait, as the web client's tab.
        let waiting: u32 = self.servers.iter().map(Server::mentions).sum();
        if waiting != self.title_count {
            self.title_count = waiting;
            window.set_window_title(&if waiting > 0 {
                format!("({waiting}) Schatter")
            } else {
                "Schatter".to_owned()
            });
        }
        // The tray shows how one is in voice, and that mentions wait.
        let voice = if self.voice.channel.is_none() {
            crate::desktop::Voice::Off
        } else if self.deafened {
            crate::desktop::Voice::Deaf
        } else if self.muted {
            crate::desktop::Voice::Muted
        } else {
            crate::desktop::Voice::Live
        };
        self.desk.show(voice, waiting > 0, &tray_words());
        // What had the focus may be gone (the line to write in, when one
        // may no longer write): the window takes it, so that its keys work.
        if window.focused(cx).is_none() {
            window.focus(&self.focus);
        }
        let th = theme(cx).clone();
        let root = div()
            .id("schatter")
            .track_focus(&self.focus)
            .key_context("Schatter")
            .on_action(cx.listener(|this, _: &ToggleVoice, _, cx| {
                this.toggle_voice(None);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NextVoice, _, cx| {
                this.next_voice();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleMute, _, cx| {
                this.toggle_mute();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleDeafen, _, cx| {
                this.toggle_deafen();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleGate, _, cx| {
                use schatter_gate::Mode;
                let mode = match this.gate.mode {
                    Mode::Voice => Mode::Always,
                    Mode::Always => Mode::Voice,
                };
                this.set_gate(schatter_gate::Settings { mode, ..this.gate });
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleEphemeral, _, cx| {
                let can = this.editing.is_none()
                    && this.active_server().is_some_and(|s| s.has("eph"))
                    && this.rows_for.is_some();
                if can || this.eph {
                    this.eph = !this.eph;
                    this.eph_picks.clear();
                    this.replying = None;
                    this.trace(|| format!("ephemeral {}", this.eph));
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleShare, _, cx| {
                if this.voice.channel.is_some() {
                    this.want_share = !this.voice.sharing;
                    this.send(Cmd::ShareOptions(this.share_options()));
                    this.send(Cmd::Share(this.want_share));
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleWatch, _, cx| {
                this.toggle_watch(None);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NextField, window, cx| {
                this.next_field(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextChannel, _, cx| {
                this.next_channel(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NextServer, _, cx| this.next_server(cx)))
            .on_action(cx.listener(|this, _: &Cancel, window, cx| this.cancel(window, cx)))
            .on_action(cx.listener(|this, _: &EditLast, window, cx| this.edit_last(window, cx)))
            .on_action(cx.listener(|this, _: &TogglePool, window, cx| {
                this.toggle_pool(window, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &InvitePool, window, cx| {
                this.invite_pool(window, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &JoinGame, _, cx| {
                this.join_newest_game();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleGameSound, _, cx| {
                this.toggle_game_sound();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                let dialog = settings::SettingsDialog::new(this, window, cx);
                this.open(Dialog::Settings(dialog), cx);
            }))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {
                    this.trace(|| format!("click {} {}", e.position.x, e.position.y));
                    // A click on something that takes no keys leaves them
                    // with the line to write in, as in the web client.
                    cx.defer_in(window, |this, window, cx| {
                        if this.dialog.is_none() && this.focus.is_focused(window) {
                            let composer = this.composer.read(cx).focus_handle(cx);
                            window.focus(&composer);
                        }
                    });
                }),
            )
            .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, _, cx| {
                if this.captured(&e.keystroke, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.prefs.push_to_talk && e.keystroke.key == this.prefs.ptt_key && !e.is_held {
                    this.talk(true);
                    cx.notify();
                }
            }))
            .on_key_up(cx.listener(|this, e: &gpui::KeyUpEvent, _, cx| {
                if this.prefs.push_to_talk && e.keystroke.key == this.prefs.ptt_key {
                    this.talk(false);
                    cx.notify();
                }
            }))
            .size_full()
            .relative()
            .flex()
            .bg(th.surface)
            .text_color(th.text)
            .font_family(th.font.clone())
            .text_size(theme::FS_M);

        if self.my_name.trim().is_empty() {
            return root.child(self.welcome_view(cx)).into_any_element();
        }
        let show_members = self.prefs.members_open
            && self
                .active_server()
                .is_some_and(|s| s.state.is_some() && s.status == ConnStatus::Online);
        if std::mem::take(&mut self.focus_game) && self.play.is_some() {
            window.focus(&self.play_focus);
        }
        if self.dialog.is_none()
            && !self.focused
            && self.active_server().is_some_and(|s| s.state.is_some())
        {
            self.focused = true;
            if self.play.is_none() {
                let composer = self.composer.read(cx).focus_handle(cx);
                window.focus(&composer);
            }
        }
        let main = self.main_view(window, cx);
        root.child(self.rail(cx))
            .child(self.sidebar(window, cx))
            .child(main)
            .when(show_members, |d| d.child(self.members(cx)))
            .children(self.menu_view(window, cx))
            .children(self.dialog_view(window, cx))
            .children(self.term_view(cx))
            .into_any_element()
    }
}

impl Client {
    fn welcome_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let th = theme(cx).clone();
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                parts::float(true, cx)
                    .w(px(420.))
                    .p(theme::S6)
                    .flex()
                    .flex_col()
                    .gap(theme::S4)
                    .child(
                        div()
                            .text_size(theme::FS_L)
                            .child(t("sidebar.welcome.name")),
                    )
                    .child(div().text_color(th.text_2).child(t("sidebar.welcome.hint")))
                    .child(parts::field(
                        t("common.name"),
                        parts::input_box(true, cx).child(self.welcome.clone()),
                        cx,
                    ))
                    .child(
                        parts::btn(
                            "welcome-go",
                            t("sidebar.welcome.continue"),
                            parts::Kind::Primary,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            let name = this.welcome.read(cx).text().trim().to_owned();
                            if !name.is_empty() {
                                this.my_name = name.clone();
                                this.send(Cmd::SetName(name));
                                cx.notify();
                            }
                        })),
                    ),
            )
    }

    /// The middle: the channel, or what stands where it would be.
    fn main_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let has_channel = self
            .active_server()
            .is_some_and(|s| s.state.is_some() && s.selected.is_some());
        let body = if has_channel {
            self.chat(window, cx).into_any_element()
        } else {
            self.conn_state(cx).into_any_element()
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(theme(cx).surface)
            .children(self.offer_view(cx))
            // With a channel open, the chat shows them under its header.
            .when(!has_channel, |d| {
                d.children(self.stage_view(cx))
                    .children(self.game_panel(window, cx))
            })
            .child(body)
            .into_any_element()
    }

    /// A newer version of this program that a server offers, not yet
    /// noticed: the desktop app's notice (`App.svelte`).
    fn offer(&self) -> Option<(Key, crate::offer::Offer)> {
        let own = env!("CARGO_PKG_VERSION");
        self.servers.iter().find_map(|s| {
            let info = s.state.as_ref().map(|st| &st.server)?;
            let offer = crate::offer::offer(info.native.as_ref(), &s.key)?;
            let noticed = self.prefs.noticed.get(&s.key).map_or("", String::as_str);
            crate::offer::should_notice(&offer.version, own, noticed)
                .then(|| (s.key.clone(), offer))
        })
    }

    fn offer_view(&mut self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (key, offer) = self.offer()?;
        let th = theme(cx).clone();
        // The words around the link, and the link's, as the web has them.
        let text = tp(
            "sidebar.app.desktopNotice",
            &[("version", &offer.version), ("server", &offer.host)],
        );
        let (before, rest) = text.split_once("<link>").unwrap_or((&text, ""));
        let (link, after) = rest.split_once("</link>").unwrap_or((rest, ""));
        let (k1, k2, v1, v2, href) = (
            key.clone(),
            key,
            offer.version.clone(),
            offer.version.clone(),
            offer.href.clone(),
        );
        let line = format!("offer {} {}", offer.version, offer.href);
        if self.offer_traced.as_ref() != Some(&line) {
            self.trace(|| line.clone());
            self.offer_traced = Some(line);
        }
        Some(
            div()
                .id("offer")
                .flex_none()
                .flex()
                .items_center()
                .gap(theme::S3)
                .px(theme::S4)
                .py(theme::S2)
                .bg(th.fill)
                .text_size(theme::FS_S)
                .child(div().flex_1().min_w_0().child(SharedString::from(
                    format!("{before}{after}").trim().to_owned(),
                )))
                .child(
                    parts::small_btn(
                        "offer-get",
                        link.trim().to_owned(),
                        parts::Kind::Primary,
                        cx,
                    )
                    .tooltip(parts::tip(format!("sha256 {}", offer.sha256)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.open_url(&href);
                        this.noticed(&k1, &v1);
                        cx.notify();
                    })),
                )
                .child(
                    parts::small_btn(
                        "offer-dismiss",
                        t("sidebar.dismiss"),
                        parts::Kind::Plain,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.noticed(&k2, &v2);
                        cx.notify();
                    })),
                )
                .into_any_element(),
        )
    }

    fn noticed(&mut self, server: &str, version: &str) {
        self.trace(|| format!("noticed {version}"));
        self.prefs
            .noticed
            .insert(server.to_owned(), version.to_owned());
        self.save_prefs();
    }

    fn next_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Dialog::AddServer(d)) = &self.dialog {
            let fields = [&d.address, &d.invite];
            let at = fields
                .iter()
                .position(|f| f.read(cx).focus_handle(cx).is_focused(window));
            let next = fields[at.map_or(0, |at| (at + 1) % fields.len())];
            let handle = next.read(cx).focus_handle(cx);
            window.focus(&handle);
            cx.notify();
        } else if self.mention.is_some() {
            self.mention_pick(cx);
        }
    }

    /// Escape: closes what is open, or stops a reply or an edit.
    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let closed = self.mention.take().is_some() || self.menu.take().is_some();
        if !closed {
            if self.dialog.is_some() {
                self.close(cx);
            } else if self.editing.is_some() {
                self.stop_editing(window, cx);
            } else {
                self.replying = None;
            }
        }
        cx.notify();
    }
}

impl Focusable for Client {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

pub fn bind_keys(cx: &mut App) {
    use gpui::KeyBinding;
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.bind_keys([
        KeyBinding::new("ctrl-j", ToggleVoice, None),
        KeyBinding::new("ctrl-shift-j", NextVoice, None),
        KeyBinding::new("ctrl-m", ToggleMute, None),
        KeyBinding::new("ctrl-d", ToggleDeafen, None),
        KeyBinding::new("ctrl-g", ToggleGate, None),
        KeyBinding::new("ctrl-e", ToggleEphemeral, None),
        KeyBinding::new("ctrl-shift-s", ToggleShare, None),
        KeyBinding::new("ctrl-shift-w", ToggleWatch, None),
        KeyBinding::new("ctrl-tab", NextChannel, None),
        KeyBinding::new("ctrl-pagedown", NextServer, None),
        KeyBinding::new("ctrl-,", OpenSettings, None),
        KeyBinding::new("ctrl-shift-p", TogglePool, None),
        KeyBinding::new("ctrl-shift-o", InvitePool, None),
        KeyBinding::new("ctrl-shift-g", JoinGame, None),
        KeyBinding::new("ctrl-shift-k", ToggleGameSound, None),
        KeyBinding::new("tab", NextField, None),
        KeyBinding::new("escape", Cancel, None),
        KeyBinding::new("ctrl-q", Quit, None),
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_files_of_an_ephemeral_message_are_only_its_authors() {
        let mut s = Server::new("https://s".into(), String::new());
        s.ephemeral.push(EphItem {
            id: "x".into(),
            channel: "c".into(),
            author: "alice".into(),
            content: String::new(),
            at: 0,
            until: Instant::now(),
            files: vec![EphFile {
                name: "key.bin".into(),
                size: 1,
                spoiler: false,
                got: 0,
                data: None,
                error: None,
            }],
            mine: false,
            to: None,
            sending: false,
            failed: None,
        });
        // Mallory reusing Alice's id once her transfer ended.
        assert!(s.eph_file("x", "mallory", 0).is_none());
        assert!(s.eph_file("x", "alice", 0).is_some());
        assert!(s.eph_file("x", "alice", 1).is_none());
    }
}
