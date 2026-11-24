//! The window: a form to get to a server, then channels on the left, the
//! messages of one in the middle with a line to write in, who is in voice,
//! and the screen being watched on the right.
//!
//! It keeps a [`State`] built from what the network thread passes on, and
//! draws from that. A game, when one is played, is a panel on the right
//! (`play.rs`), its own thread behind it: two players at this window, or a
//! table on the server that someone invited to with a message. Every
//! action has a key, so the program can be driven (and tested) without a
//! mouse.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    App, ClickEvent, Context, Entity, FocusHandle, Focusable, Hsla, ImageSource, KeyDownEvent,
    ListAlignment, ListState, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    RenderImage, ScrollWheelEvent, SharedString, Subscription, Window, actions, canvas, div, hsla,
    img, list, prelude::*, px, rgb,
};
use schatter_core::State;
use schatter_core::wire::{ChannelKind, Frame};
use schatter_input::{InputEvent, TextInput};
use tokio::sync::mpsc;

use crate::net::{Cmd, ConnStatus, Update, VoiceStatus};
use crate::play::{self, Play};
use crate::stage::Stage;

actions!(
    schatter,
    [
        ToggleVoice,
        ToggleMute,
        ToggleDeafen,
        ToggleGate,
        ToggleShare,
        ToggleWatch,
        NextChannel,
        NextVoice,
        NextField,
        TogglePool,
        InvitePool,
        JoinGame,
        ToggleGameSound,
        Quit
    ]
);

/// What the form starts with.
#[derive(Debug, Clone, Default)]
pub struct Start {
    pub name: String,
    pub address: String,
    pub invite: String,
    /// Connect at once, without waiting for the button.
    pub go: bool,
    /// The voice gate as it was left.
    pub gate: schatter_gate::Settings,
}

/// A line of the message list, ready to draw.
#[derive(Clone, PartialEq)]
enum Row {
    /// "Older messages": asks for the page before `before`.
    Older { before: i64 },
    Message {
        author: SharedString,
        colour: Hsla,
        time: SharedString,
        text: SharedString,
        verified: bool,
        edited: bool,
        /// An invitation to a game, and what can be done about it here.
        game: Option<RowGame>,
    },
}

#[derive(Clone, PartialEq)]
struct RowGame {
    table: String,
    channel: String,
    /// What the row says instead of a button, when there is no joining.
    note: Option<SharedString>,
}

pub struct Client {
    net: mpsc::UnboundedSender<Cmd>,
    stage: Stage,
    trace: bool,
    focus: FocusHandle,

    status: ConnStatus,
    state: Option<State>,
    selected: Option<String>,
    rows: Arc<Vec<Row>>,
    list: ListState,
    composer: Entity<TextInput>,

    form_name: Entity<TextInput>,
    form_address: Entity<TextInput>,
    form_invite: Entity<TextInput>,
    form_error: Option<SharedString>,

    voice: VoiceStatus,
    muted: bool,
    deafened: bool,
    gate: schatter_gate::Settings,
    want_share: bool,
    levels: HashMap<String, f32>,
    watching: Option<String>,
    picture: Option<(Arc<RenderImage>, u32, u32)>,
    /// Pictures that were replaced, with how many frames ago and when.
    retired: std::collections::VecDeque<(Arc<RenderImage>, u8, Instant)>,
    notice: Option<(SharedString, Instant)>,
    /// Whether the line to write in was given the focus since the server
    /// came into view.
    focused: bool,
    /// A game, and which one it is (a new game ends the watch on the one
    /// before).
    play: Option<Play>,
    /// Whether a game that came from the network wants the focus.
    focus_game: bool,
    play_focus: FocusHandle,
    play_count: u64,
    /// Whose turn the window last said it was, for `--trace`.
    play_turn: Option<(Option<u32>, bool)>,
    /// Whether the server had tables when the window last looked.
    tables: Option<bool>,
    /// Whether games are heard (for this run of the program).
    game_sound: bool,
    _subscriptions: Vec<Subscription>,
}

const BG: u32 = 0x1b1d22;
const PANEL: u32 = 0x16181c;
const LINE: u32 = 0x2b2e36;
const TEXT: u32 = 0xd7dae0;
const DIM: u32 = 0x8b90a0;
const ACCENT: u32 = 0x4caf6a;
const DANGER: u32 = 0xd9534f;

impl Client {
    pub fn new(
        net: mpsc::UnboundedSender<Cmd>,
        mut updates: mpsc::Receiver<Update>,
        stage: Stage,
        start: Start,
        trace: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let composer = cx.new(|cx| TextInput::new(cx, "Write a message"));
        let form_name = cx.new(|cx| TextInput::new(cx, "Your name").with_max_len(32));
        let form_address =
            cx.new(|cx| TextInput::new(cx, "https://chat.example.org").with_max_len(300));
        let form_invite =
            cx.new(|cx| TextInput::new(cx, "Invite code (if you have one)").with_max_len(100));
        form_name.update(cx, |input, cx| input.set_text(&start.name, cx));
        form_address.update(cx, |input, cx| input.set_text(&start.address, cx));
        form_invite.update(cx, |input, cx| input.set_text(&start.invite, cx));

        let mut subscriptions = vec![cx.subscribe_in(
            &composer,
            window,
            |this, input, event: &InputEvent, _window, cx| {
                if let InputEvent::Submit(text) = event {
                    this.say(text);
                    input.update(cx, |input, cx| input.clear(cx));
                }
            },
        )];
        for field in [&form_name, &form_address, &form_invite] {
            subscriptions.push(cx.subscribe_in(
                field,
                window,
                |this, _input, event: &InputEvent, _window, cx| {
                    if matches!(event, InputEvent::Submit(_)) {
                        this.connect(cx);
                    }
                },
            ));
        }

        // What the network thread says, taken in on this one.
        cx.spawn(async move |this, cx| {
            while let Some(update) = updates.recv().await {
                if this.update(cx, |this, cx| this.took(update, cx)).is_err() {
                    return;
                }
            }
            // The thread behind the window is gone: say so, where the
            // window would otherwise look alive and do nothing.
            let gone = Update::Status(ConnStatus::Failed(
                "The program's connection ended unexpectedly. Start it again.".into(),
            ));
            let _ = this.update(cx, |this, cx| this.took(gone, cx));
        })
        .detach();

        let mut this = Self {
            net,
            stage,
            trace,
            focus: cx.focus_handle(),
            status: ConnStatus::Idle,
            state: None,
            selected: None,
            rows: Arc::new(Vec::new()),
            list: ListState::new(0, ListAlignment::Bottom, px(600.)),
            composer,
            form_name,
            form_address,
            form_invite,
            form_error: None,
            voice: VoiceStatus::default(),
            muted: false,
            deafened: false,
            gate: start.gate,
            want_share: false,
            levels: HashMap::new(),
            watching: None,
            picture: None,
            retired: Default::default(),
            notice: None,
            focused: false,
            play: None,
            focus_game: false,
            play_focus: cx.focus_handle(),
            play_count: 0,
            play_turn: None,
            tables: None,
            game_sound: true,
            _subscriptions: subscriptions,
        };
        if start.go {
            this.connect(cx);
        } else {
            let field = this.form_name.read(cx).focus_handle(cx);
            window.focus(&field);
        }
        this
    }

    fn send(&self, cmd: Cmd) {
        let _ = self.net.send(cmd);
    }

    fn trace(&self, line: impl FnOnce() -> String) {
        if self.trace {
            println!("TRACE {}", line());
        }
    }

    fn connect(&mut self, cx: &mut Context<Self>) {
        let address = self.form_address.read(cx).text().trim().to_owned();
        if address.is_empty() {
            self.form_error = Some("Which server? Give its address.".into());
            cx.notify();
            return;
        }
        // One field for both: what a server prints at its first start is
        // a claim, what a member hands out is an invite. A claim is longer.
        let code = self.form_invite.read(cx).text().trim().to_owned();
        let (invite, claim) = match code.strip_prefix("claim:") {
            Some(claim) => (None, Some(claim.to_owned())),
            None => (Some(code), None),
        };
        self.form_error = None;
        self.status = ConnStatus::Connecting;
        self.send(Cmd::Connect {
            address,
            name: self.form_name.read(cx).text(),
            invite,
            claim,
        });
        cx.notify();
    }

    fn say(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        if let Some(channel) = self.selected.clone() {
            self.send(Cmd::Say {
                channel,
                text: text.to_owned(),
            });
        }
    }

    // ----------------------------------------------------- from the net

    fn took(&mut self, update: Update, cx: &mut Context<Self>) {
        match update {
            Update::Status(status) => {
                if let ConnStatus::Failed(why) = &status {
                    self.form_error = Some(cut(why, 300).into());
                    self.state = None;
                }
                if status == ConnStatus::Idle {
                    self.state = None;
                    self.selected = None;
                }
                self.status = status;
            }
            Update::Online(ready) => {
                // The same server again after a lost connection: what was
                // read stays. Another one: from nothing.
                match &mut self.state {
                    Some(state) if state.server.id == ready.server.id => {
                        state.apply(&Frame::Ready(ready));
                    }
                    _ => self.state = Some(State::new(*ready)),
                }
                self.after_ready();
            }
            Update::Frame(frame) => self.frame(*frame),
            Update::Voice(voice) => {
                if !voice.connected {
                    self.levels.clear();
                }
                if voice.channel.is_none() {
                    self.want_share = false;
                    self.unwatch();
                }
                // A call that was made again knows nothing of what was
                // watched on the one before: ask again.
                if voice.connected
                    && !self.voice.connected
                    && let Some(user) = self.watching.clone()
                {
                    self.send(Cmd::Watch { user, on: true });
                }
                self.voice = voice;
            }
            Update::Levels(levels) => self.levels = levels.into_iter().collect(),
            Update::Notice(text) => {
                self.trace(|| format!("notice {text}"));
                self.notice = Some((cut(&text, 300).into(), Instant::now()));
            }
            Update::Game(started) => {
                let started = *started;
                self.trace(|| {
                    format!(
                        "game started pool table seat={}",
                        started.seat.map_or(-1, i64::from)
                    )
                });
                let kind = play::Kind::Table {
                    table: started.table,
                    seat: started.seat,
                    seats: started.seats,
                };
                let sounds = play::GameSounds::open(self.game_sound, self.deafened);
                self.open_game(Play::new(kind, started.handle, sounds), cx);
            }
            Update::GameOver { table, why } => {
                let ends = self
                    .play
                    .as_ref()
                    .is_some_and(|p| p.table() == Some(table.as_str()) && !p.over);
                if ends {
                    self.trace(|| format!("game ended {why}"));
                    if let Some(play) = &mut self.play {
                        play.end(&why);
                    }
                    self.rebuild();
                }
            }
        }
        cx.notify();
    }

    /// Says when the server starts or stops having tables; a game at one
    /// ends with them.
    fn tables_now(&mut self) {
        let Some(state) = &self.state else { return };
        let on = state.server.has("table");
        if self.tables == Some(on) {
            return;
        }
        self.tables = Some(on);
        self.trace(|| format!("tables {}", if on { "on" } else { "off" }));
        // Said in these words even if the table's end came first: it is
        // the reason.
        let at_table = self.play.as_ref().is_some_and(|p| p.table().is_some());
        if !on && at_table {
            self.trace(|| format!("game ended {}", crate::net::GAMES_OFF));
            if let Some(play) = &mut self.play {
                play.end(crate::net::GAMES_OFF);
            }
        }
        // Invitations say whether they can be taken up.
        self.rebuild();
    }

    fn after_ready(&mut self) {
        self.tables_now();
        let Some(state) = &self.state else { return };
        self.trace(|| {
            format!(
                "ready members={} channels={}",
                state.members.len(),
                state.channels.len()
            )
        });
        let still_there = self
            .selected
            .as_ref()
            .is_some_and(|id| state.channel(id).is_some());
        let first = state
            .channels_of(ChannelKind::Text)
            .next()
            .map(|c| c.id.clone());
        // Someone watched who is gone, or whose share ended.
        let watched_gone = self
            .watching
            .as_ref()
            .is_some_and(|user| !state.voice.get(user).is_some_and(|v| v.screen));
        if !still_there {
            self.selected = first;
        }
        if let Some(channel) = self.selected.clone() {
            self.select(channel);
        }
        if watched_gone {
            self.unwatch();
        }
    }

    fn frame(&mut self, frame: Frame) {
        let Some(state) = &mut self.state else { return };
        let changed = state.apply(&frame);
        match &frame {
            Frame::Message { m } if self.trace => {
                let channel = state.channel(&m.channel).map_or("?", |c| c.name.as_str());
                println!(
                    "TRACE message {channel} {} {} {}",
                    state.name_of(&m.author),
                    if m.verified { "signed" } else { "UNSIGNED" },
                    m.content.replace('\n', " ")
                );
            }
            Frame::VoiceState { state: v } if self.trace => {
                println!(
                    "TRACE voicestate {} in={} screen={} viewers={}",
                    state.name_of(&v.user),
                    v.channel.is_some(),
                    v.screen,
                    v.viewers.len()
                );
            }
            Frame::Error { code, message, .. } => {
                self.trace(|| format!("error {code} {message}"));
                self.notice = Some((cut(message, 300).into(), Instant::now()));
            }
            _ => {}
        }
        if let Frame::Message { m } = &frame
            && let Some(invitation) = m.meta.as_deref().and_then(play::Invitation::read)
            && let Some(state) = &self.state
        {
            self.trace(|| {
                format!(
                    "invitation {} from {} table={}",
                    invitation.name.to_lowercase(),
                    state.name_of(&m.author),
                    invitation.table
                )
            });
        }
        if matches!(frame, Frame::Server { .. }) {
            self.tables_now();
        }
        if changed.all {
            self.after_ready();
        } else if changed.messages && touches(&frame, self.selected.as_deref()) {
            self.rebuild();
        }
        if changed.voice
            && let (Some(user), Some(state)) = (&self.watching, &self.state)
            && !state.voice.get(user).is_some_and(|v| v.screen)
        {
            self.unwatch();
        }
    }

    // ------------------------------------------------------- messages

    fn select(&mut self, channel: String) {
        let loaded = self
            .state
            .as_ref()
            .and_then(|s| s.log(&channel))
            .is_some_and(|log| log.loaded);
        if !loaded {
            self.send(Cmd::History {
                channel: channel.clone(),
                before: None,
            });
        }
        let switched = self.selected.as_ref() != Some(&channel);
        self.selected = Some(channel);
        if switched {
            self.rows = Arc::new(Vec::new());
            self.list.reset(0);
        }
        self.rebuild();
    }

    /// Makes the rows of the selected channel anew and tells the list
    /// exactly which of them changed, so that whoever reads further up
    /// stays where they are.
    fn rebuild(&mut self) {
        let mut rows = Vec::new();
        if let (Some(state), Some(channel)) = (&self.state, &self.selected)
            && let Some(log) = state.log(channel)
        {
            // A log holds only so many messages; at that point asking
            // for older ones would only push them out again.
            if log.more_before
                && log.messages.len() < schatter_core::state::MAX_LOG
                && let Some(oldest) = log.messages.first()
            {
                rows.push(Row::Older { before: oldest.seq });
            }
            let tables = state.server.has("table");
            let at = self
                .play
                .as_ref()
                .filter(|p| !p.over)
                .and_then(|p| p.table())
                .map(str::to_owned);
            for m in &log.messages {
                // Only an invitation its author signed is one: the server
                // could otherwise invite in anyone's name.
                let game = m
                    .meta
                    .as_deref()
                    .filter(|_| m.verified)
                    .and_then(play::Invitation::read)
                    .map(|invitation| {
                        let note: Option<SharedString> = if !tables {
                            Some("Games are switched off on this server.".into())
                        } else if !invitation.playable() {
                            Some("This program does not have that game.".into())
                        } else if m.author == state.me.id {
                            Some("Your invitation.".into())
                        } else if at.as_deref() == Some(invitation.table.as_str()) {
                            Some("You are at this table.".into())
                        } else {
                            None
                        };
                        RowGame {
                            table: invitation.table,
                            channel: invitation.channel,
                            note,
                        }
                    });
                rows.push(Row::Message {
                    author: cut(&state.name_of(&m.author), 64).into(),
                    colour: colour_of(&m.author),
                    time: clock(m.ts).into(),
                    text: cut(&m.content, 8000).into(),
                    verified: m.verified,
                    edited: m.edit.is_some(),
                    game,
                });
            }
        }
        // What is on screen is read: the server keeps that for the other
        // devices of this person.
        if let (Some(state), Some(channel)) = (&self.state, &self.selected)
            && let Some(c) = state.channel(channel)
            && let Some(newest) = state.log(channel).and_then(|log| log.messages.last())
            && c.read_seq.is_none_or(|read| read < newest.seq)
        {
            self.send(Cmd::Read {
                channel: channel.clone(),
                seq: newest.seq,
            });
        }
        // What is the same at the start and at the end stays; what lies
        // between is replaced. A new message is a row more at the end, an
        // edit one row replaced, an older page rows put in at the top.
        let (old, new) = (&self.rows, &rows);
        let same_front = old
            .iter()
            .zip(new.iter())
            .take_while(|(a, b)| a == b)
            .count();
        let same_back = old[same_front..]
            .iter()
            .rev()
            .zip(new[same_front..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let (gone, come) = (
            same_front..old.len() - same_back,
            new.len() - same_back - same_front,
        );
        if !gone.is_empty() || come > 0 {
            self.list.splice(gone, come);
        }
        self.rows = Arc::new(rows);
    }

    // ---------------------------------------------------------- voice

    fn toggle_voice(&mut self, channel: Option<String>) {
        let Some(state) = &self.state else { return };
        let channel = channel.or_else(|| {
            state
                .channels_of(ChannelKind::Voice)
                .next()
                .map(|c| c.id.clone())
        });
        match (&self.voice.channel, channel) {
            (Some(current), Some(wanted)) if *current != wanted => {
                self.send(Cmd::JoinVoice { channel: wanted });
            }
            (Some(_), _) => self.send(Cmd::LeaveVoice),
            (None, Some(wanted)) => self.send(Cmd::JoinVoice { channel: wanted }),
            (None, None) => {}
        }
    }

    /// Goes to the voice channel after the one this client is in.
    fn next_voice(&mut self) {
        let Some(state) = &self.state else { return };
        let ids: Vec<&String> = state
            .channels_of(ChannelKind::Voice)
            .map(|c| &c.id)
            .collect();
        let at = ids
            .iter()
            .position(|id| Some(*id) == self.voice.channel.as_ref());
        let next = ids.get(at.map_or(0, |at| (at + 1) % ids.len().max(1)));
        if let Some(next) = next
            && Some(*next) != self.voice.channel.as_ref()
        {
            self.send(Cmd::JoinVoice {
                channel: (*next).clone(),
            });
        }
    }

    fn unwatch(&mut self) {
        if let Some(user) = self.watching.take() {
            self.send(Cmd::Watch { user, on: false });
        }
    }

    /// Watches `user`'s screen, or the first one shared in this channel;
    /// again, stops.
    fn toggle_watch(&mut self, user: Option<String>) {
        let (Some(state), Some(channel)) = (&self.state, &self.voice.channel) else {
            return;
        };
        let me = state.me.id.clone();
        let user = user.or_else(|| {
            state
                .voices_in(channel)
                .find(|v| v.screen && v.user != me)
                .map(|v| v.user.clone())
        });
        let same = self.watching.is_some() && self.watching == user;
        self.unwatch();
        if let Some(user) = user
            && !same
        {
            self.send(Cmd::Watch {
                user: user.clone(),
                on: true,
            });
            self.watching = Some(user);
        }
    }

    // ----------------------------------------------------------- games

    /// Starts a game of pool for two at this window, or ends the one there
    /// is.
    fn toggle_pool(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.play.is_some() {
            self.close_game(window, cx);
            return;
        }
        match Play::hot_seat(play::GameSounds::open(self.game_sound, self.deafened)) {
            Ok(play) => {
                self.trace(|| "game started pool hot-seat".into());
                self.open_game(play, cx);
                window.focus(&self.play_focus);
            }
            Err(why) => {
                self.notice = Some((cut(&why, 300).into(), Instant::now()));
            }
        }
    }

    /// Ends the game on screen; one at a table is left.
    fn close_game(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(play) = self.play.take() {
            if play.table().is_some() {
                self.send(Cmd::LeaveTable);
            }
            self.trace(|| "game closed".into());
            self.play_turn = None;
            let composer = self.composer.read(cx).focus_handle(cx);
            window.focus(&composer);
            self.rebuild();
        }
    }

    /// Shows `play` in the panel, in place of a game there was.
    fn open_game(&mut self, play: Play, cx: &mut Context<Self>) {
        if let Some(old) = self.play.replace(play)
            && old
                .table()
                .is_some_and(|t| Some(t) != self.play.as_ref().and_then(|p| p.table()))
        {
            self.send(Cmd::LeaveTable);
        }
        self.play_turn = None;
        self.play_count += 1;
        self.focus_game = true;
        let count = self.play_count;
        // The game draws on its own thread: look at it as often as the
        // screen is drawn, while it is there.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let go_on = this
                    .update(cx, |this, cx| this.look_at_game(count, cx))
                    .unwrap_or(false);
                if !go_on {
                    return;
                }
            }
        })
        .detach();
        self.rebuild();
    }

    /// Invites the channel on screen to a game of pool at a table, or
    /// closes the game there is.
    fn invite_pool(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.play.is_some() {
            self.close_game(window, cx);
            return;
        }
        let (Some(state), Some(channel)) = (&self.state, self.selected.clone()) else {
            return;
        };
        if !state.server.has("table") {
            self.notice = Some((
                "Games with others are switched off on this server.".into(),
                Instant::now(),
            ));
            return;
        }
        self.send(Cmd::Invite { channel });
    }

    /// Joins the game of `table`, from an invitation.
    fn join_game(&mut self, table: String, channel: String) {
        if self.play.as_ref().and_then(|p| p.table()) == Some(table.as_str()) {
            return;
        }
        self.trace(|| format!("game joining {table}"));
        self.send(Cmd::JoinTable { table, channel });
    }

    /// Joins the newest game in the channel on screen that can be joined.
    fn join_newest_game(&mut self) {
        let newest = self.rows.iter().rev().find_map(|row| match row {
            Row::Message {
                game: Some(game), ..
            } if game.note.is_none() => Some((game.table.clone(), game.channel.clone())),
            _ => None,
        });
        match newest {
            Some((table, channel)) => self.join_game(table, channel),
            None => {
                self.notice = Some(("No game to join in this channel.".into(), Instant::now()));
            }
        }
    }

    /// Takes the game's newest picture and events; false once the game is
    /// gone or replaced.
    fn look_at_game(&mut self, count: u64, cx: &mut Context<Self>) -> bool {
        if count != self.play_count {
            return false;
        }
        let Some(play) = &mut self.play else {
            return false;
        };
        let looked = play.look();
        let turn = play.picture.as_ref().map(|p| (p.seat, p.your_turn));
        let mut lines = Vec::new();
        for event in &looked.events {
            lines.push(match event {
                schatter_game::Event::Log { seat, text } => {
                    format!(
                        "game log seat={} {}",
                        seat.map_or(-1, i64::from),
                        cut(text, 256)
                    )
                }
                schatter_game::Event::Finished(text) => format!("game finished {}", cut(text, 256)),
                schatter_game::Event::Stopped(why) => format!("game stopped {}", cut(why, 256)),
                schatter_game::Event::Refused(why) => format!("game refused {}", cut(why, 256)),
                schatter_game::Event::Sound(sound) => format!(
                    "game sound {} {}{}",
                    sound.kind.name(),
                    sound.volume,
                    if play.sounds.on() { "" } else { " off" }
                ),
            });
        }
        if turn != self.play_turn {
            if let Some((Some(seat), true)) = turn {
                lines.push(format!("game turn seat={seat}"));
            }
            self.play_turn = turn;
        }
        for line in lines {
            self.trace(|| line);
        }
        if looked.changed {
            cx.notify();
        }
        true
    }

    fn next_channel(&mut self) {
        let Some(state) = &self.state else { return };
        let ids: Vec<&String> = state
            .channels_of(ChannelKind::Text)
            .map(|c| &c.id)
            .collect();
        let at = ids
            .iter()
            .position(|id| Some(*id) == self.selected.as_ref());
        if let Some(next) = ids.get(at.map_or(0, |at| (at + 1) % ids.len().max(1))) {
            self.select((*next).clone());
        }
    }
}

/// Whether a frame is about the channel on screen.
fn touches(frame: &Frame, selected: Option<&str>) -> bool {
    let channel = match frame {
        Frame::Message { m } => &m.channel,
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
fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

/// A colour for a person, the same wherever they appear.
fn colour_of(user: &str) -> Hsla {
    let n = user
        .bytes()
        .take(8)
        .fold(0u32, |n, b| n.wrapping_mul(31).wrapping_add(u32::from(b)));
    hsla((n % 360) as f32 / 360.0, 0.55, 0.68, 1.0)
}

/// Hours and minutes of a time in unix milliseconds (UTC).
fn clock(ms: i64) -> String {
    let minutes = ms.div_euclid(60_000);
    format!(
        "{:02}:{:02} UTC",
        minutes.div_euclid(60).rem_euclid(24),
        minutes.rem_euclid(60)
    )
}

impl Render for Client {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The watched screen: the newest picture, and the one it replaces
        // out of the atlas.
        if let Some(user) = &self.watching {
            let newest = self.stage.newest(user);
            let changed = match (&newest, &self.picture) {
                (Some((new, ..)), Some((old, ..))) => new.id != old.id,
                (None, None) => false,
                _ => true,
            };
            if changed && let Some((old, ..)) = std::mem::replace(&mut self.picture, newest) {
                self.retired.push_back((old, 0, Instant::now()));
            }
            // Pictures come without telling the window: look again soon.
            window.request_animation_frame();
        } else if let Some((old, ..)) = self.picture.take() {
            self.retired.push_back((old, 0, Instant::now()));
        }
        // A picture that was replaced is taken out of GPUI's atlas, or it
        // would stay there for good; but not at once. GPUI 0.2.2 panics
        // when a picture is removed before the frame that uploaded it has
        // reached the graphics card, which a frame that is drawn and not
        // presented leaves open. A few frames and a moment later it has.
        for (_, frames, _) in &mut self.retired {
            *frames = frames.saturating_add(1);
        }
        while self.retired.front().is_some_and(|(_, frames, since)| {
            *frames > 3 && since.elapsed() > Duration::from_millis(200)
        }) {
            if let Some((old, ..)) = self.retired.pop_front() {
                let _ = window.drop_image(old);
            }
        }
        if !self.retired.is_empty() {
            window.request_animation_frame();
        }
        if self
            .notice
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() > Duration::from_secs(6))
        {
            self.notice = None;
        }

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
                this.muted = !this.muted;
                this.send(Cmd::SetMuted(this.muted));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleDeafen, _, cx| {
                this.deafened = !this.deafened;
                this.send(Cmd::SetDeafened(this.deafened));
                if let Some(play) = &this.play {
                    play.sounds.set_deafened(this.deafened);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleGameSound, _, cx| {
                this.game_sound = !this.game_sound;
                if let Some(play) = &this.play {
                    play.sounds.set_on(this.game_sound);
                }
                let on = this.game_sound;
                this.trace(|| format!("game sounds {}", if on { "on" } else { "off" }));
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
            .on_action(cx.listener(|this, _: &ToggleShare, _, cx| {
                if this.voice.channel.is_some() {
                    this.want_share = !this.voice.sharing;
                    this.send(Cmd::Share(this.want_share));
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleWatch, _, cx| {
                this.toggle_watch(None);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NextField, window, cx| {
                // Tab goes through the fields of the form.
                if this.state.is_some() {
                    return;
                }
                let fields = [&this.form_name, &this.form_address, &this.form_invite];
                let at = fields
                    .iter()
                    .position(|f| f.read(cx).focus_handle(cx).is_focused(window));
                let next = fields[at.map_or(0, |at| (at + 1) % fields.len())];
                let handle = next.read(cx).focus_handle(cx);
                window.focus(&handle);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NextChannel, _, cx| {
                this.next_channel();
                cx.notify();
            }))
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
            .size_full()
            .flex()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .text_size(px(14.));

        if std::mem::take(&mut self.focus_game) && self.play.is_some() {
            window.focus(&self.play_focus);
        }
        if self.state.is_none() {
            self.focused = false;
            return root
                .child(self.form(cx))
                .children(self.game_panel(window, cx));
        }
        if !self.focused {
            self.focused = true;
            if self.play.is_none() {
                let composer = self.composer.read(cx).focus_handle(cx);
                window.focus(&composer);
            }
        }
        root.child(self.sidebar(cx))
            .child(self.middle(window, cx))
            .children(self.stage_panel())
            .children(self.game_panel(window, cx))
    }
}

fn boxed(input: &Entity<TextInput>) -> impl IntoElement {
    // A click anywhere in the box is a click into the field.
    let field = input.clone();
    div()
        .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
            let handle = field.read(cx).focus_handle(cx);
            window.focus(&handle);
        })
        .w_full()
        .h(px(36.))
        .px_3()
        .flex()
        .items_center()
        .rounded_md()
        .bg(rgb(0x101114))
        .border_1()
        .border_color(rgb(LINE))
        .overflow_hidden()
        .child(input.clone())
}

fn button(id: &'static str, label: impl Into<SharedString>, on: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .px_3()
        .py_1()
        .rounded_md()
        .cursor_pointer()
        .bg(if on { rgb(0x3a3f4b) } else { rgb(0x23262d) })
        .hover(|s| s.bg(rgb(0x444a58)))
        .child(label.into())
}

impl Client {
    fn set_gate(&mut self, gate: schatter_gate::Settings) {
        let gate = schatter_gate::Settings::unpack(gate.pack());
        if gate != self.gate {
            self.gate = gate;
            self.send(Cmd::SetGate(gate));
        }
    }

    /// When the microphone is sent, how sensitive the gate is, and whether
    /// noise is taken out.
    fn gate_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        use schatter_gate::{MAX_SENSITIVITY, Mode, Settings};
        let gate = self.gate;
        let voice = gate.mode == Mode::Voice;
        let small = |id: &'static str, label: &'static str| {
            button(id, label, false).px_2().text_size(px(12.))
        };
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .text_size(px(12.))
            .child(
                button(
                    "gate",
                    if voice {
                        "Sends when I speak"
                    } else {
                        "Sends always"
                    },
                    false,
                )
                .text_size(px(12.))
                .on_click(cx.listener(|_, _: &ClickEvent, window, cx| {
                    window.dispatch_action(Box::new(ToggleGate), cx)
                })),
            );
        if voice {
            let sensitivity = gate.sensitivity;
            row = row
                .child(small("less-sensitive", "−").on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| {
                        let sensitivity = sensitivity.saturating_sub(1);
                        this.set_gate(Settings {
                            sensitivity,
                            ..this.gate
                        });
                        cx.notify();
                    },
                )))
                .child(div().text_color(rgb(DIM)).child(SharedString::from(format!(
                    "sensitivity {sensitivity} of {MAX_SENSITIVITY}"
                ))))
                .child(small("more-sensitive", "+").on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| {
                        let sensitivity = (sensitivity + 1).min(MAX_SENSITIVITY);
                        this.set_gate(Settings {
                            sensitivity,
                            ..this.gate
                        });
                        cx.notify();
                    },
                )));
        }
        row.child(
            button(
                "clean",
                if gate.clean {
                    "Noise filter on"
                } else {
                    "Noise filter off"
                },
                gate.clean,
            )
            .text_size(px(12.))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.set_gate(Settings {
                    clean: !this.gate.clean,
                    ..this.gate
                });
                cx.notify();
            })),
        )
    }

    fn form(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.status == ConnStatus::Connecting;
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(420.))
                    .p_6()
                    .rounded_lg()
                    .bg(rgb(PANEL))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .child("Schatter"),
                    )
                    .child(
                        div()
                            .text_color(rgb(DIM))
                            .child("Which server, and who are you there?"),
                    )
                    .child(boxed(&self.form_name))
                    .child(boxed(&self.form_address))
                    .child(boxed(&self.form_invite))
                    .children(
                        self.form_error
                            .clone()
                            .map(|why| div().text_color(rgb(DANGER)).child(why)),
                    )
                    .child(
                        button(
                            "connect",
                            if busy { "Connecting…" } else { "Connect" },
                            false,
                        )
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.connect(cx))),
                    ),
            )
    }

    fn sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(state) = &self.state else {
            return div().into_any_element();
        };
        let tables = state.server.has("table");
        let mut column = div()
            .id("sidebar")
            .w(px(240.))
            .flex_none()
            .h_full()
            .bg(rgb(PANEL))
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .overflow_y_scroll()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .font_weight(gpui::FontWeight::BOLD)
                    .child(SharedString::from(cut(&state.server.name, 64))),
            );
        if self.status == ConnStatus::Reconnecting {
            column = column.child(
                div()
                    .px_3()
                    .text_color(rgb(DANGER))
                    .child("Connection lost. Trying again…"),
            );
        }
        // More than a server may have; a server that lists more gets the
        // rest left out, not a window that stands still drawing them.
        for channel in state.channels_of(ChannelKind::Text).take(600) {
            let id = channel.id.clone();
            let active = self.selected.as_ref() == Some(&id);
            column = column.child(
                div()
                    .id(SharedString::from(format!("text-{id}")))
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .when(active, |d| d.bg(rgb(0x2f333d)))
                    .hover(|s| s.bg(rgb(0x2a2d35)))
                    .child(SharedString::from(format!("# {}", cut(&channel.name, 64))))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.select(id.clone());
                        cx.notify();
                    })),
            );
        }
        for channel in state.channels_of(ChannelKind::Voice).take(200) {
            let id = channel.id.clone();
            let here = self.voice.channel.as_ref() == Some(&id);
            column = column.child(
                div()
                    .id(SharedString::from(format!("voice-{id}")))
                    .mt_3()
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .text_color(if here { rgb(ACCENT) } else { rgb(DIM) })
                    .hover(|s| s.bg(rgb(0x2a2d35)))
                    .child(SharedString::from(format!("🔊 {}", cut(&channel.name, 64))))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.toggle_voice(Some(id.clone()));
                        cx.notify();
                    })),
            );
            for voice in state.voices_in(&channel.id).take(100) {
                let user = voice.user.clone();
                let me = user == state.me.id;
                let speaking = self.levels.get(&user).copied().unwrap_or(0.0) > 0.02;
                let mut line = div()
                    .px_3()
                    .pl_6()
                    .py_0p5()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(div().size(px(9.)).rounded_full().bg(
                        if voice.muted || voice.gagged || voice.listen_only {
                            rgb(DANGER)
                        } else if speaking {
                            rgb(ACCENT)
                        } else {
                            rgb(0x4a4f5c)
                        },
                    ))
                    .child(SharedString::from(cut(&state.name_of(&user), 64)));
                if voice.screen && !me && here {
                    let watching = self.watching.as_ref() == Some(&user);
                    line = line.child(
                        button(
                            "",
                            if watching {
                                "stop watching"
                            } else {
                                "watch screen"
                            },
                            watching,
                        )
                        .id(SharedString::from(format!("watch-{user}")))
                        .text_size(px(12.))
                        .on_click(cx.listener(
                            move |this, _: &ClickEvent, _, cx| {
                                this.toggle_watch(Some(user.clone()));
                                cx.notify();
                            },
                        )),
                    );
                } else if voice.screen {
                    // Who watches is no secret, least of all from whoever
                    // is being watched.
                    let label = match voice.viewers.len() {
                        0 => "sharing".to_owned(),
                        n => format!("sharing · {n} watching"),
                    };
                    line = line.child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(DIM))
                            .child(SharedString::from(label)),
                    );
                }
                column = column.child(line);
            }
        }
        if self.voice.channel.is_some() {
            let sharing = self.voice.sharing;
            let mut bar = div()
                .mt_4()
                .p_2()
                .rounded_md()
                .bg(rgb(0x101114))
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_color(if self.voice.connected {
                            rgb(ACCENT)
                        } else {
                            rgb(DIM)
                        })
                        .child(if self.voice.connected {
                            "In voice"
                        } else {
                            "Connecting voice…"
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .child(
                            button(
                                "mute",
                                if self.muted { "Unmute" } else { "Mute" },
                                self.muted,
                            )
                            .on_click(cx.listener(
                                |_, _: &ClickEvent, window, cx| {
                                    window.dispatch_action(Box::new(ToggleMute), cx)
                                },
                            )),
                        )
                        .child(
                            button(
                                "deafen",
                                if self.deafened { "Undeafen" } else { "Deafen" },
                                self.deafened,
                            )
                            .on_click(cx.listener(
                                |_, _: &ClickEvent, window, cx| {
                                    window.dispatch_action(Box::new(ToggleDeafen), cx)
                                },
                            )),
                        )
                        .child(
                            button(
                                "share",
                                if sharing {
                                    "Stop sharing"
                                } else {
                                    "Share screen"
                                },
                                sharing,
                            )
                            .on_click(cx.listener(
                                |_, _: &ClickEvent, window, cx| {
                                    window.dispatch_action(Box::new(ToggleShare), cx)
                                },
                            )),
                        )
                        .child(button("leave", "Leave", false).on_click(cx.listener(
                            |this, _: &ClickEvent, _, cx| {
                                this.send(Cmd::LeaveVoice);
                                cx.notify();
                            },
                        ))),
                )
                .child(self.gate_bar(cx));
            for missing in [&self.voice.no_input, &self.voice.no_output]
                .into_iter()
                .flatten()
            {
                bar = bar.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(DIM))
                        .child(SharedString::from(missing.clone())),
                );
            }
            column = column.child(bar);
        }
        let playing = self.play.is_some();
        column = column.child(div().flex_1());
        column = if playing {
            column.child(
                button("pool", "Close the game", true)
                    .text_size(px(12.))
                    .on_click(cx.listener(|_, _: &ClickEvent, window, cx| {
                        window.dispatch_action(Box::new(TogglePool), cx)
                    })),
            )
        } else {
            column
                .child(if tables {
                    button("invite-pool", "Invite this channel to pool", false)
                        .text_size(px(12.))
                        .on_click(cx.listener(|_, _: &ClickEvent, window, cx| {
                            window.dispatch_action(Box::new(InvitePool), cx)
                        }))
                        .into_any_element()
                } else {
                    // Said, not hidden: someone who was invited elsewhere
                    // should learn why there is no way to play here.
                    div()
                        .px_3()
                        .text_size(px(12.))
                        .text_color(rgb(DIM))
                        .child("Games with others are switched off on this server.")
                        .into_any_element()
                })
                .child(
                    button("pool", "Play pool (two at this window)", false)
                        .text_size(px(12.))
                        .on_click(cx.listener(|_, _: &ClickEvent, window, cx| {
                            window.dispatch_action(Box::new(TogglePool), cx)
                        })),
                )
        };
        column
            .child(
                button("forget", "Use another server", false)
                    .text_size(px(12.))
                    .text_color(rgb(DIM))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.send(Cmd::Forget);
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    fn middle(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self
            .state
            .as_ref()
            .zip(self.selected.as_ref())
            .and_then(|(state, id)| state.channel(id))
            .map(|c| {
                (
                    format!("# {}", cut(&c.name, 64)),
                    cut(&c.topic, 300),
                    c.can("send"),
                )
            });
        let (name, topic, can_send) = title.unwrap_or_else(|| ("".into(), String::new(), false));
        let rows = self.rows.clone();
        let this = cx.entity().downgrade();
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(44.))
                    .flex_none()
                    .px_4()
                    .flex()
                    .items_center()
                    .gap_3()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(SharedString::from(name)),
                    )
                    .child(div().text_color(rgb(DIM)).child(SharedString::from(topic))),
            )
            .child(
                list(self.list.clone(), move |ix, _window, _cx| {
                    match rows.get(ix) {
                        Some(Row::Older { before }) => {
                            let (this, before) = (this.clone(), *before);
                            div()
                                .w_full()
                                .py_2()
                                .flex()
                                .justify_center()
                                .child(button("older", "Older messages", false).on_click(
                                    move |_, _, cx| {
                                        let _ = this.update(cx, |this, _| {
                                            if let Some(channel) = this.selected.clone() {
                                                this.send(Cmd::History {
                                                    channel,
                                                    before: Some(before),
                                                });
                                            }
                                        });
                                    },
                                ))
                                .into_any_element()
                        }
                        Some(row) => message(row, this.clone()).into_any_element(),
                        None => div().into_any_element(),
                    }
                })
                .flex_1()
                .w_full(),
            )
            .children(
                self.notice
                    .clone()
                    .map(|(text, _)| div().px_4().py_1().text_color(rgb(DANGER)).child(text)),
            )
            .child(div().p_3().flex_none().child(if can_send {
                boxed(&self.composer).into_any_element()
            } else {
                div()
                    .text_color(rgb(DIM))
                    .child("You cannot write here.")
                    .into_any_element()
            }))
    }

    fn stage_panel(&mut self) -> Option<impl IntoElement> {
        let user = self.watching.as_ref()?;
        let name = self
            .state
            .as_ref()
            .map(|s| s.name_of(user))
            .unwrap_or_default();
        const WIDTH: f32 = 640.0;
        Some(
            div()
                .w(px(WIDTH + 24.))
                .flex_none()
                .h_full()
                .bg(rgb(0x121317))
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_color(rgb(DIM))
                        .child(SharedString::from(format!("{name}'s screen"))),
                )
                .child(match &self.picture {
                    Some((picture, w, h)) => {
                        let height = WIDTH * (*h as f32) / (*w as f32).max(1.0);
                        img(ImageSource::Render(picture.clone()))
                            .w(px(WIDTH))
                            .h(px(height))
                            .into_any_element()
                    }
                    None => div()
                        .w(px(WIDTH))
                        .h(px(360.))
                        .bg(rgb(0x0b0c0f))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(rgb(DIM))
                        .child("Waiting for the picture…")
                        .into_any_element(),
                }),
        )
    }
}

impl Client {
    /// The game being played, drawn from its newest picture.
    fn game_panel(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let play = self.play.as_ref()?;
        let picture = play.picture.clone();
        let area = play.area.clone();
        let (view_w, view_h) = picture.as_ref().map_or((1200, 720), |p| p.view);
        let aspect = view_h.max(1) as f32 / view_w.max(1) as f32;
        // As large as the window allows, leaving the rest of it room: the
        // sidebar and a column to read the channel in (or the form), a
        // screen being watched, and the lines above and below the game.
        let viewport = window.viewport_size();
        let mut others = if self.state.is_some() { 620.0 } else { 420.0 };
        if self.watching.is_some() {
            others += 664.0;
        }
        let by_width = f32::from(viewport.width) - others - 24.0;
        let by_height = (f32::from(viewport.height) - 110.0) / aspect;
        let width = by_width.min(by_height).clamp(480.0, 1440.0);
        let height = width * aspect;
        let aim = "aim with the pointer, then press and pull back; or ← → to aim, ↑ ↓ or the wheel for power, space to shoot.";
        let name = |user: &str| {
            self.state
                .as_ref()
                .map_or_else(String::new, |s| cut(&s.name_of(user), 32))
        };
        let (title, status) = match &play.kind {
            play::Kind::HotSeat => (
                "Pool: two players at this window".to_owned(),
                match (&play.status, &picture) {
                    (Some(status), _) => status.clone(),
                    (None, Some(p)) if p.your_turn => {
                        format!("Player {} to shoot: {aim}", p.seat.map_or(0, |s| s + 1))
                    }
                    (None, Some(_)) => "The balls are rolling…".into(),
                    (None, None) => "Starting the game…".into(),
                },
            ),
            play::Kind::Table { seat, seats, .. } => {
                let others: Vec<String> = seats
                    .iter()
                    .enumerate()
                    .filter(|(at, _)| Some(*at as u32) != *seat)
                    .map(|(_, user)| name(user))
                    .collect();
                let title = match seat {
                    Some(_) => format!("Pool with {}", others.join(", ")),
                    None => format!("Watching pool: {}", others.join(" and ")),
                };
                let status = match (&play.status, &picture) {
                    (Some(status), _) => status.clone(),
                    (None, Some(p)) if p.your_turn => format!("Your shot: {aim}"),
                    (None, Some(_)) => "Waiting for the other player…".into(),
                    (None, None) => "Starting the game…".into(),
                };
                (title, status)
            }
        };
        let pointer = |kind: i32| {
            move |this: &mut Self, x: f32, y: f32| {
                if let Some(play) = &this.play {
                    play.input(kind, x, y, 0);
                }
            }
        };
        let (moved, pressed, released) = (
            pointer(schatter_game::input::MOVE),
            pointer(schatter_game::input::DOWN),
            pointer(schatter_game::input::UP),
        );
        Some(
            div()
                .id("game")
                .track_focus(&self.play_focus)
                .key_context("Game")
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    let m = &event.keystroke.modifiers;
                    if m.control || m.alt || m.platform {
                        return;
                    }
                    if let (Some(code), Some(play)) =
                        (play::key_code(&event.keystroke.key), &this.play)
                    {
                        play.key(code);
                        cx.stop_propagation();
                    }
                }))
                .w(px(width + 24.))
                .flex_none()
                .h_full()
                .bg(rgb(0x121317))
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .text_color(rgb(DIM))
                                .child(SharedString::from(title)),
                        )
                        .child(
                            button(
                                "game-sound",
                                if self.game_sound {
                                    "Sound on"
                                } else {
                                    "Sound off"
                                },
                                !self.game_sound,
                            )
                            .text_size(px(12.))
                            .on_click(cx.listener(
                                |_, _: &ClickEvent, window, cx| {
                                    window.dispatch_action(Box::new(ToggleGameSound), cx)
                                },
                            )),
                        )
                        .child(
                            button("close-game", "Close", false)
                                .text_size(px(12.))
                                .on_click(cx.listener(|_, _: &ClickEvent, window, cx| {
                                    window.dispatch_action(Box::new(TogglePool), cx)
                                })),
                        ),
                )
                .child(
                    div()
                        .id("game-table")
                        .w(px(width))
                        .h(px(height))
                        .flex_none()
                        .cursor_crosshair()
                        .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, _| {
                            moved(this, e.position.x.into(), e.position.y.into());
                        }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, e: &MouseDownEvent, window, _| {
                                window.focus(&this.play_focus);
                                pressed(this, e.position.x.into(), e.position.y.into());
                            }),
                        )
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(move |this, e: &MouseUpEvent, _, _| {
                                released(this, e.position.x.into(), e.position.y.into());
                            }),
                        )
                        .on_scroll_wheel(cx.listener(|this, e: &ScrollWheelEvent, _, _| {
                            if let Some(play) = &this.play {
                                play.wheel(e.delta);
                            }
                        }))
                        .child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, (), window, cx| {
                                    if let Some(picture) = &picture {
                                        play::paint(picture, bounds, &area, window, cx);
                                    }
                                },
                            )
                            .size_full(),
                        ),
                )
                .child(
                    div()
                        .text_color(if play.over { rgb(ACCENT) } else { rgb(TEXT) })
                        .child(SharedString::from(status)),
                ),
        )
    }
}

fn message(row: &Row, this: gpui::WeakEntity<Client>) -> impl IntoElement {
    let Row::Message {
        author,
        colour,
        time,
        text,
        verified,
        edited,
        game,
    } = row
    else {
        return div();
    };
    let game = game.as_ref().map(|game| match &game.note {
        Some(note) => div()
            .text_size(px(12.))
            .text_color(rgb(DIM))
            .child(note.clone())
            .into_any_element(),
        None => {
            let (table, channel) = (game.table.clone(), game.channel.clone());
            div()
                .flex()
                .child(
                    button("join-game", "Join the game", false)
                        .id(SharedString::from(format!("join-{table}")))
                        .text_size(px(12.))
                        .on_click(move |_, _, cx| {
                            let (table, channel) = (table.clone(), channel.clone());
                            let _ = this.update(cx, |this, cx| {
                                this.join_game(table, channel);
                                cx.notify();
                            });
                        }),
                )
                .into_any_element()
        }
    });
    div()
        .w_full()
        .px_4()
        .py_1p5()
        .flex()
        .gap_3()
        .child(div().size(px(36.)).flex_none().rounded_full().bg(*colour))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .items_baseline()
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(*colour)
                                .child(author.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(DIM))
                                .child(time.clone()),
                        )
                        .when(*edited, |d| {
                            d.child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(DIM))
                                    .child("edited"),
                            )
                        })
                        // The server can pass on anything; only the
                        // author's signature says they wrote it.
                        .when(!*verified, |d| {
                            d.child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(DANGER))
                                    .child("not signed by its author"),
                            )
                        }),
                )
                .child(text.clone())
                .children(game),
        )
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
        KeyBinding::new("ctrl-shift-s", ToggleShare, None),
        KeyBinding::new("ctrl-shift-w", ToggleWatch, None),
        KeyBinding::new("ctrl-tab", NextChannel, None),
        KeyBinding::new("ctrl-shift-p", TogglePool, None),
        KeyBinding::new("ctrl-shift-o", InvitePool, None),
        KeyBinding::new("ctrl-shift-g", JoinGame, None),
        KeyBinding::new("ctrl-shift-k", ToggleGameSound, None),
        KeyBinding::new("tab", NextField, None),
        KeyBinding::new("ctrl-q", Quit, None),
    ]);
}
