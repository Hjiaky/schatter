//! Whose turn it is in encrypted channels: to come into a group by oneself,
//! and to take somebody out of it (docs/design/channel-encryption.md, §4.4
//! and §4.5). In memory: after a restart everyone asks again, and who is to
//! go is worked out from the database ([`crate::db::Db::mls_due`]).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use schatter_mls::At;
use schatter_mls::wire::{Frame, Head, State};

use crate::app::App;
use crate::proto::ServerMsg;

/// How often turns are looked at.
pub const TICK: Duration = Duration::from_secs(1);
/// How long the first in the line has before it is the next one's turn.
const TURN: Duration = Duration::from_secs(5);
/// How long a device has that was asked to take somebody out.
const ASKED: Duration = Duration::from_secs(10);
/// Devices that wait to come into one group.
const MAX_LINE: usize = 1000;
/// Commits somebody could not take, remembered so that the keepers are told
/// once of each.
const MAX_BAD: usize = 1000;

#[derive(Default)]
struct Room {
    line: VecDeque<String>,
    turn: Option<(String, Instant)>,
    /// Whether somebody may still be to be taken out.
    due: bool,
    asked: Option<(String, Instant)>,
    bad: HashSet<(At, String)>,
}

#[derive(Default)]
pub struct Rooms(Mutex<HashMap<String, Room>>);

impl Rooms {
    fn all(&self) -> MutexGuard<'_, HashMap<String, Room>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `device` waits to come into the group of `channel`.
    pub fn wait(&self, channel: &str, device: &str) {
        let mut all = self.all();
        let line = &mut all.entry(channel.to_owned()).or_default().line;
        if line.len() < MAX_LINE && !line.iter().any(|d| d == device) {
            line.push_back(device.to_owned());
        }
    }

    /// `device` made a commit: if it was its turn, or it was asked, it is
    /// the next one's.
    pub fn did(&self, channel: &str, device: &str) {
        if let Some(room) = self.all().get_mut(channel) {
            for turn in [&mut room.turn, &mut room.asked] {
                turn.take_if(|(d, _)| d == device);
            }
        }
    }

    /// Whether it is new that `device` cannot take the commit made out of `of`.
    pub fn bad(&self, channel: &str, of: At, device: &str) -> bool {
        let mut all = self.all();
        let bad = &mut all.entry(channel.to_owned()).or_default().bad;
        if bad.len() >= MAX_BAD {
            bad.clear();
        }
        bad.insert((of, device.to_owned()))
    }

    /// The channel is gone, or its group is another one.
    pub fn forget(&self, channel: &str) {
        self.all().remove(channel);
    }
}

impl App {
    /// To the connections of the device `key` of `user`.
    pub fn send_to_device(&self, user: &str, key: &str, frame: Frame) {
        let here = self.devices_here();
        let of = here.iter().filter(|(_, u, d)| u == user && d == key);
        self.send_to_sessions(of.map(|(id, _, _)| id), &ServerMsg::Mls(frame));
    }

    /// Where the group of `channel` stands, for `device`.
    pub fn mls_head(&self, channel: &str, device: &str) -> anyhow::Result<Option<Head>> {
        let Some((at, mark)) = self.db.mls_at(channel)? else {
            return Ok(None);
        };
        Ok(Some(Head {
            channel: channel.to_owned(),
            generation: at.generation,
            epoch: at.epoch,
            mark,
            welcome: self.db.mls_waits(channel, device)?.is_some(),
        }))
    }

    /// Something happened after which somebody may be to be taken out of a
    /// group: a list, a device or a member changed. Whoever can is asked.
    pub fn mls_look(&self) {
        match self.db.mls_channels() {
            Ok(channels) => {
                let mut all = self.rooms.all();
                for channel in channels {
                    all.entry(channel).or_default().due = true;
                }
            }
            Err(e) => tracing::error!("reading the encrypted channels: {e:#}"),
        }
        self.mls_tick();
    }

    /// What has had its time at `now` goes, devices that were not here for
    /// long among it, and who is to be taken out for it is.
    pub fn mls_sweep(&self, now: i64) {
        let here: Vec<String> = self.devices_here().into_iter().map(|(.., d)| d).collect();
        let swept = self
            .db
            .mls_seen(&here)
            .and_then(|()| self.db.mls_sweep(now));
        if let Err(e) = swept {
            tracing::error!("clearing up after encrypted channels: {e:#}");
        }
        self.mls_look();
    }

    /// One look at every room. Called in turn with the requests
    /// ([`App::turn`]), every [`TICK`] and where something changed.
    pub fn mls_tick(&self) {
        let rooms: Vec<(String, bool, bool)> = {
            let all = self.rooms.all();
            all.iter()
                .map(|(id, r)| (id.clone(), r.due, !r.line.is_empty()))
                .collect()
        };
        for (channel, due, waits) in rooms {
            let done = (|| {
                if due {
                    self.mls_ask(&channel)?;
                }
                if waits {
                    self.mls_turn(&channel)?;
                }
                Ok::<_, anyhow::Error>(())
            })();
            if let Err(e) = done {
                tracing::error!("looking after the group of {channel}: {e:#}");
            }
        }
    }

    /// Asks one device that is here to take out who is to go, and another
    /// if that one did nothing.
    fn mls_ask(&self, channel: &str) -> anyhow::Result<()> {
        let due = self.db.mls_due(channel)?;
        let last = {
            let mut all = self.rooms.all();
            let Some(room) = all.get_mut(channel) else {
                return Ok(());
            };
            if due.is_empty() {
                (room.due, room.asked) = (false, None);
                return Ok(());
            }
            match &room.asked {
                Some((_, until)) if Instant::now() < *until => return Ok(()),
                asked => asked.as_ref().map(|(device, _)| device.clone()),
            }
        };
        let here = self.devices_here();
        let able: Vec<_> = self
            .db
            .mls_leaves(channel)?
            .into_iter()
            .filter(|l| !due.iter().any(|d| d.device == l.device))
            .filter(|l| here.iter().any(|(_, u, d)| *u == l.user && *d == l.device))
            .collect();
        // The one after the last that was asked; by order, should that one
        // be gone meanwhile.
        let next = able.iter().find(|l| Some(&l.device) > last.as_ref());
        let Some(to) = next.or(able.first()) else {
            return Ok(());
        };
        // Each action names whom it takes out and nobody else.
        let mut users: BTreeMap<Option<&String>, BTreeSet<&String>> = BTreeMap::new();
        for d in due.iter().filter(|d| d.person) {
            users.entry(d.act.as_ref()).or_default().insert(&d.user);
        }
        let devices: Vec<String> = due
            .iter()
            .filter(|d| !d.person)
            .map(|d| d.device.clone())
            .collect();
        let ask = |users, devices, act| {
            let channel = channel.to_owned();
            let frame = Frame::MlsDue {
                channel,
                users,
                devices,
                act,
            };
            self.send_to_device(&to.user, &to.device, frame);
        };
        for (act, users) in users {
            let act = act.map(|id| self.db.mls_act(id)).transpose()?.flatten();
            ask(users.into_iter().cloned().collect(), Vec::new(), act);
        }
        if !devices.is_empty() {
            ask(Vec::new(), devices, None);
        }
        if let Some(room) = self.rooms.all().get_mut(channel) {
            room.asked = Some((to.device.clone(), Instant::now() + ASKED));
        }
        Ok(())
    }

    /// Hands the group's state to the next in line who is still here and
    /// may still have it, one at a time.
    pub fn mls_turn(&self, channel: &str) -> anyhow::Result<()> {
        loop {
            let next = {
                let mut all = self.rooms.all();
                let Some(room) = all.get_mut(channel) else {
                    return Ok(());
                };
                if room.turn.as_ref().is_some_and(|(_, u)| Instant::now() < *u) {
                    return Ok(());
                }
                room.turn = None;
                room.line.pop_front()
            };
            let Some(device) = next else {
                return Ok(());
            };
            let Some((of, _)) = self.db.mls_device(&device)? else {
                continue;
            };
            let here = self.devices_here();
            if !here.iter().any(|(_, u, d)| *u == of.user && *d == device)
                || !self.db.mls_list(channel)?.contains(&of.user)
            {
                continue;
            }
            let Some(group) = self.db.mls_group(channel)? else {
                return Ok(());
            };
            let frame = Frame::MlsGroup {
                channel: channel.to_owned(),
                generation: group.at.generation,
                epoch: group.at.epoch,
                mark: group.mark,
                state: State {
                    info: group.info.as_slice().into(),
                    tree: group.tree.as_slice().into(),
                },
            };
            self.send_to_device(&of.user, &device, frame);
            if let Some(room) = self.rooms.all().get_mut(channel) {
                room.turn = Some((device, Instant::now() + TURN));
            }
            return Ok(());
        }
    }
}
