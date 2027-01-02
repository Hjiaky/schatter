//! Encrypted channels (feature `mls`; docs/ARCHITECTURE.md, "Encrypted
//! channels"): devices, groups and their commits. The server holds no key.
//! It orders what happens, keeps it, and refuses what an honest client
//! would not take.
//!
//! OpenMLS runs here on what a stranger sent. It is handed nothing that was
//! not measured and paid for, and works on a copy read from the database
//! for that one commit ([`guarded`]): whatever becomes of it, the group is
//! what it was until the transaction that says otherwise.

use std::collections::{BTreeSet, HashSet};

use schatter_mls::message::Outer;
use schatter_mls::wire::{Act, Bytes64, Frame, Request, Restart, State};
use schatter_mls::{
    At, Change, Error, Founding, MAX_COMMIT, MAX_INFO, MAX_TREE, MAX_WELCOME, Outside, Place,
    Roster, RustCrypto, Statement, With, check_package, rules,
};
use schatter_proto::CHANNEL_ENC;

use super::*;

const DAY_MS: i64 = 86_400_000;
/// From when on an epoch may be followed by one that only has fresh keys,
/// and a device may renew its own. An hour less than what clients go by:
/// their clocks are not this one.
const EPOCH_MS: i64 = 7 * DAY_MS - 3_600_000;
const KEYS_MS: i64 = 30 * DAY_MS - 3_600_000;
/// Bytes of commits in one answer, and of welcomes handed out at once.
const LOG_PAGE: usize = 384 * 1024;
const WELCOMES: usize = 3 * 1024 * 1024;
const READ_BYTES: f64 = 512.0 * 1024.0;
/// Key packages in one answer: as many as a group holds devices.
const MAX_PACKAGES: usize = rules::MAX_DEVICES;

/// What a `channel_create` asks for beyond one in the clear.
pub(super) struct Wanted {
    pub name: String,
    pub kind: ChannelKind,
    pub view: Option<Vec<String>>,
    pub enc: Option<u32>,
    pub id: Option<String>,
    pub hash: Option<String>,
}

/// Runs what has OpenMLS look at a client's bytes. Should it panic there,
/// that is this request's end and nobody else's: what it worked on is gone
/// with it, and the database has not heard of it.
fn guarded<T>(work: impl FnOnce() -> Result<T, Error>) -> Reply<T> {
    let refused = |why: String| Reject::new("mls_refused", why);
    let work = || std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
    match crate::files::off_the_runtime(work) {
        Ok(Ok(done)) => Ok(done),
        Ok(Err(Error::Refused(why))) => Err(refused(format!("Not allowed here: {why:?}."))),
        Ok(Err(why)) => Err(refused(format!("Refused: {why}."))),
        Err(_) => {
            tracing::error!("OpenMLS panicked on what a client sent; the request was refused");
            Err(refused("That could not be looked at.".into()))
        }
    }
}

/// Bytes that came as base64, at most `most` of them.
fn bytes(text: &Bytes64, most: usize) -> Reply<Vec<u8>> {
    use base64::Engine as _;
    let fits = text.len() <= most.div_ceil(3).saturating_mul(4);
    let bytes = fits
        .then(|| base64::engine::general_purpose::STANDARD.decode(text.0.as_bytes()))
        .and_then(Result::ok);
    bytes
        .filter(|b| !b.is_empty() && b.len() <= most)
        .ok_or_else(|| Reject::bad("Too large, or not base64."))
}

/// What a group begins with, taken apart.
fn opened(state: &State) -> Reply<(Vec<u8>, Vec<u8>)> {
    Ok((bytes(&state.info, MAX_INFO)?, bytes(&state.tree, MAX_TREE)?))
}

/// Who is in a group that begins, if that is `device` alone, and its mark.
fn alone(group: &Outside, device: &Statement) -> Result<(Roster, String), Error> {
    let roster = group.roster().ok_or(Error::Invalid)?;
    let mine = roster.devices.values().all(|d| d == device);
    match mine && group.is_founded_by(&device.user) {
        true => Ok((roster, group.mark()?)),
        false => Err(Error::Invalid),
    }
}

/// What is committed while this is held is on the disk before it is
/// answered ([`db::Db::firm`]).
struct Firm<'a>(&'a db::Db);

impl<'a> Firm<'a> {
    fn hold(db: &'a db::Db) -> Reply<Self> {
        db.firm(true)?;
        Ok(Self(db))
    }
}

impl Drop for Firm<'_> {
    fn drop(&mut self) {
        if let Err(e) = self.0.firm(false) {
            tracing::error!("going back to quicker commits: {e:#}");
        }
    }
}

impl Conn {
    /// A request about encrypted channels. What is refused names the
    /// channel where a commit was, and else the kind of request.
    pub(super) fn mls(&self, me: &Member, request: Request) -> Reply {
        let kind = match &request {
            Request::MlsHello { .. } => "mls_hello",
            Request::MlsDevice { .. } => "mls_device",
            Request::MlsDeviceDel { .. } => "mls_device_del",
            Request::MlsPackages { .. } => "mls_packages",
            Request::MlsGroup { .. } => "mls_group",
            Request::MlsLog { .. } => "mls_log",
            Request::MlsCommit { channel, .. } if is_enc_channel(channel) => &channel.clone(),
            Request::MlsRestart { channel, .. } if is_enc_channel(channel) => &channel.clone(),
            Request::MlsCommit { .. } => "mls_commit",
            Request::MlsRestart { .. } => "mls_restart",
            Request::MlsBad { .. } => "mls_bad",
        };
        self.mls_request(me, request).map_err(|r| r.with_ref(kind))
    }

    fn mls_request(&self, me: &Member, request: Request) -> Reply {
        self.mls_on()?;
        match request {
            Request::MlsHello { key } => self.mls_hello(me, &key),
            Request::MlsDevice {
                key,
                kind,
                ts,
                sig,
                package,
            } => {
                let user = me.id.clone();
                let device = Statement {
                    user,
                    key,
                    kind,
                    ts,
                    sig,
                };
                self.mls_device(&device, &package)
            }
            Request::MlsDeviceDel { key, ts, sig } => self.mls_device_del(&key, ts, &sig),
            Request::MlsPackages { channel, users } => self.mls_packages(me, channel, users),
            Request::MlsGroup { channel } => self.mls_group(me, &channel),
            Request::MlsLog {
                channel,
                generation,
                epoch,
            } => self.mls_log(me, channel, At { generation, epoch }),
            Request::MlsCommit {
                channel,
                generation,
                epoch,
                commit,
                info,
                welcome,
                act,
            } => {
                let from = At { generation, epoch };
                let came = (commit, info, welcome);
                self.mls_commit(me, &channel, from, came, act)
            }
            Request::MlsRestart {
                channel,
                generation,
                state,
                sig,
                act,
            } => {
                let restart = Restart {
                    user: me.id.clone(),
                    generation,
                    state,
                    sig,
                };
                self.mls_restart(me, &channel, restart, act)
            }
            Request::MlsBad {
                channel,
                generation,
                epoch,
                hash,
            } => self.mls_bad(me, channel, At { generation, epoch }, hash),
        }
    }

    fn mls_on(&self) -> Reply {
        match self.app.cfg.trial_encrypted_channels {
            true => Ok(()),
            false => Err(Reject::new(
                "unsupported",
                "This server has no encrypted channels.",
            )),
        }
    }

    fn tell(&self, frame: Frame) {
        self.app.send_to(self.session, &ServerMsg::Mls(frame));
    }

    /// The device this connection is, as its person stated it.
    fn mls_here(&self) -> Reply<Statement> {
        let key = self.app.device_of(self.session);
        let key = key.ok_or_else(|| Reject::bad("Say first which device this is."))?;
        let known = self.app.db.mls_device(&key)?;
        known
            .map(|(device, _)| device)
            .filter(|d| d.user == self.user)
            .ok_or_else(|| Reject::new("no_device", "This device is not on your list."))
    }

    /// An encrypted channel `me` may read. Any other is not there.
    pub(super) fn mls_channel(&self, me: &Member, id: &str) -> Reply {
        if !is_enc_channel(id) {
            return Err(Reject::not_found("Channel"));
        }
        self.channel(me, id, ChannelKind::Text, Perm::View)?;
        Ok(())
    }

    /// Whether `me` keeps the encrypted channel `channel`, and may read it.
    fn keeps(&self, me: &Member, channel: &str) -> Reply<bool> {
        if self.mls_channel(me, channel).is_err() {
            return Ok(false);
        }
        let leaves = self.app.db.mls_leaves(channel)?;
        Ok(leaves.iter().any(|l| l.keeper && l.user == me.id))
    }

    /// Pays for an answer of so many bytes, out of the budget for history:
    /// of which a page, which may be larger than this, is one.
    fn read_bytes(&self, bytes: usize) -> Reply {
        match self.budgets.reads.take_n(bytes as f64 / READ_BYTES) {
            true => Ok(()),
            false => Err(Reject::new("rate_limited", "Slow down a little.")),
        }
    }

    // ------------------------------------------------------------- devices

    fn mls_hello(&self, me: &Member, key: &str) -> Reply {
        let app = &self.app;
        self.read()?;
        let whose = app.db.mls_device(key)?;
        if !auth::is_hex(key, 64) || whose.is_some_and(|(d, _)| d.user != me.id) {
            return Err(Reject::bad("That is no device of yours."));
        }
        // The same again is a window that goes on for another one: it is told
        // where the groups stand, and nothing else.
        let again = app.device_of(self.session).is_some_and(|d| d == key);
        if !again && !app.set_device(self.session, key) {
            return Err(Reject::bad("This connection is another device."));
        }
        app.db.mls_seen(&[key.to_owned()])?;
        // From here on it is told of encrypted channels: of those there are,
        // and of those its person is no longer in.
        let channels = app.db.mls_channels()?;
        if !again && channels.iter().any(|c| app.sees(me, c)) {
            let mut me = me.clone();
            me.online = true;
            let (ready, names) = ready_for(app, &Common::read(app)?, &me, true)?;
            app.send_to(self.session, &ready);
            if let Some(names) = names {
                app.send_to(self.session, &names);
            }
        }
        let gone = match again {
            true => Vec::new(),
            false => app.db.mls_out_of(&me.id)?,
        };
        for (channel, act) in gone {
            app.send_to(self.session, &ServerMsg::MlsGone { channel, act });
        }
        let (mut heads, mut welcomes, mut size) = (Vec::new(), Vec::new(), 0usize);
        for channel in channels {
            if !app.allowed(me, Perm::View, &channel) {
                continue;
            }
            let Some(mut head) = app.mls_head(&channel, key)? else {
                continue;
            };
            head.welcome = false;
            // More than fits at once is not promised: such a device comes
            // into the group by itself.
            if !again
                && size < WELCOMES
                && let Some((at, welcome, tree)) = app.db.mls_welcome(&channel, key)?
            {
                head.welcome = true;
                size = size
                    .saturating_add(welcome.len())
                    .saturating_add(tree.len());
                welcomes.push(Frame::MlsWelcome {
                    channel,
                    generation: at.generation,
                    epoch: at.epoch,
                    welcome: welcome.as_slice().into(),
                    tree: tree.as_slice().into(),
                });
            }
            heads.push(head);
        }
        let devices = app.db.mls_devices(&me.id)?;
        let devices = devices.into_iter();
        let ready = ServerMsg::MlsReady {
            devices: devices.map(|(own, seen)| OwnDevice { own, seen }).collect(),
            channels: heads,
        };
        app.send_to(self.session, &ready);
        welcomes.into_iter().for_each(|w| self.tell(w));
        Ok(())
    }

    /// States this connection's device, or gives it another key package.
    fn mls_device(&self, device: &Statement, package: &Bytes64) -> Reply {
        let app = &self.app;
        if app.device_of(self.session).as_ref() != Some(&device.key) {
            return Err(Reject::bad("This connection is another device."));
        }
        let known = app.db.mls_device(&device.key)?;
        if known
            .as_ref()
            .is_some_and(|(d, p)| d == device && *p == package.0)
        {
            return Ok(());
        }
        if known.as_ref().is_some_and(|(d, _)| d != device) {
            return Err(Reject::bad("This device was stated otherwise before."));
        }
        self.limit(&self.budgets.mls_devices)?;
        let gone = app.db.mls_device_gone(&device.user, &device.key)?;
        if gone.is_some_and(|gone| device.ts <= gone) {
            return Err(Reject::new("no_device", "This device was taken back."));
        }
        if known.is_none() && app.db.mls_devices(&device.user)?.len() >= rules::MAX_OWN {
            return Err(Reject::new(
                "full",
                format!("You have {} devices. Remove one first.", rules::MAX_OWN),
            ));
        }
        let server = app.key.id();
        let now = db::now_ms();
        guarded(|| {
            let (_, of) = check_package(&RustCrypto::default(), server, package, now)?;
            (of == *device).then_some(()).ok_or(Error::Invalid)
        })?;
        app.db.mls_set_device(device, package)?;
        if known.is_none() {
            self.tell_devices(device, package, false);
        }
        Ok(())
    }

    /// Tells the member's other devices that one came or went.
    fn tell_devices(&self, device: &Statement, package: &str, gone: bool) {
        let frame = Frame::MlsDevice {
            device: schatter_mls::wire::Own {
                device: device.clone(),
                package: db::mls::package_hash(package),
            },
            gone,
        };
        let here = self.app.devices_here();
        let others = here
            .iter()
            .filter(|(id, user, _)| *user == device.user && *id != self.session);
        self.app
            .send_to_sessions(others.map(|(id, ..)| id), &ServerMsg::Mls(frame));
    }

    fn mls_device_del(&self, key: &str, ts: i64, sig: &str) -> Reply {
        let app = &self.app;
        self.limit(&self.budgets.mls_devices_gone)?;
        check_ts(ts)?;
        // One from the future could never be followed by another.
        if ts > db::now_ms().saturating_add(ephemeral::CLOCK_SLACK_MS) {
            return Err(Reject::bad("Your clock is too far ahead."));
        }
        let not_found = || Reject::not_found("Device");
        let known = app.db.mls_device(key)?;
        let (device, package) = known
            .filter(|(d, _)| d.user == self.user)
            .ok_or_else(not_found)?;
        let gone = app.db.mls_device_gone(&self.user, key)?;
        let payload = schatter_proto::device_del_payload(app.key.id(), key, ts);
        if gone.is_some_and(|gone| ts <= gone) || !auth::verify(&self.user, &payload, sig) {
            return Err(Reject::new("bad_signature", "Signature check failed."));
        }
        // Clocks differ: the statement that is taken back is over, whatever
        // time it named.
        app.db.mls_drop_device(&self.user, key, ts.max(device.ts))?;
        self.tell_devices(&device, &package, true);
        app.mls_look();
        Ok(())
    }

    fn mls_packages(&self, me: &Member, channel: String, users: Vec<String>) -> Reply {
        let app = &self.app;
        self.read()?;
        if !self.keeps(me, &channel)? {
            return Err(Reject::not_found("Channel"));
        }
        if users.len() > rules::MAX_PEOPLE || !users.iter().all(|u| auth::is_hex(u, 64)) {
            return Err(Reject::bad("That is not a list of people."));
        }
        let users = users.into_iter().collect();
        let packages = app.db.mls_packages(&channel, &users, MAX_PACKAGES)?;
        self.read_bytes(packages.iter().map(|p| p.package.len()).sum())?;
        self.tell(Frame::MlsPackages { channel, packages });
        Ok(())
    }

    // -------------------------------------------------------------- groups

    /// Coming in by oneself: the device waits for its turn.
    fn mls_group(&self, me: &Member, channel: &str) -> Reply {
        let app = &self.app;
        self.read()?;
        self.mls_channel(me, channel)?;
        let device = self.mls_here()?;
        // Nothing would come of it.
        if !self.budgets.mls_joins.has_one(channel) {
            return Err(Reject::new("rate_limited", "Slow down a little."));
        }
        let size = app.db.mls_group(channel)?.map_or(0, |g| g.tree.len());
        self.read_bytes(size)?;
        app.rooms.wait(channel, &device.key);
        Ok(app.mls_turn(channel)?)
    }

    fn mls_log(&self, me: &Member, channel: String, from: At) -> Reply {
        let app = &self.app;
        self.read()?;
        self.mls_channel(me, &channel)?;
        let device = self.mls_here()?;
        let page = app.db.mls_log(&channel, from, LOG_PAGE)?;
        self.read_bytes(page.commits.iter().map(Vec::len).sum())?;
        // Whoever stands where a welcome led to, or farther, has had it.
        if app
            .db
            .mls_waits(&channel, &device.key)?
            .is_some_and(|w| from >= w)
        {
            app.db.mls_welcomed(&channel, &device.key)?;
        }
        self.tell(Frame::MlsLog {
            channel,
            generation: from.generation,
            epoch: from.epoch,
            commits: page.commits.iter().map(|c| c.as_slice().into()).collect(),
            cut: page.cut,
            restart: page.restart,
        });
        Ok(())
    }

    /// The people of an access list of an encrypted channel: members, each
    /// by name, at least one.
    fn mls_people(&self, subjects: Option<Vec<String>>) -> Reply<BTreeSet<String>> {
        let subjects = subjects.unwrap_or_default();
        if subjects.is_empty() || subjects.len() > MAX_ACL_SUBJECTS {
            return Err(Reject::bad("An encrypted channel has 1 to 100 people."));
        }
        let people = subjects.iter().map(|s| match s.strip_prefix("u:") {
            Some(id) if self.app.db.user(id)?.is_some() => Ok(id.to_owned()),
            _ => Err(Reject::bad("Only people can be in an encrypted channel.")),
        });
        people.collect()
    }

    /// The list a commit or a restart comes with: signed like any action,
    /// and about this channel and who may read it.
    fn mls_listed(&self, me: &Member, channel: &str, act: &Act) -> Reply<BTreeSet<String>> {
        self.limit(&self.budgets.actions)?;
        active(me)?;
        match self.signed_action(&act.id, act.ts, &act.act, &act.sig)? {
            Action::AclSet {
                channel: of,
                perm,
                subjects,
            } if of == channel && perm == Perm::View.as_str() => self.mls_people(subjects),
            _ => Err(Reject::bad("That action does not go with this.")),
        }
    }

    /// Whether `me` may make the list of `channel` from `old` to `new`: a
    /// keeper lets people in, and no guest; a keeper or whoever runs the
    /// server takes them off.
    fn mls_may_list(
        &self,
        me: &Member,
        keeper: bool,
        old: &BTreeSet<String>,
        new: &BTreeSet<String>,
    ) -> Reply {
        if !keeper && (me.role < Role::Admin || !new.is_subset(old)) {
            return Err(Reject::new(
                "forbidden",
                "Only a keeper of this channel lets people in.",
            ));
        }
        new.difference(old)
            .try_for_each(|user| self.mls_no_guest(user))
    }

    fn mls_no_guest(&self, user: &str) -> Reply {
        match self.app.db.user(user)? {
            Some(member) if !self.app.is_guest(&member) => Ok(()),
            _ => Err(Reject::new("guest", "Guests cannot be let in.")),
        }
    }

    /// `acl_set` of who may read an encrypted channel, by itself: it takes
    /// people out, or is how somebody goes. Letting somebody in takes a
    /// keeper's device.
    pub(super) fn mls_acl(
        &self,
        me: &Member,
        channel: &str,
        subjects: Option<Vec<String>>,
        audit: &Audit<'_>,
    ) -> Reply {
        let app = &self.app;
        if self.find(channel)?.is_none() || !app.sees(me, channel) {
            return Err(Reject::not_found("Channel"));
        }
        let old = app.db.mls_list(channel)?;
        let mut others = old.clone();
        let inside = others.remove(&me.id);
        if inside && others.is_empty() && subjects.as_ref().is_some_and(Vec::is_empty) {
            return Err(Reject::bad(
                "You are the last one in this channel. It can only be deleted.",
            ));
        }
        let new = self.mls_people(subjects)?;
        // Whoever is in it may go, a keeper too, and change nothing else.
        if !inside || new != others {
            self.mls_may_list(me, self.keeps(me, channel)?, &old, &new)?;
        }
        let audit = &audit.about(channel);
        if old == new {
            self.unchanged(audit);
            return Ok(());
        }
        if !new.is_subset(&old) {
            return Err(Reject::bad("Somebody is let in by a keeper's device."));
        }
        let done = self.commit(audit, |tx| db::mls::set_list(tx, channel, &new, audit.id))?;
        if done.is_some() {
            self.mls_tell_list(channel, &old, &new, audit.id)?;
            app.mls_look();
        }
        Ok(())
    }

    /// Tells `people` by which action the channel is over for them.
    pub(super) fn mls_gone(
        &self,
        channel: &str,
        people: &Option<HashSet<String>>,
        act: &str,
    ) -> Reply {
        let gone = ServerMsg::MlsGone {
            channel: channel.to_owned(),
            act: self.app.db.mls_act(act)?,
        };
        self.app.broadcast_to(channel, people, &gone);
        Ok(())
    }

    /// The list of `channel` was `old` and is `new`: whoever came or went is
    /// told everything again, and who came where the group stands.
    fn mls_tell_list(
        &self,
        channel: &str,
        old: &BTreeSet<String>,
        new: &BTreeSet<String>,
        act: &str,
    ) -> Reply {
        let app = &self.app;
        if old == new {
            return Ok(());
        }
        let went: HashSet<String> = old.difference(new).cloned().collect();
        if !went.is_empty() {
            self.mls_gone(channel, &Some(went), act)?;
        }
        resync_who(app, |id| old.contains(id) != new.contains(id))?;
        self.mls_tell_heads(channel, |user| new.contains(user) && !old.contains(user))
    }

    fn mls_tell_heads(&self, channel: &str, who: impl Fn(&str) -> bool) -> Reply {
        let app = &self.app;
        for (session, user, device) in app.devices_here() {
            if who(&user)
                && let Some(head) = app.mls_head(channel, &device)?
            {
                app.send_to(session, &ServerMsg::Mls(Frame::MlsState(head)));
            }
        }
        Ok(())
    }

    /// An encrypted channel, with its maker alone in it.
    pub(super) fn mls_create(
        &self,
        me: &Member,
        wanted: Wanted,
        state: Option<State>,
        audit: &Audit<'_>,
    ) -> Reply {
        let app = &self.app;
        self.mls_on()?;
        let device = self.mls_here()?;
        let (Some(CHANNEL_ENC), Some(id), Some(hash), Some(state)) =
            (wanted.enc, &wanted.id, &wanted.hash, &state)
        else {
            return Err(Reject::bad("That is not how an encrypted channel is made."));
        };
        if !is_enc_channel(id) {
            return Err(Reject::bad("Such a channel's id is 32 hex digits."));
        }
        if wanted.kind != ChannelKind::Text {
            return Err(Reject::new(
                "encrypted",
                "Only text channels can be encrypted so far.",
            ));
        }
        if wanted.view.is_some_and(|v| v != [format!("u:{}", me.id)]) {
            return Err(Reject::bad("It begins with whoever makes it."));
        }
        let name = clean_name(&wanted.name, MAX_CHANNEL_NAME_LEN)
            .ok_or_else(|| bad_name(&wanted.name, "Channel names", MAX_CHANNEL_NAME_LEN))?;
        let there = app.db.mls_channels()?.len();
        if app.db.channel_count()? >= MAX_CHANNELS
            || there >= MAX_ENC_CHANNELS
            || app.db.mls_ids_gone()?.saturating_add(there) >= MAX_ENC_IDS
        {
            return Err(Reject::bad("This server has no room for another one."));
        }
        if app.db.channel_exists(id)? || app.db.mls_id_gone(id)? {
            return Err(Reject::bad("There was a channel with that id."));
        }
        self.limit(&self.budgets.mls_commits)?;
        let (info, tree) = opened(state)?;
        let server = app.key.id();
        let (roster, mark) = guarded(|| {
            if Founding::hash(state)? != *hash {
                return Err(Error::Invalid);
            }
            let place = Place::new(server, id, 1)?;
            alone(
                &Outside::new(&RustCrypto::default(), place, state)?,
                &device,
            )
        })?;
        let _firm = Firm::hold(&app.db)?;
        let audit = &audit.about(id);
        let begins = At {
            generation: 1,
            epoch: 0,
        };
        let made = self.commit(audit, |tx| {
            db::insert_channel(tx, id, &name, ChannelKind::Text)?;
            db::mls::set_list(tx, id, &[me.id.clone()].into(), audit.id)?;
            db::mls::found(tx, id, (begins, &mark), (&info, &tree), &roster)
        })?;
        if made.is_some() {
            let seers = app.seers(id).unwrap_or_default();
            resync_who(app, |user| seers.contains(user))?;
            self.mls_tell_heads(id, |user| user == me.id)?;
        }
        Ok(())
    }

    /// The next epoch: checked from outside, then written with the list that
    /// came with it, then told.
    fn mls_commit(
        &self,
        me: &Member,
        channel: &str,
        from: At,
        (commit, info, welcome): (Bytes64, Bytes64, Option<Bytes64>),
        act: Option<Act>,
    ) -> Reply {
        let app = &self.app;
        self.mls_channel(me, channel)?;
        let device = self.mls_here()?;
        let group = app.db.mls_group(channel)?;
        let group = group.ok_or_else(|| Reject::not_found("Channel"))?;
        if group.at != from {
            self.mls_stale(channel, group.at, group.mark);
            return Ok(());
        }
        self.limit(&self.budgets.mls_commits)?;
        let old = app.db.mls_list(channel)?;
        let leaves = app.db.mls_leaves(channel)?;
        let keeper = leaves.iter().any(|l| l.keeper && l.user == me.id);
        let new = match &act {
            Some(act) => self.mls_listed(me, channel, act)?,
            None => old.clone(),
        };
        if act.is_some() {
            self.mls_may_list(me, keeper, &old, &new)?;
        }
        let (commit, info) = (bytes(&commit, MAX_COMMIT)?, bytes(&info, MAX_INFO)?);
        let welcome = welcome.map(|w| bytes(&w, MAX_WELCOME)).transpose()?;
        let server = app.key.id();
        let now = db::now_ms();
        // shortcut: the group is read anew for each commit, 25 ms at 200
        // devices; keep it in memory once groups that size are common.
        let (change, roster, tree, mark) = guarded(|| {
            let crypto = RustCrypto::default();
            let place = Place::new(server, channel, from.generation)?;
            let state = State {
                info: group.info.as_slice().into(),
                tree: group.tree.as_slice().into(),
            };
            let mut next = Outside::new(&crypto, place, &state)?;
            let with = With {
                info: &info,
                welcome: welcome.as_deref(),
                now,
            };
            let change = next.take(&crypto, &commit, Some(with))?;
            let tree = next.tree()?;
            if tree.len() > MAX_TREE {
                return Err(Error::Refused(rules::Refused::Bounds));
            }
            Ok((
                change,
                next.roster().ok_or(Error::Invalid)?,
                tree,
                next.mark()?,
            ))
        })?;
        if change.by != device {
            return Err(Reject::bad("Another device made that commit."));
        }
        let aged = leaves.iter().find(|l| l.device == device.key);
        let due = now.saturating_sub(group.since) >= EPOCH_MS
            || aged.is_some_and(|l| now.saturating_sub(l.keys) >= KEYS_MS);
        let keepers = self.mls_keepers(channel, &leaves, &change);
        if !change.let_in.is_empty() || keepers.is_some() {
            active(me)?;
        }
        if self.mls_reason(me, &change, keeper, due, &new)? {
            let room = self.budgets.mls_joins.take(channel, commit.len());
            room.then_some(())
                .ok_or_else(|| Reject::new("rate_limited", "Slow down a little."))?;
        }
        let frame = ServerMsg::Mls(Frame::MlsCommit {
            channel: channel.to_owned(),
            generation: from.generation,
            epoch: from.epoch,
            commit: commit.as_slice().into(),
        });
        self.mls_pay(channel, commit.len())?;

        // Together or not at all.
        let _firm = Firm::hold(&app.db)?;
        let step = db::mls::Step {
            channel,
            from,
            commit: &commit,
            info: &info,
            tree: &tree,
            mark: &mark,
            roster: &roster,
            added: change.added.iter().map(|d| d.key.as_str()).collect(),
            welcome: welcome.as_deref(),
            renewed: change.added.is_empty().then_some(device.key.as_str()),
        };
        let apply = |tx: &rusqlite::Transaction<'_>| {
            if let Some(act) = &act {
                db::mls::set_list(tx, channel, &new, &act.id)?;
            }
            db::mls::step(tx, &step)?;
            self.mls_log_keepers(tx, channel, keepers.as_deref())
        };
        self.mls_write(me, channel, act.as_ref(), apply)?;

        let act = act.map(|a| a.id).unwrap_or_default();
        self.mls_tell_list(channel, &old, &new, &act)?;
        // Whoever was on the list before is told by the commit alone. Said
        // where the group stands as well, a device that is just reading the
        // log would begin again in the middle of it.
        app.broadcast_channel(channel, &frame);
        if let Some(welcome) = welcome {
            let here = app.devices_here();
            let to = here.iter().filter(|(_, user, key)| {
                let added = change.added.iter();
                added.into_iter().any(|d| d.key == *key && d.user == *user)
            });
            let frame = Frame::MlsWelcome {
                channel: channel.to_owned(),
                generation: from.generation,
                epoch: from.epoch.saturating_add(1),
                welcome: welcome.as_slice().into(),
                tree: tree.as_slice().into(),
            };
            app.send_to_sessions(to.map(|(id, ..)| id), &ServerMsg::Mls(frame));
        }
        app.rooms.did(channel, &device.key);
        app.mls_look();
        Ok(())
    }

    /// Whether what a commit did has a reason (§9, 3, 5 and 9). That a
    /// keeper alone lets people in and names keepers, and that whoever came
    /// by themselves was in already, is looked at with the commit. Returns
    /// whether it is one that nobody asked for and no keeper made.
    fn mls_reason(
        &self,
        me: &Member,
        change: &Change,
        keeper: bool,
        due: bool,
        list: &BTreeSet<String>,
    ) -> Reply<bool> {
        let app = &self.app;
        for device in &change.added {
            let known = app.db.mls_device(&device.key)?;
            if !list.contains(&device.user) || known.is_none_or(|(d, _)| d != *device) {
                return Err(Reject::bad(
                    "Somebody is not on the list, or no device of theirs.",
                ));
            }
        }
        for user in &change.let_in {
            self.mls_no_guest(user)?;
        }
        let mut unasked = change.joined || (!keeper && !change.added.is_empty());
        for device in &change.removed {
            let gone = !list.contains(&device.user) || app.db.mls_device(&device.key)?.is_none();
            if !(keeper || gone || device.user == me.id) {
                return Err(Reject::bad("There is no reason to take that device out."));
            }
            unasked |= !keeper && !gone;
        }
        if change.is_empty() && !due {
            return Err(Reject::bad("There is no reason for that yet."));
        }
        Ok(unasked)
    }

    /// Pays for what goes out to everyone in the channel.
    fn mls_pay(&self, channel: &str, bytes: usize) -> Reply {
        let app = &self.app;
        let reach = app.sessions_of(channel, &app.audience(channel)).len();
        let cost = bytes.div_ceil(3).saturating_mul(4).saturating_mul(reach);
        match self.budgets.relay.take_n(cost as f64) {
            true => Ok(()),
            false => Err(Reject::new("rate_limited", "Slow down a little.")),
        }
    }

    /// Runs `apply` in one transaction, that of the action `act` if there is
    /// one: its entry in the audit log stands or falls with it.
    fn mls_write(
        &self,
        me: &Member,
        channel: &str,
        act: Option<&Act>,
        apply: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<()>,
    ) -> Reply {
        let Some(act) = act else {
            return Ok(self.app.db.write(apply)?);
        };
        let audit = Audit {
            id: &act.id,
            actor: &self.user,
            ts: act.ts,
            act: &act.act,
            sig: Some(&act.sig),
            scope: Some(channel),
            free: me.role >= Role::Mod,
        };
        match self.commit(&audit, apply)? {
            Some(()) => Ok(()),
            // The action was done before, and this commit was not.
            None => Err(Reject::bad("Duplicate action id.")),
        }
    }

    /// What the audit log says where a commit named other keepers: on the
    /// server's word, since what its maker signed is the commit. Nothing
    /// where somebody only went.
    fn mls_keepers(
        &self,
        channel: &str,
        before: &[db::mls::Leaf],
        change: &Change,
    ) -> Option<String> {
        let now: BTreeSet<&str> = change
            .keepers
            .as_ref()?
            .iter()
            .map(String::as_str)
            .collect();
        let was = before.iter().filter(|l| l.keeper).map(|l| l.user.as_str());
        let was: BTreeSet<&str> = was
            .filter(|u| !change.gone.iter().any(|g| g == u))
            .collect();
        let named = serde_json::json!({
            "k": "mls_keepers", "channel": channel,
            "added": now.difference(&was).collect::<Vec<_>>(),
            "removed": was.difference(&now).collect::<Vec<_>>(),
        });
        (now != was).then(|| named.to_string())
    }

    fn mls_log_keepers(
        &self,
        tx: &rusqlite::Transaction<'_>,
        channel: &str,
        act: Option<&str>,
    ) -> Result<()> {
        let Some(act) = act else {
            return Ok(());
        };
        let entry = Audit {
            id: &auth::random_hex::<16>(),
            actor: &self.user,
            ts: db::now_ms(),
            act,
            sig: None,
            scope: Some(channel),
            free: true,
        };
        db::insert_audit(tx, &entry)?;
        Ok(())
    }

    /// A keeper begins the group anew (§4.5).
    fn mls_restart(&self, me: &Member, channel: &str, restart: Restart, act: Option<Act>) -> Reply {
        let app = &self.app;
        self.mls_channel(me, channel)?;
        let device = self.mls_here()?;
        let over = app.db.mls_at(channel)?;
        let (over, _) = over.ok_or_else(|| Reject::not_found("Channel"))?;
        active(me)?;
        if !self.keeps(me, channel)? {
            return Err(Reject::new("forbidden", "Only a keeper begins it anew."));
        }
        // Higher, and not so high that nobody could go on from there.
        let most = over.generation.saturating_add(1000);
        if restart.generation <= over.generation || restart.generation > most {
            return Err(Reject::bad("That is not the next generation."));
        }
        self.limit(&self.budgets.mls_commits)?;
        let old = app.db.mls_list(channel)?;
        let new = match &act {
            Some(act) => self.mls_listed(me, channel, act)?,
            None => old.clone(),
        };
        self.mls_may_list(me, true, &old, &new)?;
        let (info, tree) = opened(&restart.state)?;
        let server = app.key.id();
        let (roster, mark) = guarded(|| {
            let group = Founding::check(&RustCrypto::default(), server, channel, &restart)?;
            alone(&group, &device)
        })?;
        self.mls_pay(channel, info.len().saturating_add(tree.len()))?;

        let _firm = Firm::hold(&app.db)?;
        let leaves = app.db.mls_leaves(channel)?;
        let others = leaves.iter().filter(|l| l.keeper && l.user != me.id);
        let others: BTreeSet<&str> = others.map(|l| l.user.as_str()).collect();
        let named = serde_json::json!({
            "k": "mls_keepers", "channel": channel, "added": [], "removed": others,
        });
        let named = (!others.is_empty()).then(|| named.to_string());
        let apply = |tx: &rusqlite::Transaction<'_>| {
            if let Some(act) = &act {
                db::mls::set_list(tx, channel, &new, &act.id)?;
            }
            db::mls::restart(tx, channel, over, (&info, &tree), &restart, &roster, &mark)?;
            self.mls_log_keepers(tx, channel, named.as_deref())
        };
        self.mls_write(me, channel, act.as_ref(), apply)?;
        app.rooms.forget(channel);
        let act = act.map(|a| a.id).unwrap_or_default();
        self.mls_tell_list(channel, &old, &new, &act)?;
        let frame = Frame::MlsRestart {
            channel: channel.to_owned(),
            restart,
        };
        app.broadcast_channel(channel, &ServerMsg::Mls(frame));
        Ok(())
    }

    /// "I cannot take this commit": a hint to the keepers, once for each
    /// device and commit, and only of one that was there.
    fn mls_bad(&self, me: &Member, channel: String, of: At, hash: String) -> Reply {
        let app = &self.app;
        self.limit(&self.budgets.mls_bad)?;
        self.mls_channel(me, &channel)?;
        let device = self.mls_here()?;
        let commit = app.db.mls_commit_at(&channel, of)?;
        if commit.is_none_or(|c| schatter_mls::wire::hash(&c) != hash) {
            return Err(Reject::not_found("Commit"));
        }
        if !app.rooms.bad(&channel, of, &device.key) {
            return Ok(());
        }
        let list = app.db.mls_list(&channel)?;
        let keepers = app.db.mls_leaves(&channel)?.into_iter();
        let keepers = keepers.filter(|l| l.keeper && list.contains(&l.user));
        let keepers = Some(keepers.map(|l| l.user).collect());
        let frame = Frame::MlsBad {
            channel: channel.clone(),
            generation: of.generation,
            epoch: of.epoch,
            hash,
            user: me.id.clone(),
        };
        app.broadcast_to(&channel, &keepers, &ServerMsg::Mls(frame));
        Ok(())
    }

    // ------------------------------------------------------------ messages

    fn mls_stale(&self, channel: &str, at: At, mark: String) {
        self.tell(Frame::MlsStale {
            channel: channel.to_owned(),
            generation: at.generation,
            epoch: at.epoch,
            mark,
        });
    }

    /// Whether the message `id` is written under the newest keys, by who has
    /// them, with nobody in the group who is to be taken out.
    fn mls_current(&self, channel: &str, outer: &Outer) -> Reply {
        let db = &self.app.db;
        let at = db.mls_at(channel)?;
        let (at, mark) = at.ok_or_else(|| Reject::not_found("Channel"))?;
        if !db.mls_leaves(channel)?.iter().any(|l| l.user == self.user) {
            return Err(Reject::bad("You have no device in this channel yet."));
        }
        if outer.at != at || !db.mls_due(channel)?.is_empty() {
            self.mls_stale(channel, at, mark);
            return Err(Reject::new(
                "mls_stale",
                "The keys have changed, or are about to. Seal it again.",
            ));
        }
        Ok(())
    }

    /// A new message, or one that is not kept.
    pub(super) fn mls_message(&self, channel: &str, outer: &Outer) -> Reply {
        if outer.of.is_some() {
            return Err(Reject::bad(
                "Only an edit says where a message was written.",
            ));
        }
        self.mls_current(channel, outer)
    }

    /// An edit names where the message was written, whatever came between.
    pub(super) fn mls_edit(&self, channel: &str, outer: &Outer, was: Option<&Outer>) -> Reply {
        let written = was.map(|was| was.of.unwrap_or(was.at));
        if outer.of.is_none() || outer.of != written {
            return Err(Reject::bad("The message was written under other keys."));
        }
        self.mls_current(channel, outer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A panic in the library ends the request it happened in.
    #[test]
    fn a_panic_is_a_refusal() {
        let refused = guarded(|| -> Result<(), Error> { panic!("on what a client sent") });
        assert_eq!(refused.err().unwrap().code, "mls_refused");
        assert!(guarded(|| Ok(7)).is_ok_and(|n| n == 7));
    }
}
