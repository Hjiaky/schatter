//! What is handed to Kotlin, held to what a phone can take in.
//!
//! The core holds a server to bounds made for a computer: 128 MB of
//! members, 32 MB of one log. Kotlin gets a text for each update, reads it
//! whole and has a few hundred megabytes for everything, and what it runs
//! out of ends the app. So what an update holds is cut here, far above what
//! an honest server fills, and a number is never larger than the type
//! Kotlin reads it into (`Wire.kt`): one that is would cost the whole
//! update. Lists that are drawn by an id hold each id once.

use std::collections::{BTreeMap, HashSet};
use std::hash::Hash;
use std::io;

use schatter_core::State;
use schatter_core::state::Changed;
use schatter_core::wire::{
    CaseCounts, Frame, Limits, Message, Ready, ServerInfo, Soundboard, Storage,
};
use serde::Serialize;
use serde_json::ser::{CompactFormatter, Formatter};

use crate::engine::{Update, View};

/// The longest update, in bytes of JSON. One that is longer still is not
/// passed on.
pub const MAX_UPDATE: usize = 8 * 1024 * 1024;
/// Bytes of updates that may wait for Kotlin, whatever their number.
pub const WAITING: usize = 16 * 1024 * 1024;
/// Bytes of the messages of one log in an update. A full log of an honest
/// server (2000 messages) is one to two megabytes.
pub const LOG: usize = 4 * 1024 * 1024;

const MEMBERS: usize = 3 * 1024 * 1024;
pub(crate) const LIST: usize = 1024 * 1024;
const SHORT: usize = 256 * 1024;
/// Of all encrypted channels, with who is in each: a hundred full ones.
pub(crate) const ENCRYPTED: usize = MEMBERS;
pub(crate) const DEVICES: usize = SHORT;
/// Entries of a list that comes with a login: as `wire::MAX_LISTING`.
const ENTRIES: usize = 4096;
/// The largest number Kotlin's `Int` holds.
const INT: u32 = i32::MAX as u32;

/// Writes JSON whose numbers fit Kotlin's `Long`.
struct Phone;

impl Formatter for Phone {
    fn write_u64<W: ?Sized + io::Write>(&mut self, to: &mut W, value: u64) -> io::Result<()> {
        CompactFormatter.write_u64(to, value.min(i64::MAX as u64))
    }
}

/// An update as Kotlin reads it; `None` for one it could not take.
pub(crate) fn write(update: &Update) -> Option<String> {
    let mut out = Vec::new();
    let mut json = serde_json::Serializer::with_formatter(&mut out, Phone);
    if let Err(e) = update.serialize(&mut json) {
        log::error!("an update cannot be written: {e}");
        return None;
    }
    if out.len() > MAX_UPDATE {
        log::warn!("an update of {} bytes is not passed on", out.len());
        return None;
    }
    String::from_utf8(out).ok()
}

/// Counts what is written and keeps none of it.
struct Count(usize);

impl io::Write for Count {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Bytes of JSON, with the comma after it.
pub(crate) fn size<T: Serialize>(value: &T) -> usize {
    let mut count = Count(1);
    match serde_json::to_writer(&mut count, value) {
        Ok(()) => count.0,
        Err(_) => usize::MAX,
    }
}

/// Those of `items` that have room in `most` bytes, the first ones first.
pub(crate) fn fit<T: Serialize>(items: impl IntoIterator<Item = T>, most: usize) -> Vec<T> {
    let mut left = most;
    items
        .into_iter()
        .filter(|item| {
            let bytes = size(item);
            let fits = bytes <= left;
            if fits {
                left -= bytes;
            }
            fits
        })
        .collect()
}

/// Each once, the first time it is there.
fn once<T, K: Eq + Hash>(items: &mut Vec<T>, key: impl Fn(&T) -> K) {
    let mut seen = HashSet::new();
    items.retain(|item| seen.insert(key(item)));
}

/// What changed of a server, as Kotlin is told it.
/// `mentions`: how many messages wait in conversations.
pub(crate) fn view(state: &State, dirty: Changed, mentions: &BTreeMap<String, u32>) -> View {
    let all = dirty.all;
    let members = all || dirty.members;
    let channels = all || dirty.channels;
    View {
        me: members.then(|| state.me.clone()),
        info: (all || dirty.server).then(|| info(&state.server)),
        channels: channels.then(|| {
            let mut list = fit(state.channels.iter().cloned(), LIST);
            for channel in &mut list {
                channel.mentions = channel.mentions.min(INT);
            }
            list
        }),
        dms: channels.then(|| fit(state.dms.iter().cloned(), LIST)),
        sealed: (channels || members).then(|| {
            let sealed = |id: &&str| state.seals(id) == Some(true);
            let ids = state.dms.iter().map(|d| d.channel.as_str());
            fit(ids.filter(sealed).map(str::to_owned), LIST)
        }),
        dm_mentions: channels.then(|| {
            let counts = mentions.iter().map(|(id, n)| (id.clone(), (*n).min(INT)));
            fit(counts, SHORT).into_iter().collect()
        }),
        groups: all.then(|| {
            let mut list = state.groups.clone();
            once(&mut list, |g| g.id.clone());
            fit(list, SHORT)
        }),
        // Of more than there is room for, those who are there now.
        members: members.then(|| {
            let (on, off): (Vec<_>, Vec<_>) = state.members.values().partition(|m| m.online);
            fit(on.into_iter().chain(off).cloned(), MEMBERS)
        }),
        former: members.then(|| {
            fit(
                state
                    .former_names()
                    .map(|(id, name)| (id.to_owned(), name.to_owned())),
                LIST,
            )
            .into_iter()
            .collect()
        }),
        encrypted: None,
        voice: (all || dirty.voice).then(|| fit(state.voice.values().cloned(), SHORT * 2)),
    }
}

/// How a server describes itself, without the packages of the desktop
/// apps, which are nothing to a phone.
fn info(server: &ServerInfo) -> ServerInfo {
    ServerInfo {
        limits: limits(server.limits),
        desktop: None,
        native: None,
        ..server.clone()
    }
}

/// `upload` and `eph_files` are a `Long` in Kotlin, the rest an `Int`.
fn limits(l: Limits) -> Limits {
    let long = |n: usize| n.min(INT as usize);
    Limits {
        content: long(l.content),
        meta: long(l.meta),
        name: long(l.name),
        channel_name: long(l.channel_name),
        server_name: long(l.server_name),
        reason: long(l.reason),
        avatar: long(l.avatar),
        avatar_side: l.avatar_side.min(INT),
        upload: l.upload,
        upload_chunk: long(l.upload_chunk),
        files_per_msg: long(l.files_per_msg),
        screen_mbit: l.screen_mbit.min(INT),
        camera_kbit: l.camera_kbit.min(INT),
        watched: l.watched.min(INT as usize),
        eph_files: l.eph_files,
        eph_piece: long(l.eph_piece),
        card: long(l.card),
        card_width: l.card_width.min(INT),
        card_height: l.card_height.min(INT),
        cases: l.cases.min(INT),
        items: long(l.items),
        case_minutes: l.case_minutes.min(INT),
        cases_daily: l.cases_daily.min(INT),
        case_gift: l.case_gift.min(INT),
        case_craft: long(l.case_craft),
        commands: long(l.commands),
        command: long(l.command),
    }
}

/// What comes with a login beside the state.
pub(crate) struct Login {
    pub prefs: BTreeMap<String, String>,
    pub blocked: Vec<String>,
    pub soundboard: Soundboard,
    pub storage: Option<Storage>,
    pub cases: Option<schatter_core::wire::CaseState>,
}

pub(crate) fn login(ready: &Ready) -> Login {
    let mut blocked: Vec<String> = ready.blocked.iter().take(ENTRIES).cloned().collect();
    once(&mut blocked, String::clone);
    let mut soundboard = ready.soundboard.clone();
    once(&mut soundboard.sounds, |s| s.id.clone());
    soundboard.sounds = fit(soundboard.sounds, LIST);
    let slots = &mut soundboard.slots;
    for n in [&mut slots.member, &mut slots.moderator, &mut slots.admin] {
        *n = (*n).min(INT);
    }
    let mut cases = ready.cases.clone();
    if let Some(cases) = &mut cases {
        cases.n = cases.n.min(INT);
        cases.today = cases.today.min(INT);
    }
    Login {
        prefs: fit(ready.prefs.clone(), LIST).into_iter().collect(),
        blocked: fit(blocked, LIST),
        soundboard,
        storage: ready.storage,
        cases,
    }
}

fn counts(cases: &mut CaseCounts) {
    cases.n = cases.n.min(INT);
    cases.today = cases.today.min(INT);
}

/// A frame that is passed on as it is, but for this.
pub(crate) fn frame(frame: &mut Frame) {
    match frame {
        Frame::Files { entries, .. } => once(entries, |e| e.id.clone()),
        Frame::Bans { bans } => once(bans, |b| b.user.clone()),
        Frame::Audit { entries, .. } => once(entries, |e| e.id.clone()),
        Frame::Members { members } => once(members, |m| m.id.clone()),
        Frame::Messages { messages, .. } => {
            once(messages, |m| m.id.clone());
            for m in messages {
                *m = message(m);
            }
        }
        Frame::Reactions { items, .. } => once(items, |r| (r.user.clone(), r.emoji.clone())),
        Frame::DmSettings { blocked, .. } => once(blocked, String::clone),
        Frame::Invites { invites } => {
            once(invites, |i| i.code.clone());
            for invite in invites {
                invite.uses = invite.uses.min(INT);
                invite.max_uses = invite.max_uses.map(|n| n.min(INT));
            }
        }
        Frame::Cases { cases, gained, .. } => {
            counts(cases);
            *gained = gained.map(|n| n.min(INT));
        }
        Frame::Eph { e } => e.ttl = e.ttl.min(INT),
        _ => {}
    }
}

/// A message as Kotlin reads it.
pub(crate) fn message(m: &Message) -> Message {
    let mut m = m.clone();
    once(&mut m.files, |f| f.id.clone());
    for reaction in &mut m.reactions {
        reaction.n = reaction.n.min(INT);
    }
    m
}
