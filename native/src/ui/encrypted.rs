//! Encrypted channels as a person sees them (docs/design/channel-encryption.md,
//! §4.7): how each stands and whether it can be written in, why a message is
//! not shown, what happened in it, who can read it (`Readers.svelte`), one's
//! own devices (`Devices.svelte`), a channel that went missing. The words and
//! the rules are those of `client/src/lib/mls/words.ts`; the groups and their
//! keys are the core's.
//!
//! **Nothing takes the place of an encrypted channel that went by itself.**
//! It stays the one that is open ([`Server::left`]), without a line to write
//! in, until the person picks another: else a server could choose the moment
//! in which the next line goes into a channel that is not encrypted.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::{Duration, Instant};

use rune::{Cx, El, ScrollSpec, TextEdit, Tx, col, row};
use schatter_core::State;
use schatter_core::wire::{
    Access, Action, Broken, Encrypted, Frame, Gadget, News, Reader, Request, Role, Shut, Trouble,
    What,
};
use schatter_proto::is_enc_channel;

use super::i18n::{t, tn, tp};
use super::icons::icon;
use super::parts::{self, Face, Kind, Named};
use super::theme::*;
use super::{Acting, Client, Dialog, Server, cut, dialogs, time};
use crate::net::{Cmd, ConnStatus, EncAsk, Key};

/// What the crate `mls/` allows (`rules.rs`): devices of one person, people
/// and devices in a channel.
const MAX_OWN: usize = 10;
const MAX_PEOPLE: usize = 100;
const MAX_DEVICES: usize = 200;
/// Devices of one's own that are still to be told of, at most.
const MAX_FRESH: usize = 10;
/// Edits kept until it is known that they went through.
const MAX_EDITS: usize = 32;
/// How long the server has to take a device off before this one says again
/// that it is there.
const ROOM: Duration = Duration::from_millis(500);

/// The server does not take this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Out {
    /// One has as many as there can be.
    Full,
    /// Removed from another of one's own.
    Removed,
    /// Its state was copied, and another program goes on with it.
    Copied,
}

impl Out {
    fn words(self) -> String {
        match self {
            Out::Full => own_full(),
            Out::Removed => t("encrypted.ownGone"),
            Out::Copied => t("encrypted.copied"),
        }
    }
}

/// What a server's connection has to do with encrypted channels, beside what
/// [`State`] keeps.
#[derive(Default)]
pub struct Enc {
    /// Those the server listed on this connection: of others nothing can be
    /// asked yet.
    here: HashSet<String>,
    trouble: Option<Trouble>,
    pub(super) out: Option<Out>,
    /// Devices of one's own the person was not told of yet.
    pub(super) fresh: Vec<Gadget>,
    /// What the open one is called, to say it when it is gone.
    pub(super) open_name: String,
    /// One that was asked for, by the action that makes it: opened once it
    /// is there, unless the person went elsewhere meanwhile.
    making: Option<(String, String)>,
    /// What was typed as an edit, by its message: it waits in the core, and
    /// may come back.
    edits: HashMap<String, (String, String)>,
    /// Channels that are broken: read again once they are not.
    broken: HashSet<String>,
    /// Channels read since more was unread there than was looked through.
    read: HashSet<String>,
    /// A device that is being taken off the list: back, if that is refused.
    removing: Option<Gadget>,
    /// When the connection is begun again.
    anew: Option<Instant>,
}

impl Enc {
    /// A connection begins: what the one before it said is over. Gives back
    /// the edits that were on their way.
    pub(super) fn begin(&mut self) -> Vec<(String, String, String)> {
        self.here.clear();
        self.trouble = None;
        self.out = None;
        self.making = None;
        self.removing = None;
        self.anew = None;
        self.edits
            .drain()
            .map(|(id, (channel, text))| (channel, id, text))
            .collect()
    }

    pub(super) fn editing(&mut self, channel: &str, id: &str, text: &str) {
        if is_enc_channel(channel) && self.edits.len() < MAX_EDITS {
            let kept = (channel.to_owned(), text.to_owned());
            self.edits.insert(id.to_owned(), kept);
        }
    }

    /// The person picks a channel: one that is still being made does not take
    /// its place.
    pub(super) fn picked(&mut self) {
        self.making = None;
    }

    pub(super) fn was_read(&mut self, channel: &str) {
        if is_enc_channel(channel) {
            self.read.insert(channel.to_owned());
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Is {
    Open,
    Waiting,
    Keeper,
    Unproven,
    Broken,
    Closed,
    Off,
}

/// How an encrypted channel stands for whoever looks at it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standing {
    pub is: Is,
    /// What is written can go, now or soon.
    pub writes: bool,
    /// What is said of it; nothing where all is well.
    pub text: Option<String>,
}

impl Server {
    /// How the channel stands; `None` for one that is not encrypted, which
    /// its id alone says, whatever the server calls it.
    pub fn standing(&self, channel: &str) -> Option<Standing> {
        if !is_enc_channel(channel) {
            return None;
        }
        let say = |is, text: String| {
            Some(Standing {
                is,
                writes: false,
                text: Some(text),
            })
        };
        let may = |c: &schatter_core::wire::Channel| c.can("view");
        let Some(state) = self
            .state
            .as_ref()
            .filter(|s| s.channel(channel).is_some_and(may))
        else {
            return say(Is::Closed, self.closed_words());
        };
        if let Some(why) = self.enc.trouble {
            return say(Is::Off, trouble_words(why));
        }
        if !self.has("mls") {
            return say(Is::Off, t("encrypted.off"));
        }
        let access = state.encrypted(channel).map(|e| &e.access);
        match (self.enc.out, access) {
            // One too many is not taken, but stays in where it is in.
            (Some(Out::Full), Some(Access::Open)) | (None, _) => {}
            (Some(out), _) => return say(Is::Off, out.words()),
        }
        match access {
            Some(Access::Open) => Some(Standing {
                is: Is::Open,
                writes: true,
                text: None,
            }),
            Some(Access::Waiting { keeper: false }) => Some(Standing {
                is: Is::Waiting,
                writes: true,
                text: Some(t("encrypted.waiting")),
            }),
            Some(Access::Waiting { keeper: true }) => say(Is::Keeper, t("encrypted.waitingKeeper")),
            Some(Access::Unproven { strangers }) => {
                let names = strangers.iter().take(MAX_PEOPLE).map(|id| {
                    let name = cut(&state.name_of(id), 64);
                    format!("{name} ({})", super::chat::short_id(id))
                });
                let names = names.collect::<Vec<_>>().join(", ");
                say(
                    Is::Unproven,
                    tp("encrypted.strangers", &[("names", &names)]),
                )
            }
            Some(Access::Closed { .. }) => say(Is::Closed, t("encrypted.closed")),
            Some(Access::Broken { why }) => match why {
                Broken::SetBack => say(Is::Broken, t("encrypted.broken.setBack")),
                Broken::Rules => say(Is::Broken, t("encrypted.broken.rules")),
                Broken::Split => say(Is::Broken, t("encrypted.broken.split")),
                Broken::Full => say(Is::Broken, t("encrypted.broken.full")),
                Broken::Storage => say(Is::Off, trouble_words(Trouble::Storage)),
            },
            None => say(Is::Waiting, t("encrypted.waiting")),
        }
    }

    fn closed_words(&self) -> String {
        t(match self.can_manage() {
            true => "encrypted.closedAdmin",
            false => "encrypted.closed",
        })
    }

    /// Whether there is a line to write in for this channel or conversation.
    pub fn writes_in(&self, channel: &str) -> bool {
        let c = self.state.as_ref().and_then(|s| s.channel(channel));
        !self.timed_out()
            && (self.dm_peer(channel).is_some() || c.is_some_and(|c| c.can("send")))
            && self.standing(channel).is_none_or(|s| s.writes)
    }

    /// Whether what is written there can be asked for: every other channel's
    /// can. An encrypted one's once the server listed it on this connection,
    /// and where this device is in it or about to be.
    pub fn readable(&self, channel: &str) -> bool {
        let access = || Some(&self.state.as_ref()?.encrypted(channel)?.access);
        !is_enc_channel(channel)
            || self.enc.here.contains(channel)
                && !matches!(access(), None | Some(Access::Closed { .. }))
    }

    /// The channel that is open is an encrypted one and not there any more:
    /// what is said of it, in its place.
    pub fn left(&self) -> Option<String> {
        let id = self.selected.as_deref().filter(|c| is_enc_channel(c))?;
        let state = self.state.as_ref()?;
        if state.channel(id).is_some() {
            return None;
        }
        // A server lists none of them to a device it does not take.
        if let Some(out) = self.enc.out {
            return Some(out.words());
        }
        let e = state.encrypted(id);
        let known = e.map_or("", |e| e.name.as_str());
        let name = [known, self.enc.open_name.as_str()]
            .into_iter()
            .find(|n| !n.is_empty())
            .map_or_else(|| cut_start(id), |n| cut(n, 64));
        let key = match e.is_some_and(|e| e.missing) {
            true => "encrypted.missing",
            false => "encrypted.left",
        };
        Some(tp(key, &[("name", &name)]))
    }

    /// Whether `@everyone` can be called in an encrypted channel: by its
    /// keepers, and by moderators and above.
    pub fn calls_all(&self, channel: &str) -> bool {
        self.role() >= Role::Mod || self.encrypted(channel).is_some_and(|e| e.keeper)
    }

    /// Lets go of the log of a channel that is repaired: a server that was set
    /// back gives the numbers of messages it lost to new ones, and the lost
    /// ones, still in the log, would be called put there later.
    fn repaired(&mut self, e: &Encrypted) {
        if matches!(e.access, Access::Broken { .. }) {
            self.enc.broken.insert(e.channel.clone());
        } else if e.access == Access::Open && self.enc.broken.remove(&e.channel) {
            self.paging = None;
            if let Some(state) = &mut self.state {
                state.clear_log(&e.channel);
            }
        }
    }

    fn encrypted(&self, channel: &str) -> Option<&Encrypted> {
        self.state.as_ref()?.encrypted(channel)
    }

    /// Whether more mentions may wait there than are counted.
    pub fn more_mentions(&self, channel: &str) -> bool {
        let more = |s: &State| s.more_mentions(channel);
        self.state.as_ref().is_some_and(more) && !self.enc.read.contains(channel)
    }
}

/// The start of an id, for a channel whose name nobody knows.
fn cut_start(id: &str) -> String {
    id.chars().take(8).collect()
}

fn own_full() -> String {
    tp("encrypted.ownFull", &[("count", &MAX_OWN.to_string())])
}

fn trouble_words(why: Trouble) -> String {
    t(match why {
        Trouble::Locked => "native.encrypted.locked",
        Trouble::InUse => "native.encrypted.inUse",
        Trouble::Storage => "native.encrypted.storage",
    })
}

/// What stands instead of a message that is not shown: in an encrypted
/// channel why, in a conversation that it is so.
pub fn shut_text(why: Option<Shut>) -> String {
    t(match why {
        None => "chat.sealed.shut",
        Some(Shut::Wait) => "encrypted.waiting",
        Some(Shut::NoKey) => "encrypted.shut.noKey",
        Some(Shut::Split) => "encrypted.shut.split",
        Some(Shut::Author) => "encrypted.shut.author",
        Some(Shut::Old) => "encrypted.shut.old",
        Some(Shut::Form) => "encrypted.shut.form",
        Some(Shut::Damaged) => "encrypted.shut.damaged",
    })
}

fn kind_name(kind: &str) -> String {
    t(match kind {
        "web" => "encrypted.kind.web",
        "desktop" => "encrypted.kind.desktop",
        "android" => "encrypted.kind.android",
        "bot" => "encrypted.kind.bot",
        _ => "encrypted.kind.native",
    })
}

/// What happened in a channel, in words.
pub fn line_text(state: &State, what: &What) -> String {
    let name = |id: &String| cut(&state.name_of(id), 64);
    let names = |ids: &[String]| ids.iter().map(name).collect::<Vec<_>>().join(", ");
    match what {
        What::LetIn { by, who } => tp(
            "encrypted.line.letIn",
            &[("name", &name(by)), ("who", &names(who))],
        ),
        What::TakenOut { who, .. } => tp("encrypted.line.takenOut", &[("who", &names(who))]),
        What::Device { user, kind } => tp(
            "encrypted.line.device",
            &[("name", &name(user)), ("kind", &kind_name(kind))],
        ),
        What::DeviceGone { user, kind } => tp(
            "encrypted.line.deviceGone",
            &[("name", &name(user)), ("kind", &kind_name(kind))],
        ),
        What::Keeper { by, who } => tp(
            "encrypted.line.keeper",
            &[("name", &name(by)), ("who", &name(who))],
        ),
        What::KeeperGone { who } => tp("encrypted.line.keeperGone", &[("who", &name(who))]),
        What::Restarted { by } => tp("encrypted.line.restarted", &[("name", &name(by))]),
        What::Missed => t("encrypted.missed"),
        What::Bad { user, by: Some(by) } => tp(
            "encrypted.bad",
            &[("name", &name(user)), ("who", &name(by))],
        ),
        What::Bad { user, by: None } => tp("encrypted.badNobody", &[("name", &name(user))]),
    }
}

/// What a refusal says: the session's own in words here, a server's as it
/// said it.
pub fn refusal(code: &str, message: &str) -> String {
    match code {
        "enc_closed" => t("encrypted.notNow"),
        "enc_no_key" => t("encrypted.noEdit"),
        "enc_late" => t("encrypted.noKeyCame"),
        "no_device" => t("encrypted.ownGone"),
        "device_copied" => t("encrypted.copied"),
        "enc_invalid" => t("chat.message.notSent"),
        "enc_not_now" | "enc_no_device" => t("encrypted.busy"),
        _ => message.to_owned(),
    }
}

// ------------------------------------------------------------ what comes in

impl Client {
    pub(super) fn ask_enc(&self, server: &str, channel: &str, ask: EncAsk) {
        self.send(Cmd::Enc {
            server: server.to_owned(),
            channel: channel.to_owned(),
            ask,
        });
    }

    /// What a server's frame means for encrypted channels, once the state has
    /// it. True: there is nothing else to do about it.
    pub(super) fn enc_frame(&mut self, key: &Key, frame: &Frame, tx: &mut Tx) -> bool {
        match frame {
            Frame::Ready(ready) => {
                if let Some(s) = self.server_mut(key) {
                    let here = ready.channels.iter().map(|c| c.id.clone());
                    s.enc.here = here.filter(|id| is_enc_channel(id)).collect();
                    for request in s.ask_for_sealed() {
                        self.send(Cmd::Request {
                            server: key.clone(),
                            request,
                        });
                    }
                }
            }
            Frame::Channel { channel } if is_enc_channel(&channel.id) => {
                if let Some(s) = self.server_mut(key) {
                    s.enc.here.insert(channel.id.clone());
                }
                self.enc_looked_at(key, &channel.id, tx);
            }
            Frame::ChannelDeleted { id } if is_enc_channel(id) => {
                if let Some(s) = self.server_mut(key) {
                    s.enc.here.remove(id);
                }
                self.enc_looked_at(key, id, tx);
            }
            Frame::Edited { id, .. } => {
                if let Some(s) = self.server_mut(key) {
                    s.enc.edits.remove(id);
                }
            }
            Frame::Acl { channel, lists } => {
                if let Some(Dialog::Readers(d)) = &mut self.dialog
                    && d.server == *key
                    && d.channel == *channel
                {
                    let on = lists.get("view").into_iter().flatten();
                    let on = on.filter_map(|s| s.strip_prefix("u:"));
                    d.listed = on.take(MAX_PEOPLE).map(str::to_owned).collect();
                }
            }
            Frame::Acted { id } => {
                let done = matches!(&self.dialog, Some(Dialog::Readers(d))
                    if d.server == *key && d.working.as_deref() == Some(id));
                if done {
                    if let Some(Dialog::Readers(d)) = &mut self.dialog {
                        d.working = None;
                        d.asked = None;
                        d.without.clear();
                    }
                    self.ask_readers();
                }
            }
            Frame::Encrypted(news) => {
                self.enc_news(key, news, tx);
                return true;
            }
            Frame::Error {
                code,
                message,
                reference: Some(id),
                ..
            } => return self.enc_refused(key, id, code, message, tx),
            _ => {}
        }
        false
    }

    fn enc_news(&mut self, key: &Key, news: &News, tx: &mut Tx) {
        match news {
            News::Channel(e) => {
                self.trace(|| {
                    let access = serde_json::to_string(&e.access).unwrap_or_default();
                    format!(
                        "encrypted {} {access} missing={} people={} code={}",
                        e.name,
                        e.missing,
                        e.readers.len(),
                        e.code
                    )
                });
                if let Some(s) = self.server_mut(key) {
                    s.repaired(e);
                }
                self.enc_looked_at(key, &e.channel, tx);
            }
            News::Line { channel, line } => {
                let state = self.server(key).and_then(|s| s.state.as_ref());
                let words = state.map(|s| line_text(s, &line.what));
                self.trace(|| format!("happened {}", words.unwrap_or_default()));
                self.enc_rows(key, channel);
            }
            News::Opened { channel, .. } => self.enc_rows(key, channel),
            News::Unread {
                channel,
                mentions,
                more,
            } => {
                self.trace(|| format!("unread mentions={mentions} more={more}"));
                if let Some(s) = self.server_mut(key) {
                    s.enc.read.remove(channel);
                }
            }
            News::Devices { devices, new } => {
                self.trace(|| format!("devices {} new={}", devices.len(), new.len()));
                let Some(s) = self.server_mut(key) else {
                    return;
                };
                let fresh = &mut s.enc.fresh;
                fresh.retain(|f| devices.iter().any(|d| d.key == f.key));
                for d in devices.iter().filter(|d| !d.here && new.contains(&d.key)) {
                    if fresh.len() < MAX_FRESH && fresh.iter().all(|f| f.key != d.key) {
                        fresh.push(d.clone());
                    }
                }
                // There is room now: this one says again that it is there.
                if s.enc.out == Some(Out::Full) && devices.len() <= MAX_OWN {
                    s.enc.anew = Some(Instant::now());
                }
            }
            News::NoDevice { channel, users } => {
                let Some(state) = self.server(key).and_then(|s| s.state.as_ref()) else {
                    return;
                };
                let words = users.iter().take(MAX_PEOPLE).map(|id| {
                    let name = cut(&state.name_of(id), 64);
                    tp("encrypted.noDevice", &[("name", &name)])
                });
                let words = words.collect::<Vec<_>>().join(" ");
                self.trace(|| format!("no device {words}"));
                match &mut self.dialog {
                    Some(Dialog::Readers(d)) if d.server == *key && d.channel == *channel => {
                        d.error = Some(words);
                    }
                    _ => self.say_on(Some(key), &words, true),
                }
            }
            News::Trouble { why } => {
                self.trace(|| format!("encrypted trouble {why:?}"));
                if let Some(s) = self.server_mut(key) {
                    s.enc.trouble = Some(*why);
                }
                self.rebuild();
            }
        }
    }

    /// The rows of an encrypted channel are others now, if it is on screen.
    fn enc_rows(&mut self, key: &str, channel: &str) {
        if self
            .rows_for
            .as_ref()
            .is_some_and(|(k, c)| k == key && c == channel)
        {
            self.rebuild();
        }
    }

    /// A channel stands otherwise than before: one that was just made is
    /// opened, and the open one's history asked for once it can be.
    fn enc_looked_at(&mut self, key: &Key, channel: &str, tx: &mut Tx) {
        let Some(s) = self.server_mut(key) else {
            return;
        };
        let made = s.enc.making.as_ref().is_some_and(|(_, c)| c == channel)
            && s.readable(channel)
            && s.state
                .as_ref()
                .is_some_and(|st| st.channel(channel).is_some());
        if made {
            s.enc.making = None;
        }
        let open = s.selected.as_deref() == Some(channel);
        if self.active.as_deref() != Some(key.as_str()) {
            return;
        }
        if made && !open {
            self.open_channel(channel.to_owned(), tx);
        } else if open {
            if self.server(key).is_some_and(|s| s.left().is_some()) {
                self.trace(|| format!("left {channel}"));
                self.editing = None;
                self.replying = None;
                self.mention = None;
            }
            self.select(channel.to_owned(), tx);
        }
    }

    /// A refusal that is about an encrypted channel. True: it was said.
    fn enc_refused(&mut self, key: &Key, id: &str, code: &str, message: &str, tx: &mut Tx) -> bool {
        let words = cut(&refusal(code, message), 200);
        if let Some(Dialog::Readers(d)) = &mut self.dialog
            && d.server == *key
            && d.working.as_deref() == Some(id)
        {
            d.working = None;
            // Who has no device was said by name already.
            if code != "enc_no_device" || d.error.is_none() {
                d.error = Some(words);
            }
            return true;
        }
        let Some(s) = self.server_mut(key) else {
            return true;
        };
        s.acting.remove(id);
        if s.enc.making.as_ref().is_some_and(|(act, _)| act == id) {
            s.enc.making = None;
            self.say_on(Some(key), &words, true);
            return true;
        }
        if let Some((channel, text)) = s.enc.edits.remove(id) {
            self.edit_refused(key, &channel, id, &text, words, tx);
            return true;
        }
        match (id, code) {
            ("mls_device", "full" | "no_device" | "device_copied") => {
                let out = match code {
                    "full" => Out::Full,
                    "device_copied" => Out::Copied,
                    _ => Out::Removed,
                };
                s.enc.out = Some(out);
                if let Some(state) = &mut s.state {
                    state.devices.retain(|d| !d.here);
                }
                self.trace(|| format!("device out {out:?}"));
                self.rebuild();
                true
            }
            ("mls_device_del", _) => {
                if let (Some(d), Some(state)) = (s.enc.removing.take(), &mut s.state) {
                    state.devices.push(d);
                }
                false
            }
            // The module's own, which it asks again by itself.
            _ => id.starts_with("mls_"),
        }
    }

    /// What was asked went out, or did not.
    pub(super) fn enc_asked(
        &mut self,
        key: &Key,
        channel: String,
        act: Result<Option<String>, String>,
        tx: &mut Tx,
    ) {
        if let (false, Ok(Some(act))) = (channel.is_empty(), &act) {
            if let Some(s) = self.server_mut(key) {
                s.enc.making = Some((act.clone(), channel.clone()));
            }
            return self.enc_looked_at(key, &channel, tx);
        }
        match &mut self.dialog {
            Some(Dialog::Readers(d)) if d.server == *key && d.working.is_some() => match act {
                Ok(act) => d.working = act,
                Err(why) => {
                    d.working = None;
                    d.error = Some(cut(&why, 200));
                }
            },
            _ => {
                if let Err(why) = act {
                    self.say_on(Some(key), &why, true);
                }
            }
        }
    }

    /// Once a second: a server that has room for this device now is connected
    /// to again, and says so.
    pub(super) fn enc_second(&mut self) {
        let due: Vec<Key> = self
            .servers
            .iter_mut()
            .filter_map(|s| {
                let due = s.enc.anew.take_if(|at| at.elapsed() >= ROOM);
                due.map(|_| s.key.clone())
            })
            .collect();
        for key in due {
            self.ask_enc(&key, "", EncAsk::Anew);
        }
    }

    // ------------------------------------------------------- who can read it

    pub(super) fn open_readers(&mut self, server: &str, channel: &str, tx: &mut Tx) {
        let d = Readers {
            server: server.to_owned(),
            channel: channel.to_owned(),
            query: TextEdit::new(""),
            asked: None,
            working: None,
            error: None,
            without: BTreeSet::new(),
            listed: Vec::new(),
        };
        self.open(Dialog::Readers(d), tx);
        self.ask_readers();
    }

    /// Asks for the server's list, which is for those who keep the channel
    /// and for admins.
    fn ask_readers(&self) {
        let Some(Dialog::Readers(d)) = &self.dialog else {
            return;
        };
        let may = |s: &Server| s.can_manage() || s.encrypted(&d.channel).is_some_and(|e| e.keeper);
        if self.server(&d.server).is_some_and(may) {
            self.send(Cmd::Request {
                server: d.server.clone(),
                request: Request::AclGet {
                    channel: d.channel.clone(),
                },
            });
        }
    }

    /// Something in the dialog was pressed and not only asked about.
    fn readers_go(&mut self, ask: EncAsk, tx: &mut Tx) {
        let Some(Dialog::Readers(d)) = &mut self.dialog else {
            return;
        };
        if d.working.is_some() {
            return;
        }
        d.error = None;
        let (server, channel) = (d.server.clone(), d.channel.clone());
        let listed = d.listed.clone();
        if ask == EncAsk::Leave {
            self.close(tx);
            return self.ask_enc(&server, &channel, ask);
        }
        let keeper = self
            .server(&server)
            .and_then(|s| s.encrypted(&channel))
            .is_some_and(|e| e.keeper);
        // Whoever is not in it has the server's list alone to take off from.
        let working = match &ask {
            EncAsk::TakeOut(users) if !keeper => {
                let stay = listed.iter().filter(|u| !users.contains(u));
                let list = Action::AclSet {
                    channel: channel.clone(),
                    perm: "view".into(),
                    subjects: Some(stay.map(|u| format!("u:{u}")).collect()),
                };
                self.act(&server, list, Acting::Other)
            }
            _ => {
                self.ask_enc(&server, &channel, ask);
                Some(String::new())
            }
        };
        if let Some(Dialog::Readers(d)) = &mut self.dialog {
            d.working = working;
        }
    }

    pub(super) fn readers_view(&self, d: &Readers, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let Some(s) = self.server(&d.server) else {
            return rune::el();
        };
        let Some(state) = &s.state else {
            return rune::el();
        };
        let me = state.me.id.as_str();
        let held = s.encrypted(&d.channel).filter(|e| !e.readers.is_empty());
        let keeper = held.is_some_and(|e| e.keeper);
        let busy = d.working.is_some();
        let name = |id: &str| cut(&state.name_of(id), 64);
        let press = |key: String, label: String, kind: Kind| {
            let b = parts::small_btn(key, label, kind, th);
            match busy {
                true => dialogs::faded(b, th),
                false => b,
            }
        };
        let ask = |key: String, what: Press, user: &str| {
            let user = user.to_owned();
            let b = press(key, t(what.words().1), Kind::Quiet);
            b.named(format!("{}: {}", t(what.words().1), name(&user)))
                .on_press_tx(move |s: &mut Client, tx| {
                    if let Some(Dialog::Readers(d)) = &mut s.dialog {
                        d.asked = Some((what, user.clone()));
                    }
                    tx.focus_when_shown("rd-go", true);
                })
        };
        // One person, what can be done about them, and the question asked.
        let person = |id: &str, words: El, does: Vec<El>| {
            let question = d.asked.as_ref().filter(|(_, u)| u == id);
            col()
                .key(format!("rd-{id}"))
                .gap(S2)
                .child(
                    row()
                        .center_y()
                        .flex_wrap()
                        .gap(S3)
                        .child(parts::avatar(
                            Face {
                                user: id,
                                name: &name(id),
                                picture: self.face(&d.server, id),
                                size: 32.0,
                                online: true,
                                speaking: false,
                                bot: state.is_bot(id),
                            },
                            th,
                        ))
                        .child(words.grow(1.0).min_w(160.0))
                        .child(row().gap(S1).flex_wrap().justify_end().children(does)),
                )
                .children(question.map(|(what, _)| {
                    // Who can be let in scroll in a list of their own.
                    let own = *what == Press::In
                        && !held.is_some_and(|e| e.waiting.iter().any(|w| w == id));
                    let list = match own {
                        true => "rd-others".to_owned(),
                        false => format!("rd-{}", self.dialog_opened),
                    };
                    self.readers_question(*what, id, busy, state, list)
                }))
        };
        let section = |title: String| col().gap(S2).child(parts::heading(title, th));

        let mut rest = col().gap(S4);
        rest = rest.children(
            d.error
                .as_ref()
                .map(|e| parts::error_text(e.clone(), th).key("rd-error")),
        );
        let mut inside: HashSet<&str> = HashSet::new();
        if let Some(e) = held {
            rest = rest.child(parts::hint(t("encrypted.readersWhy"), th));
            let keepers = e.readers.iter().filter(|r| r.keeper).count();
            rest = rest.child(parts::hint(
                t(match keepers {
                    0 => "encrypted.keeperNone",
                    _ => "encrypted.keeperWhy",
                }),
                th,
            ));
            if keeper && keepers == 1 {
                rest = rest.child(parts::hint(t("encrypted.keeperAlone"), th));
            }
            let mut people: Vec<&Reader> = e.readers.iter().collect();
            people.sort_by_cached_key(|r| (!r.keeper, name(&r.user).to_lowercase()));
            inside = people.iter().map(|r| r.user.as_str()).collect();
            let mut list = col().gap(S2);
            for r in &people {
                let id = r.user.as_str();
                let mut kinds: Vec<String> = r.devices.iter().map(|g| kind_name(&g.kind)).collect();
                kinds.sort();
                let words =
                    col()
                        .child(
                            row()
                                .center_y()
                                .gap(S2)
                                .child(parts::words(name(id), th.text).truncate().shrink())
                                .child(
                                    rune::text(super::chat::short_id(id))
                                        .font(TEXT_S.mono())
                                        .color(th.text_3)
                                        .nowrap()
                                        .key(format!("rd-id-{id}"))
                                        .help(id.to_owned()),
                                )
                                .children(r.keeper.then(|| {
                                    parts::small(t("encrypted.keeper"), th.text_2).nowrap()
                                })),
                        )
                        .child(parts::hint(
                            format!(
                                "{}: {}",
                                tn("encrypted.devices", r.devices.len() as i64, &[]),
                                kinds.join(", ")
                            ),
                            th,
                        ));
                let mut does = Vec::new();
                if keeper && !(r.keeper && keepers == 1) {
                    let label = t(match r.keeper {
                        true => "encrypted.keeperTake",
                        false => "encrypted.keeperMake",
                    });
                    let kept = e.readers.iter().filter(|k| k.keeper && k.user != id);
                    let mut now: Vec<String> = kept.map(|k| k.user.clone()).collect();
                    if !r.keeper {
                        now.push(id.to_owned());
                    }
                    let b = press(format!("rd-keep-{id}"), label.clone(), Kind::Quiet);
                    does.push(b.named(format!("{label}: {}", name(id))).on_press_tx(
                        move |s: &mut Client, tx| {
                            s.readers_go(EncAsk::Keepers(now.clone()), tx);
                        },
                    ));
                }
                if keeper && id != me {
                    does.push(ask(format!("rd-out-{id}"), Press::Out, id));
                } else if id == me && people.len() > 1 {
                    does.push(ask("rd-leave".into(), Press::Leave, id));
                }
                list = list.child(person(id, words, does));
            }
            rest = rest.child(list);
            let has = |kind: &str| {
                let all = e.readers.iter().flat_map(|r| &r.devices);
                all.into_iter().any(|g| g.kind == kind)
            };
            if has("web") {
                rest = rest.child(parts::hint(t("encrypted.browserWhy"), th));
            }
            if has("bot") || people.iter().any(|r| state.is_bot(&r.user)) {
                rest = rest.child(parts::hint(t("encrypted.botWhy"), th));
            }
            let code = e.code.clone();
            rest = rest.child(
                section(t("encrypted.code"))
                    .child(
                        row()
                            .center_y()
                            .gap(S2)
                            .flex_wrap()
                            .child(parts::selection_with_menu(
                                rune::text(e.code.clone())
                                    .font(TEXT_M.mono())
                                    .color(th.text),
                                "rd-code",
                                th,
                            ))
                            .child(
                                parts::small_btn(
                                    "rd-copy",
                                    t(match self.copied.as_deref() == Some("rd-copy") {
                                        true => "common.copied",
                                        false => "common.copy",
                                    }),
                                    Kind::Quiet,
                                    th,
                                )
                                .on_press_tx(
                                    move |s: &mut Client, tx| {
                                        tx.copy(code.clone());
                                        s.copied = Some("rd-copy".into());
                                    },
                                ),
                            ),
                    )
                    .child(parts::hint(t("encrypted.codeWhy"), th)),
            );
        } else {
            rest = rest.child(parts::hint(s.closed_words(), th));
        }

        // On the server's list, and not in the channel.
        let waiting: Vec<&String> = match held {
            Some(e) if keeper => e.waiting.iter().collect(),
            None if s.can_manage() => d.listed.iter().collect(),
            _ => Vec::new(),
        };
        if !waiting.is_empty() {
            let mut part = match keeper {
                true => {
                    section(t("encrypted.listed")).child(parts::hint(t("encrypted.listedWhy"), th))
                }
                false => section(t("encrypted.listedAdmin")),
            };
            for id in &waiting {
                let words = parts::words(name(id), th.text).truncate();
                let mut does = Vec::new();
                if keeper {
                    does.push(ask(format!("rd-in-{id}"), Press::In, id));
                }
                does.push(ask(format!("rd-off-{id}"), Press::Out, id));
                part = part.child(person(id, words, does));
            }
            rest = rest.child(part);
        }

        if let Some(e) = held.filter(|e| e.keeper && e.access == Access::Open) {
            let devices: usize = e.readers.iter().map(|r| r.devices.len()).sum();
            let mut part = section(t("encrypted.letInWho"));
            if e.readers.len() >= MAX_PEOPLE || devices >= MAX_DEVICES {
                let room = [
                    ("people", &*MAX_PEOPLE.to_string()),
                    ("devices", &*MAX_DEVICES.to_string()),
                ];
                part = part.child(parts::hint(tp("encrypted.full", &room), th));
            } else {
                let q = d.query.text.trim().to_lowercase();
                let mut others: Vec<_> = state
                    .members
                    .values()
                    .filter(|m| !inside.contains(m.id.as_str()) && !waiting.contains(&&m.id))
                    .filter(|m| !state.server.is_guest(m.role))
                    .filter(|m| m.name.to_lowercase().contains(&q))
                    .collect();
                others.sort_by_cached_key(|m| (!m.online, m.name.to_lowercase(), m.id.clone()));
                part = part.child(readers_search(&d.query, th));
                let none = others.is_empty();
                // Room for the ring around what has the keys.
                let mut list = col()
                    .key("rd-others")
                    .gap(S2)
                    .padding(S1)
                    .max_h(264.0)
                    .scroll(ScrollSpec::default());
                for m in others.into_iter().take(50) {
                    let words = parts::words(cut(&m.name, 64), th.text).truncate();
                    let b = ask(format!("rd-in-{}", m.id), Press::In, &m.id);
                    list = list.child(person(&m.id, words, vec![b]));
                }
                list = list.children(none.then(|| parts::hint(t("sidebar.dm.nobody"), th)));
                part = part.child(list);
            }
            rest = rest.child(part);
        }

        if let Some(e) = held.filter(|e| e.keeper && needs_repair(state, e)) {
            let mut part = section(t("encrypted.repair"))
                .key("rd-repair")
                .child(parts::hint(t("encrypted.repairWhy"), th));
            for r in e.readers.iter().filter(|r| r.user != me) {
                let id = r.user.clone();
                part = part.child(
                    parts::check(
                        format!("rd-without-{id}"),
                        tp("encrypted.repairWithout", &[("name", &name(&id))]),
                        d.without.contains(&id),
                        th,
                    )
                    .on_press(move |s: &mut Client| {
                        if let Some(Dialog::Readers(d)) = &mut s.dialog
                            && !d.without.remove(&id)
                        {
                            d.without.insert(id.clone());
                        }
                    }),
                );
            }
            let without: Vec<String> = d.without.iter().cloned().collect();
            let b = press("rd-repair-go".into(), t("encrypted.repair"), Kind::Primary);
            rest = rest.child(
                part.child(row().child(b.on_press_tx(move |s: &mut Client, tx| {
                    s.readers_go(EncAsk::Restart(without.clone()), tx)
                }))),
            );
        }
        self.scrolled("rd", self.title(t("encrypted.readers"), cx), rest)
    }

    /// What was pressed, asked once more, with what it means.
    fn readers_question(
        &self,
        what: Press,
        id: &str,
        busy: bool,
        state: &State,
        list: String,
    ) -> El {
        let th = &self.th;
        let (why, go) = what.words();
        let name = cut(&state.name_of(id), 64);
        let id = id.to_owned();
        let kind = match what {
            Press::In => Kind::Primary,
            Press::Out | Press::Leave => Kind::Danger,
        };
        let b = parts::small_btn("rd-go", t(go), kind, th);
        question(tp(why, &[("name", &name)]), list, th).child(
            row()
                .justify_end()
                .gap(S2)
                .child(
                    parts::small_btn("rd-cancel", t("common.cancel"), Kind::Quiet, th).on_press(
                        |s: &mut Client| {
                            if let Some(Dialog::Readers(d)) = &mut s.dialog {
                                d.asked = None;
                            }
                        },
                    ),
                )
                .child(match busy {
                    true => dialogs::faded(b, th),
                    false => b.on_press_tx(move |s: &mut Client, tx| {
                        let one = vec![id.clone()];
                        let ask = match what {
                            Press::In => EncAsk::LetIn(one),
                            Press::Out => EncAsk::TakeOut(one),
                            Press::Leave => EncAsk::Leave,
                        };
                        s.readers_go(ask, tx);
                    }),
                }),
        )
    }

    // ------------------------------------------------------- one's devices

    /// One's own devices on each server with encrypted channels, in the
    /// profile.
    pub(super) fn devices_sections(&self, asked: Option<&(Key, String)>) -> Vec<El> {
        let with = |s: &&Server| s.status == ConnStatus::Online && s.has("mls");
        let servers: Vec<&Server> = self.servers.iter().filter(with).collect();
        let several = servers.len() > 1;
        servers
            .into_iter()
            .filter_map(|s| self.devices_section(s, several, asked))
            .collect()
    }

    fn devices_section(
        &self,
        s: &Server,
        several: bool,
        asked: Option<&(Key, String)>,
    ) -> Option<El> {
        let th = &self.th;
        let state = s.state.as_ref()?;
        let mut title = t("encrypted.own");
        if several {
            title = format!("{title} · {}", s.name());
        }
        let count = MAX_OWN.to_string();
        let mut part = col()
            .key(format!("set-devices-{}", s.key))
            .gap(S2)
            .child(parts::heading(title, th))
            .child(parts::hint(
                tp("encrypted.ownWhy", &[("count", &count)]),
                th,
            ));
        if let Some(why) = s.enc.trouble {
            part = part.child(parts::error_text(trouble_words(why), th));
        }
        match s.enc.out {
            Some(Out::Full) => part = part.child(parts::error_text(own_full(), th)),
            Some(out @ (Out::Removed | Out::Copied)) => {
                let key = s.key.clone();
                part = part.child(parts::error_text(out.words(), th)).child(
                    row().child(
                        parts::small_btn("set-dev-again", t("encrypted.ownAgain"), Kind::Plain, th)
                            .on_press(move |s: &mut Client| {
                                s.ask_enc(&key, "", EncAsk::Renew);
                            }),
                    ),
                );
            }
            None => {}
        }
        let mut devices: Vec<&Gadget> = state.devices.iter().take(64).collect();
        devices.sort_by_key(|d| (!d.here, std::cmp::Reverse(d.ts)));
        for d in devices {
            let date = |key: &str, ms: i64| tp(key, &[("date", &time::date(ms))]);
            let about = match (d.here, d.seen) {
                (true, _) => t("encrypted.ownThis"),
                (false, Some(seen)) => date("encrypted.ownSeen", seen),
                (false, None) => date("encrypted.ownSince", d.ts),
            };
            let label = format!("{} {}", kind_name(&d.kind), super::chat::short_id(&d.key));
            let (key, device) = (s.key.clone(), d.key.clone());
            let remove = (!d.here).then(|| {
                parts::small_btn(
                    format!("set-dev-remove-{}", d.key),
                    t("common.remove"),
                    Kind::Quiet,
                    th,
                )
                .named(format!("{}: {label}", t("encrypted.ownRemove")))
                .on_press_tx(move |s: &mut Client, tx| {
                    if let Some(Dialog::Settings(d)) = &mut s.dialog {
                        d.device = Some((key.clone(), device.clone()));
                    }
                    tx.focus_when_shown("set-dev-go", true);
                })
            });
            part = part.child(
                row()
                    .key(format!("set-dev-{}", d.key))
                    .center_y()
                    .gap(S2)
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .child(
                                row()
                                    .center_y()
                                    .gap(S2)
                                    .child(parts::words(kind_name(&d.kind), th.text))
                                    .child(
                                        rune::text(super::chat::short_id(&d.key))
                                            .font(TEXT_S.mono())
                                            .color(th.text_3)
                                            .key(format!("set-dev-id-{}", d.key))
                                            .help(d.key.clone()),
                                    ),
                            )
                            .child(parts::hint(about, th)),
                    )
                    .children(remove),
            );
            if asked.is_some_and(|(k, a)| *k == s.key && *a == d.key) {
                part = part.child(self.device_question(s.key.clone(), d.key.clone()));
            }
        }
        Some(part)
    }

    fn device_question(&self, key: Key, device: String) -> El {
        let th = &self.th;
        let tab = super::settings::Tab::Profile as u8;
        let page = format!("set-page-{}-{tab}", self.dialog_opened);
        let put_away = |s: &mut Client| {
            if let Some(Dialog::Settings(d)) = &mut s.dialog {
                d.device = None;
            }
        };
        question(t("encrypted.ownRemoveWhy"), page, th).child(
            row()
                .justify_end()
                .gap(S2)
                .child(
                    parts::small_btn("set-dev-cancel", t("common.cancel"), Kind::Quiet, th)
                        .on_press(put_away),
                )
                .child(
                    parts::small_btn("set-dev-go", t("encrypted.ownRemove"), Kind::Danger, th)
                        .on_press(move |s: &mut Client| {
                            put_away(s);
                            s.remove_device(&key, &device);
                        }),
                ),
        )
    }

    /// A device of one's own is taken off the list. The server answers only
    /// where it refuses: then it comes back.
    fn remove_device(&mut self, key: &Key, device: &str) {
        self.trace(|| format!("device removed {device}"));
        if let Some(s) = self.server_mut(key) {
            if let Some(state) = &mut s.state
                && let Some(at) = state.devices.iter().position(|d| d.key == device)
            {
                s.enc.removing = Some(state.devices.remove(at));
            }
            if s.enc.out == Some(Out::Full) {
                s.enc.anew = Some(Instant::now());
            }
        }
        self.ask_enc(key, "", EncAsk::RemoveDevice(device.to_owned()));
    }

    /// New devices of one's own, said on top of the window on every other: it
    /// may be somebody else's hand.
    pub(super) fn fresh_devices(&self) -> Vec<El> {
        let th = &self.th;
        let several = self.servers.len() > 1;
        let all = self
            .servers
            .iter()
            .flat_map(|s| s.enc.fresh.iter().map(move |d| (s, d)));
        all.take(4)
            .map(|(s, d)| {
                let kind = kind_name(&d.kind);
                let mut title = tp("encrypted.ownNew", &[("kind", &kind)]);
                if several {
                    title = format!("{title} · {}", s.name());
                }
                let (k, dev) = (s.key.clone(), d.key.clone());
                let (k2, dev2) = (k.clone(), dev.clone());
                parts::float(true, th)
                    .key(format!("new-device-{}", d.key))
                    .role("alert")
                    .label(title.clone())
                    .child(
                        col()
                            .gap(S2)
                            .py(S3)
                            .px(S4)
                            .child(
                                rune::text(title)
                                    .font(weight(TEXT_M, MEDIUM))
                                    .color(th.text)
                                    .wrap(),
                            )
                            .child(parts::hint(t("encrypted.ownNewWhy"), th))
                            .child(
                                row()
                                    .justify_end()
                                    .gap(S2)
                                    .child(
                                        parts::small_btn(
                                            format!("new-device-look-{}", d.key),
                                            t("encrypted.own"),
                                            Kind::Plain,
                                            th,
                                        )
                                        .on_press_tx(
                                            move |s: &mut Client, tx| {
                                                s.saw_device(&k, &dev);
                                                s.open_own_devices(tx);
                                            },
                                        ),
                                    )
                                    .child(
                                        parts::small_btn(
                                            format!("new-device-dismiss-{}", d.key),
                                            t("sidebar.dismiss"),
                                            Kind::Quiet,
                                            th,
                                        )
                                        .on_press(move |s: &mut Client| s.saw_device(&k2, &dev2)),
                                    ),
                            ),
                    )
            })
            .collect()
    }

    fn saw_device(&mut self, key: &str, device: &str) {
        if let Some(s) = self.server_mut(key) {
            s.enc.fresh.retain(|d| d.key != device);
        }
    }

    pub(super) fn open_own_devices(&mut self, tx: &mut Tx) {
        self.last_settings_tab = super::settings::Tab::Profile;
        let d = super::settings::SettingsDialog::new(self);
        self.open(Dialog::Settings(d), tx);
    }

    // ------------------------------------------------------- on the way

    /// The channels that went missing, on top of the list, until the person
    /// lets go of each.
    pub(super) fn missing_view(&self, s: &Server) -> Vec<El> {
        let th = &self.th;
        let Some(state) = &s.state else {
            return Vec::new();
        };
        // To a device it does not take the server lists none: said here, or
        // they would be gone without a word.
        let out = s.enc.out.map(|out| {
            col()
                .key("enc-out")
                .role("alert")
                .gap(S2)
                .mb(S3)
                .padding(S3)
                .radius(RADIUS_S)
                .fill(th.danger_soft)
                .child(parts::small(out.words(), th.text).wrap())
                .child(
                    row().ml(-S3).child(
                        parts::small_btn("enc-out-own", t("encrypted.own"), Kind::Quiet, th)
                            .on_press_tx(|s: &mut Client, tx| s.open_own_devices(tx)),
                    ),
                )
        });
        let missing = state.missing().filter(|_| out.is_none());
        let missing = missing.take(MAX_PEOPLE).map(|e| {
            let name = match e.name.is_empty() {
                true => cut_start(&e.channel),
                false => cut(&e.name, 64),
            };
            let (key, channel, called) = (s.key.clone(), e.channel.clone(), name.clone());
            col()
                .key(format!("missing-{}", e.channel))
                .role("alert")
                .gap(S2)
                .mb(S3)
                .padding(S3)
                .radius(RADIUS_S)
                .fill(th.danger_soft)
                .child(parts::small(tp("encrypted.missing", &[("name", &name)]), th.text).wrap())
                .child(
                    // Its words stand where the ones above do.
                    row().ml(-S3).child(
                        parts::small_btn(
                            format!("missing-forget-{}", e.channel),
                            t("encrypted.missingForget"),
                            Kind::Quiet,
                            th,
                        )
                        .on_press_tx(move |s: &mut Client, tx| {
                            let confirm = dialogs::Confirm {
                                title: t("encrypted.missingForget"),
                                body: tp("encrypted.missingForgetWhy", &[("name", &called)]),
                                action: t("encrypted.missingForget"),
                                danger: true,
                                then: dialogs::Then::ForgetChannel {
                                    server: key.clone(),
                                    channel: channel.clone(),
                                },
                            };
                            s.open(Dialog::Confirm(confirm), tx);
                        }),
                    ),
                )
        });
        let missing: Vec<El> = missing.collect();
        out.into_iter().chain(missing).collect()
    }

    /// What stands in the place of an open encrypted channel that is gone.
    pub(super) fn left_view(&self, words: String) -> El {
        let out = self.active_server().is_some_and(|s| s.enc.out.is_some());
        let own = || {
            parts::small_btn("enc-own", t("encrypted.own"), Kind::Plain, &self.th)
                .on_press_tx(|s: &mut Client, tx| s.open_own_devices(tx))
        };
        col()
            .gap(S3)
            .key("encrypted-left")
            .role("alert")
            .grow(1.0)
            .center()
            .padding(S5)
            .child(
                parts::hint(words, &self.th)
                    .align(rune::Align::Center)
                    .max_w(480.0),
            )
            .children(out.then(own))
    }

    /// How an encrypted channel stands, over the line to write in or in its
    /// place, with what can be done about it.
    pub(super) fn standing_view(&self, key: &str, channel: &str, stands: &Standing) -> Option<El> {
        let th = &self.th;
        let words = stands.text.clone()?;
        let s = self.server(key)?;
        let keeper = s.encrypted(channel).is_some_and(|e| e.keeper);
        let readers = |id: &str, words: &str, kind: Kind| {
            let (k, c) = (key.to_owned(), channel.to_owned());
            parts::small_btn(id, t(words), kind, th)
                .on_press_tx(move |s: &mut Client, tx| s.open_readers(&k, &c, tx))
        };
        let access = s.encrypted(channel).map(|e| &e.access);
        let mut does = Vec::new();
        match stands.is {
            Is::Unproven => {
                // To look is the strong one: the press made without thinking is
                // then not the yes. That is for those named here alone.
                does.push(readers("enc-look", "encrypted.readers", Kind::Primary));
                let shown = match access {
                    Some(Access::Unproven { strangers }) => strangers.clone(),
                    _ => Vec::new(),
                };
                let (k, c) = (key.to_owned(), channel.to_owned());
                does.push(
                    parts::small_btn("enc-fine", t("encrypted.strangersFine"), Kind::Plain, th)
                        .on_press(move |s: &mut Client| {
                            s.ask_enc(&k, &c, EncAsk::Accept(shown.clone()));
                        }),
                );
            }
            Is::Broken if keeper => {
                does.push(readers("enc-repair", "encrypted.repair", Kind::Plain))
            }
            Is::Off if s.enc.out.is_some() => does.push(
                parts::small_btn("enc-own", t("encrypted.own"), Kind::Plain, th)
                    .on_press_tx(|s: &mut Client, tx| s.open_own_devices(tx)),
            ),
            _ => {}
        }
        Some(
            row()
                .key("enc-state")
                .role("status")
                .center_y()
                .flex_wrap()
                .gap(S2)
                .mb(S2)
                .px(S4)
                .py(S3)
                .radius(RADIUS_S)
                .fill(th.surface_side)
                .child(
                    parts::words(words, th.text_2)
                        .wrap()
                        .grow(1.0)
                        .shrink()
                        .min_w(240.0),
                )
                .children(does),
        )
    }

    /// Where an encrypted channel begins for this device.
    pub(super) fn begin_view(&self, key: &str, channel: &str) -> El {
        let th = &self.th;
        let e = self.server(key).and_then(|s| s.encrypted(channel));
        let alone = e.is_some_and(|e| e.keeper && e.readers.len() == 1);
        let quiet = |key: &str| {
            parts::small(t(key), th.text_3)
                .wrap()
                .align(rune::Align::Center)
        };
        let (k, c) = (key.to_owned(), channel.to_owned());
        col()
            .w_full()
            .px(S5)
            .pt(S5)
            .pb(S4)
            .gap(S2)
            .items_center()
            .child(quiet("encrypted.begin"))
            .child(quiet("encrypted.trialWhy"))
            .children(alone.then(|| {
                parts::small_btn("enc-let-in", t("encrypted.letPeopleIn"), Kind::Plain, th)
                    .on_press_tx(move |s: &mut Client, tx| s.open_readers(&k, &c, tx))
            }))
    }

    // ----------------------------------------------------- making one

    /// The choice to make a new text channel an encrypted one, with what that
    /// means; nothing where the server has none.
    pub(super) fn encrypt_choice(&self, server: &str, on: bool) -> Option<El> {
        let th = &self.th;
        let s = self.server(server).filter(|s| s.can_encrypt())?;
        let label = row()
            .gap(S1)
            .child(parts::words(t("encrypted.make"), th.text_2))
            .child(parts::small(
                format!("({})", t("encrypted.trial")),
                th.text_3,
            ));
        let why = s.enc.trouble.map(trouble_words);
        let why = why.or_else(|| s.enc.out.map(Out::words));
        let mut part = col().gap(S2);
        if let Some(why) = why {
            let label = format!("{} ({})", t("encrypted.make"), t("encrypted.trial"));
            return Some(
                part.child(parts::check_disabled("dlg-encrypt", label, false, th))
                    .child(parts::hint(why, th)),
            );
        }
        part = part.child(parts::check_with("dlg-encrypt", label, on, th).on_press(
            |s: &mut Client| {
                if let Some(Dialog::CreateChannel(d)) = &mut s.dialog {
                    d.encrypt = !d.encrypt;
                }
            },
        ));
        if on {
            let told = [
                "encrypted.makeWhy",
                "encrypted.makePrice",
                "encrypted.makeNotYet",
                "encrypted.trialWhy",
                "encrypted.makeThen",
            ];
            part = part.child(
                col()
                    .key("dlg-encrypt-told")
                    .gap(S2)
                    .padding(S3)
                    .radius(RADIUS_S)
                    .fill(th.fill)
                    .children(told.map(|key| parts::small(t(key), th.text_2).wrap())),
            );
        }
        Some(part)
    }
}

impl Server {
    /// Whether an encrypted channel can be made here by this person.
    pub fn can_encrypt(&self) -> bool {
        self.can_manage() && self.has("mls") && self.has("act")
    }
}

/// Something went wrong that only beginning anew mends.
fn needs_repair(state: &State, e: &Encrypted) -> bool {
    match &e.access {
        Access::Broken {
            why: Broken::Full | Broken::Storage,
        } => false,
        Access::Broken { .. } => true,
        _ => {
            let lines = state.lines(&e.channel);
            lines.iter().any(|l| matches!(l.what, What::Bad { .. }))
        }
    }
}

/// What a press would do, in a box under what it is about, scrolled to in
/// `list`.
fn question(words: String, list: String, th: &Theme) -> El {
    col()
        .key("enc-question")
        .on_mount(move |_: &mut Client, tx| tx.scroll_center_in(list.clone(), "enc-question"))
        .role("alertdialog")
        .label(words.clone())
        .gap(S2)
        .padding(S3)
        .radius(RADIUS_S)
        .fill(th.fill)
        .child(parts::words(words, th.text).wrap())
}

fn readers_search(query: &TextEdit, th: &Theme) -> El {
    fn field(s: &mut Client) -> Option<&mut TextEdit> {
        match &mut s.dialog {
            Some(Dialog::Readers(d)) => Some(&mut d.query),
            _ => None,
        }
    }
    parts::input(
        rune::text_input(query, TEXT_M)
            .key("rd-search")
            .single_line()
            .placeholder(t("sidebar.dm.search"), th.text_3)
            .label(t("encrypted.letInWho"))
            .on_edit(rune::edit_access(|s: &mut Client| s.edit(field)))
            .on_input_change(|s: &mut Client, _tx| {
                parts::cap(s.edit(field), 64);
            }),
        th,
    )
}

/// What a keeper, or whoever leaves, presses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    In,
    Out,
    Leave,
}

impl Press {
    /// What it means, and what it is called.
    fn words(self) -> (&'static str, &'static str) {
        match self {
            Press::In => ("encrypted.letInWhy", "encrypted.letIn"),
            Press::Out => ("encrypted.takeOutWhy", "encrypted.takeOut"),
            Press::Leave => ("encrypted.leaveWhy", "encrypted.leave"),
        }
    }
}

/// Who can read an encrypted channel (`Readers.svelte`).
pub struct Readers {
    pub server: Key,
    pub channel: String,
    query: TextEdit,
    /// What was pressed and is asked about, with whom.
    asked: Option<(Press, String)>,
    /// A press is on its way: the id of its answer, empty until that is known.
    working: Option<String>,
    error: Option<String>,
    /// Whom a repair leaves out.
    without: BTreeSet<String>,
    /// Who is on the server's list, as it last said.
    listed: Vec<String>,
}

/// The lock of an encrypted channel, in the accent.
pub fn lock(size: f32, th: &Theme) -> El {
    icon("lock", size, th.accent)
}

#[cfg(test)]
mod tests {
    use schatter_core::wire::{Ended, Line, Ready};
    use serde_json::json;

    use super::*;

    const C: &str = "0123456789abcdef0123456789abcdef";

    fn user(n: u8) -> String {
        format!("{n:064x}")
    }

    /// What a server says: `can`: what one may in the encrypted channel, if it
    /// is listed.
    fn ready(role: &str, can: Option<&[&str]>) -> Ready {
        let general = json!({"id": "general", "name": "general", "kind": "text",
            "can": ["view", "send", "react"]});
        let secret = can.map(|can| json!({"id": C, "name": "secret", "kind": "text", "can": can}));
        let channels: Vec<_> = std::iter::once(general).chain(secret).collect();
        serde_json::from_value(json!({
            "me": {"id": user(1), "name": "Mo", "role": role},
            "server": {"id": user(9), "name": "S", "features": ["mls", "act", "reply", "read"]},
            "members": [{"id": user(1), "name": "Mo", "role": role},
                {"id": user(2), "name": "Ada", "role": "member"}],
            "channels": channels,
        }))
        .unwrap()
    }

    const ALL: &[&str] = &["view", "send", "react"];

    fn server(role: &str, can: Option<&[&str]>) -> Server {
        let mut s = Server::new("https://s".into(), String::new());
        s.take_ready(ready(role, can));
        s
    }

    fn held(access: Access) -> Encrypted {
        Encrypted {
            channel: C.into(),
            name: "secret".into(),
            access,
            missing: false,
            readers: vec![Reader {
                user: user(1),
                keeper: true,
                devices: Vec::new(),
            }],
            code: "1".into(),
            keeper: true,
            waiting: Vec::new(),
            repair: Vec::new(),
            reads_from: None,
        }
    }

    fn tell(s: &mut Server, news: News) {
        let state = s.state.as_mut().unwrap();
        state.apply(&Frame::Encrypted(Box::new(news)));
    }

    fn stands(s: &mut Server, access: Access) -> Standing {
        tell(s, News::Channel(held(access)));
        s.standing(C).unwrap()
    }

    /// There is a line to write in where what is written can go out sealed,
    /// and nowhere else.
    #[test]
    fn a_line_to_write_in_is_there_only_where_it_can_go_out() {
        let mut s = server("member", Some(ALL));
        assert_eq!(s.standing("general"), None);
        assert!(s.writes_in("general") && !s.writes_in(C));
        assert_eq!(s.standing(C).unwrap().is, Is::Waiting);

        let open = stands(&mut s, Access::Open);
        assert_eq!((open.is, open.writes, open.text), (Is::Open, true, None));
        assert!(s.writes_in(C));
        let wait = stands(&mut s, Access::Waiting { keeper: false });
        assert!(wait.writes && wait.text.is_some());
        let strangers = vec![user(2)];
        let broken = |why| Access::Broken { why };
        let why = Some(Ended::Left);
        for (access, is) in [
            (Access::Waiting { keeper: true }, Is::Keeper),
            (Access::Unproven { strangers }, Is::Unproven),
            (broken(Broken::SetBack), Is::Broken),
            (broken(Broken::Rules), Is::Broken),
            (broken(Broken::Split), Is::Broken),
            (broken(Broken::Full), Is::Broken),
            (broken(Broken::Storage), Is::Off),
            (Access::Closed { why }, Is::Closed),
        ] {
            let now = stands(&mut s, access.clone());
            assert_eq!(now.is, is, "{access:?}");
            assert!(!now.writes && now.text.is_some(), "{access:?}");
            assert!(!s.writes_in(C), "{access:?}");
        }
        // The stranger is named with the start of their key.
        let strangers = vec![user(2)];
        let words = stands(&mut s, Access::Unproven { strangers }).text.unwrap();
        assert!(words.contains("Ada (0000·0000)"), "{words}");

        // Whatever the group says: not where the server, the disk or the list
        // of one's devices is in the way.
        stands(&mut s, Access::Open);
        s.enc.trouble = Some(Trouble::Locked);
        assert_eq!(s.standing(C).unwrap().is, Is::Off);
        s.enc.trouble = None;
        s.enc.out = Some(Out::Removed);
        assert!(!s.writes_in(C));
        s.enc.out = Some(Out::Copied);
        assert_eq!(s.standing(C).unwrap().text, Some(t("encrypted.copied")));
        assert!(!s.writes_in(C));
        s.enc.out = Some(Out::Full);
        assert!(s.writes_in(C), "it is in, and stays in");
        // Once the server lists none to it, that is what is said, and not that
        // they are missing.
        s.enc.out = Some(Out::Removed);
        s.selected = Some(C.into());
        s.state.as_mut().unwrap().channels.retain(|c| c.id != C);
        assert_eq!(s.left(), Some(t("encrypted.ownGone")));
        assert!(!s.writes_in(C));
        s.enc.begin();
        assert!(s.enc.out.is_none());
    }

    #[test]
    fn an_admin_outside_sees_that_they_are() {
        let s = server("admin", Some(&[]));
        let now = s.standing(C).unwrap();
        assert_eq!((now.is, now.writes), (Is::Closed, false));
        assert_eq!(now.text, Some(t("encrypted.closedAdmin")));
        assert!(!s.readable(C) && s.can_encrypt() && s.calls_all(C));
        let s = server("member", Some(&[]));
        assert_eq!(s.standing(C).unwrap().text, Some(t("encrypted.closed")));
        assert!(!s.can_encrypt() && !s.calls_all(C));
    }

    /// The rule that is easy to break: whoever types goes on typing nowhere,
    /// and not in a channel that is not encrypted.
    #[test]
    fn nothing_takes_the_place_of_an_encrypted_channel_that_went() {
        let mut s = server("member", None);
        s.settle_selected();
        assert_eq!(s.selected.as_deref(), Some("general"));
        assert_eq!(s.left(), None);

        let deleted = Frame::ChannelDeleted { id: C.into() };
        let gone = |s: &mut Server, missing: bool| {
            let why = Some(Ended::Deleted { by: user(2) });
            let access = match missing {
                true => Access::Waiting { keeper: false },
                false => Access::Closed { why },
            };
            let news = Encrypted {
                missing,
                ..held(access)
            };
            tell(s, News::Channel(news));
        };
        for missing in [true, false] {
            for how in ["a list without it", "deleted", "another connection"] {
                let mut s = server("member", Some(ALL));
                tell(&mut s, News::Channel(held(Access::Open)));
                s.selected = Some(C.into());
                s.settle_selected();
                assert!(s.writes_in(C) && s.left().is_none());
                match how {
                    "deleted" => {
                        s.state.as_mut().unwrap().apply(&deleted);
                        gone(&mut s, missing);
                    }
                    "another connection" => {
                        s.enc.begin();
                        s.take_ready(ready("member", None));
                        s.settle_selected();
                        // Not known to be gone yet, and still the open one.
                        assert_eq!(s.left(), None);
                        gone(&mut s, missing);
                        s.take_ready(ready("member", None));
                    }
                    _ => {
                        gone(&mut s, missing);
                        s.take_ready(ready("member", None));
                    }
                }
                s.settle_selected();
                assert_eq!(s.selected.as_deref(), Some(C), "{how}");
                assert!(!s.writes_in(C), "{how}");
                let words = s.left().expect(how);
                assert!(words.contains("secret"), "{words}");
            }
        }
        // One nobody here was ever in, and as somebody else: the same.
        let mut s = server("admin", Some(&[]));
        s.selected = Some(C.into());
        s.take_ready(ready("admin", None));
        s.settle_selected();
        assert!(s.left().is_some_and(|w| w.contains("01234567")));
        s.gone_to_as("somebody else");
        s.take_ready(ready("member", None));
        s.settle_selected();
        assert!(s.left().is_some() && !s.writes_in(C));
        // Any other channel that goes makes way for the first, as ever.
        s.selected = Some("elsewhere".into());
        s.settle_selected();
        assert_eq!(s.selected.as_deref(), Some("general"));
    }

    /// Of a channel the server has not listed on this connection nothing is
    /// asked: it would only refuse.
    #[test]
    fn history_is_asked_for_once_it_can_be_read() {
        let mut s = server("member", Some(ALL));
        assert!(s.readable("general") && !s.readable(C));
        tell(&mut s, News::Channel(held(Access::Open)));
        assert!(!s.readable(C), "not listed on this connection");
        s.enc.here.insert(C.into());
        assert!(s.readable(C));
        let why = Broken::SetBack;
        tell(&mut s, News::Channel(held(Access::Broken { why })));
        assert!(s.readable(C), "what there is can still be read");
        let why = None;
        tell(&mut s, News::Channel(held(Access::Closed { why })));
        assert!(!s.readable(C));
        s.enc.begin();
        assert!(!s.readable(C));
    }

    #[test]
    fn what_is_not_shown_says_why() {
        let all = [
            Shut::Wait,
            Shut::NoKey,
            Shut::Split,
            Shut::Author,
            Shut::Old,
            Shut::Form,
            Shut::Damaged,
        ];
        let words: HashSet<String> = all.into_iter().map(|w| shut_text(Some(w))).collect();
        assert_eq!(words.len(), all.len());
        assert!(!words.contains(&shut_text(None)));
        assert_eq!(refusal("enc_closed", "x"), t("encrypted.notNow"));
        assert_eq!(refusal("device_copied", "x"), t("encrypted.copied"));
        assert_eq!(refusal("forbidden", "No."), "No.");
    }

    #[test]
    fn a_channel_is_repaired_where_that_helps() {
        let mut s = server("member", Some(ALL));
        let needs = |s: &Server| {
            let state = s.state.as_ref().unwrap();
            needs_repair(state, state.encrypted(C).unwrap())
        };
        stands(&mut s, Access::Open);
        assert!(!needs(&s));
        let why = Broken::Full;
        stands(&mut s, Access::Broken { why });
        assert!(!needs(&s), "only a new channel helps");
        let why = Broken::Split;
        stands(&mut s, Access::Broken { why });
        assert!(needs(&s));
        stands(&mut s, Access::Open);
        let line = Line {
            at: 1,
            after: 0,
            epoch: None,
            what: What::Bad {
                user: user(2),
                by: None,
            },
        };
        let channel = C.to_owned();
        tell(&mut s, News::Line { channel, line });
        assert!(needs(&s));
    }

    #[test]
    fn what_a_server_lost_is_not_called_a_forgery_after_a_repair() {
        let mut s = server("member", Some(ALL));
        let tell_of = |s: &mut Server, access| {
            let e = held(access);
            tell(s, News::Channel(e.clone()));
            s.repaired(&e);
        };
        let logged = |s: &Server| {
            let log = s.state.as_ref().unwrap().log(C);
            log.is_some_and(|l| !l.messages.is_empty())
        };
        tell_of(&mut s, Access::Open);
        let m = json!({"seq": 7, "id": "a", "channel": C, "author": user(1),
            "content": "lost", "ts": 1, "at": 1, "sig": ""});
        let m = serde_json::from_value(m).unwrap();
        s.state.as_mut().unwrap().use_log(C);
        s.state.as_mut().unwrap().apply(&Frame::Message { m });
        let why = Broken::SetBack;
        tell_of(&mut s, Access::Broken { why });
        assert!(logged(&s), "until then it can still be read");
        tell_of(&mut s, Access::Waiting { keeper: false });
        assert!(logged(&s));
        tell_of(&mut s, Access::Open);
        assert!(!logged(&s));
    }

    /// A count that may be too low says so until the channel was read.
    #[test]
    fn more_may_call_than_was_counted() {
        let mut s = server("member", Some(ALL));
        stands(&mut s, Access::Open);
        let more = || News::Unread {
            channel: C.into(),
            mentions: 3,
            more: true,
        };
        tell(&mut s, more());
        assert!(s.more_mentions(C));
        s.enc.was_read(C);
        assert!(!s.more_mentions(C));
    }

    /// A window with one server, whose `channel` is open and has a log as full
    /// as it gets but for `less`, lines and closed messages among the others.
    fn window(
        name: &'static str,
        channel: &str,
        people: u32,
        less: u32,
    ) -> (Client, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("schatter-{name}-{}", std::process::id()));
        let store = std::sync::Arc::new(crate::store::Store::at(&dir).unwrap());
        let spec = rune::AppSpec::new(name, (900.0, 700.0), || unreachable!(), super::super::view);
        let start = super::super::Start {
            address: String::new(),
            invite: String::new(),
            name: "Mo".into(),
            gate: Default::default(),
            moved: None,
            set_aside: None,
        };
        let (net, _, _) = crate::net::ends();
        let app = rune::App::new(spec).handle();
        let (stage, players) = (Default::default(), Default::default());
        let mut c = Client::new(net, stage, players, store, user(1), start, false, app);
        let mut ready = ready("member", Some(ALL));
        let members = (1..=people).map(|n| {
            json!({"id": format!("{n:064x}"), "name": format!("Somebody {n}"), "role": "member"})
        });
        ready.members = serde_json::from_value(members.collect()).unwrap();
        let mut s = Server::new("https://s".into(), String::new());
        s.take_ready(ready);
        tell(&mut s, News::Channel(held(Access::Open)));
        s.state.as_mut().unwrap().use_log(channel);
        for n in 1..=2000 - less {
            s.state.as_mut().unwrap().apply(&message(channel, n));
            if n % 10 == 0 {
                tell(&mut s, line(n));
            }
        }
        s.selected = Some(channel.into());
        c.active = Some(s.key.clone());
        c.rows_for = Some((s.key.clone(), channel.into()));
        c.servers = vec![s];
        c.rebuild();
        (c, dir)
    }

    fn at<T: serde::de::DeserializeOwned>(epoch: u32) -> Option<T> {
        serde_json::from_value(json!({"generation": 1, "epoch": epoch})).ok()
    }

    /// The `n`th message; in an encrypted channel every ten are of an epoch,
    /// which the line after the last ten began, and some are closed.
    fn message(channel: &str, n: u32) -> Frame {
        let m = json!({"seq": n, "id": format!("m{n}"), "channel": channel,
            "author": format!("{:064x}", n / 3 % 100 + 1), "ts": n, "at": n, "sig": "",
            "content": format!("Message **{n}** for <@{:064x}>, with `words`.", n % 50 + 1)});
        let mut m: schatter_core::wire::Message = serde_json::from_value(m).unwrap();
        m.verified = true;
        if channel == C {
            (m.seal, m.epoch) = (schatter_core::Seal::Open, at((n - 1) / 10 + 1));
            if (23..26).contains(&(n % 100)) {
                (m.seal, m.shut) = (schatter_core::Seal::Shut, Some(Shut::NoKey));
            }
        }
        Frame::Message { m }
    }

    fn line(n: u32) -> News {
        let line = Line {
            at: i64::from(n),
            after: 0,
            epoch: at(n / 10 + 1),
            what: What::LetIn {
                by: user(1),
                who: vec![user(2)],
            },
        };
        let channel = C.to_owned();
        News::Line { channel, line }
    }

    /// Where only a message came, only its row is made; and the rows are then
    /// those that would have been made anew.
    #[test]
    fn a_message_leaves_the_rows_of_an_encrypted_channel_where_they_are() {
        let (mut c, dir) = window("rows", C, 120, 15);
        let of = |c: &Client, id: &str| {
            c.rows.iter().find_map(|r| match r {
                super::super::chat::Row::Msg(m) if m.id == id => Some(m.clone()),
                _ => None,
            })
        };
        let mut stayed = 0;
        for n in 1986..=2040u32 {
            let before = of(&c, "m1900").unwrap();
            let state = c.servers[0].state.as_mut().unwrap();
            state.apply(&message(C, n));
            c.rebuild_appended();
            stayed += u32::from(std::rc::Rc::ptr_eq(&before, &of(&c, "m1900").unwrap()));
            let quick = c.rows.clone();
            c.rebuild();
            assert!(*quick == *c.rows, "after message {n}");
            if n % 10 == 0 {
                tell(&mut c.servers[0], line(n));
                c.rebuild();
            }
        }
        // All but the first after a line, and some around the closed ones.
        assert!(stayed >= 40, "{stayed}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What one message that comes costs the window in the fullest log there is,
    /// with many names: printed, for an encrypted channel beside any other.
    /// `cargo test --release --bin schatter-native -- --ignored --nocapture a_message_that_comes`
    #[test]
    #[ignore = "a measurement, of use in a release build alone"]
    fn a_message_that_comes_costs_this_much() {
        for channel in ["general", C] {
            let (mut c, dir) = window("cost", channel, 5000, 0);
            let (mut quick, mut whole) = (Vec::new(), Vec::new());
            for n in 2001..=2200 {
                let state = c.servers[0].state.as_mut().unwrap();
                state.apply(&message(channel, n));
                let began = Instant::now();
                c.rebuild_appended();
                quick.push(began.elapsed());
                let began = Instant::now();
                c.rebuild();
                whole.push(began.elapsed());
            }
            quick.sort();
            whole.sort();
            println!(
                "{channel}: {} rows, for a message {:?} (nine of ten within {:?}), all of them {:?}",
                c.rows.len(),
                quick[100],
                quick[180],
                whole[100]
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
