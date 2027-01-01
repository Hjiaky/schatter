//! Encrypted channels: what a keeper and everybody else does in them, and how
//! they stand. The core does all of it (`core/src/enc.rs`); here a press gets
//! the id Kotlin gave it, and what is known of the channels is told whole
//! whenever it changed.

use std::collections::BTreeSet;
use std::time::Duration;

use schatter_core::State;
use schatter_core::wire::{Encrypted, Frame, Gadget, News, Trouble};
use schatter_core::{Error, Handle};
use schatter_proto::is_enc_channel;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use crate::bounds;
use crate::engine::{self, Worker, at_once, refusal};

/// The feature of a server that has such channels.
const FEATURE: &str = "mls";
/// Presses of one server that may wait for their answer.
const MAX_PRESSES: usize = 64;
/// Devices one's own taking back is remembered of, on one connection.
const MAX_GONE: usize = 64;
/// When a connection begins anew after a device was taken back, so that the
/// server has done that by then.
const ANEW: Duration = Duration::from_millis(500);

/// `id` comes back in the frame `acted`, or as `ref` of an `error`.
#[derive(Debug, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Cmd {
    /// Makes one, with this person alone in it. [`Update::Made`] says which.
    Create {
        server: String,
        id: String,
        name: String,
    },
    LetIn {
        server: String,
        id: String,
        channel: String,
        users: Vec<String>,
    },
    TakeOut {
        server: String,
        id: String,
        channel: String,
        users: Vec<String>,
    },
    /// Who the keepers are from now on, all of them.
    Keepers {
        server: String,
        id: String,
        channel: String,
        users: Vec<String>,
    },
    /// Begins a broken channel anew, without some.
    Repair {
        server: String,
        id: String,
        channel: String,
        without: Vec<String>,
    },
    Leave {
        server: String,
        id: String,
        channel: String,
    },
    /// The person looked at who is new, and it is right.
    Accept { server: String, channel: String },
    /// Lets go of one that is missing or closed, with all that could be read.
    Forget { server: String, channel: String },
    /// Takes back one of one's own devices.
    RemoveDevice { server: String, key: String },
}

#[derive(Debug, Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Update {
    /// The press `id` is to make `channel`.
    Made {
        server: String,
        id: String,
        channel: String,
    },
}

/// Why the server does not take this phone as a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Out {
    /// The person has as many as there can be.
    Full,
    /// It was taken back from another one.
    Removed,
}

/// What is known of the encrypted channels of a server.
#[derive(Debug, Serialize)]
pub struct View {
    pub channels: Vec<Shown>,
    /// One's own devices. Empty until the server has said which encrypted
    /// channels there are.
    pub devices: Vec<Gadget>,
    /// Those the person is to be told of.
    pub new: Vec<String>,
    /// Why there are none here.
    pub(crate) trouble: Option<Trouble>,
    pub(crate) out: Option<Out>,
}

#[derive(Debug, Serialize)]
pub struct Shown {
    #[serde(flatten)]
    pub is: Encrypted,
    /// More calls this person than the channel's `mentions` says.
    pub more: bool,
}

/// What a connection remembers for its encrypted channels.
#[derive(Default)]
pub(crate) struct Conn {
    /// Something of [`View`] changed since it was told.
    pub dirty: bool,
    /// Channels the core has said something of.
    channels: BTreeSet<String>,
    /// The core's id of a press, and Kotlin's.
    presses: Vec<(String, String)>,
    pub trouble: Option<Trouble>,
    out: Option<Out>,
    new: Vec<String>,
    /// Devices this person took back on this connection: the server tells
    /// only the other ones.
    gone: Vec<String>,
}

impl Conn {
    /// A connection begins, or ended: what was asked on the one before is
    /// answered by nobody.
    pub fn down(&mut self) {
        self.presses.clear();
        self.gone.clear();
        self.trouble = None;
        self.out = None;
        self.dirty = true;
    }

    pub fn view(&mut self, state: &State) -> View {
        self.channels.retain(|id| state.encrypted(id).is_some());
        let shown = self.channels.iter().filter_map(|id| {
            Some(Shown {
                is: state.encrypted(id)?.clone(),
                more: state.more_mentions(id),
            })
        });
        let gone = &self.gone;
        let devices = state.devices.iter().filter(|d| !gone.contains(&d.key));
        View {
            channels: bounds::fit(shown, bounds::ENCRYPTED),
            devices: bounds::fit(devices.cloned(), bounds::DEVICES),
            new: std::mem::take(&mut self.new),
            trouble: self.trouble,
            out: self.out,
        }
    }
}

/// A frame that is about encrypted channels alone, and that Kotlin is told
/// of in another way: as [`View`], in the log or as the message itself.
pub(crate) fn inside(frame: &Frame) -> bool {
    match frame {
        Frame::Encrypted(news) => !matches!(**news, News::NoDevice { .. }),
        Frame::Error {
            reference: Some(of),
            ..
        } => of == "mls_device",
        _ => false,
    }
}

/// What failed in the core, as a key of `client/src/locales` where it is
/// about encrypted channels.
pub(crate) fn why(e: &Error) -> String {
    match e {
        Error::NoDevice => "encrypted.notNow".to_owned(),
        Error::Unsealed => "encrypted.stopped".to_owned(),
        _ => e.to_string(),
    }
}

impl Worker {
    pub(crate) async fn encrypted_command(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Create { server, id, name } => {
                let mut made = None;
                self.press(&server, id.clone(), |h| {
                    at_once_of(h.create_encrypted(&name)).map(|(act, channel)| {
                        made = Some(channel);
                        act
                    })
                })
                .await;
                if let Some(channel) = made {
                    let update = Update::Made {
                        server,
                        id,
                        channel,
                    };
                    self.out.tell(engine::Update::Encrypted(update)).await;
                }
            }
            Cmd::LetIn {
                server,
                id,
                channel,
                users,
            } => {
                self.press(&server, id, |h| at_once_of(h.let_in(&channel, &users)))
                    .await;
            }
            Cmd::TakeOut {
                server,
                id,
                channel,
                users,
            } => {
                self.press(&server, id, |h| at_once_of(h.take_out(&channel, &users)))
                    .await;
            }
            Cmd::Keepers {
                server,
                id,
                channel,
                users,
            } => {
                self.press(&server, id, |h| {
                    at_once_of(h.name_keepers(&channel, &users))
                })
                .await;
            }
            Cmd::Repair {
                server,
                id,
                channel,
                without,
            } => {
                self.press(&server, id, |h| at_once_of(h.restart(&channel, &without)))
                    .await;
            }
            Cmd::Leave {
                server,
                id,
                channel,
            } => {
                self.press(&server, id, |h| at_once_of(h.leave_channel(&channel)))
                    .await;
            }
            Cmd::Accept { server, channel } => {
                if let Some(h) = self.handle(&server) {
                    let _ = at_once(h.accept(&channel));
                }
            }
            Cmd::Forget { server, channel } => {
                if let Some(h) = self.handle(&server) {
                    let _ = at_once(h.forget_channel(&channel));
                }
            }
            Cmd::RemoveDevice { server, key } => {
                let Some(h) = self.handle(&server) else {
                    return;
                };
                let done = at_once(h.remove_device(&key));
                let Some(conn) = self.conns.get_mut(&server) else {
                    return;
                };
                if done.is_ok() && conn.enc.gone.len() < MAX_GONE {
                    conn.enc.gone.push(key);
                    conn.enc.dirty = true;
                    // There is room now, and this one is taken once it says
                    // again that it is there.
                    if conn.enc.out == Some(Out::Full) {
                        conn.retry_at = Some(Instant::now() + ANEW);
                    }
                    self.flush_soon();
                }
            }
        }
    }

    /// Has the core do something, whose answer names `id`.
    async fn press(
        &mut self,
        server: &str,
        id: String,
        press: impl FnOnce(&Handle) -> Result<String, Error>,
    ) {
        let done = match self.handle(server) {
            Some(handle) => press(&handle),
            None => Err(Error::Closed),
        };
        match (done, self.conns.get_mut(server)) {
            (Ok(act), Some(conn)) => {
                if conn.enc.presses.len() >= MAX_PRESSES {
                    conn.enc.presses.remove(0);
                }
                conn.enc.presses.push((act, id));
            }
            (Err(e), _) => self.out.tell(refusal(server, Some(id), &e)).await,
            _ => {}
        }
    }

    /// Before a frame is taken in: a press has the id Kotlin knows, and what
    /// the core says of encrypted channels the words for it.
    pub(crate) fn encrypted_frame(&mut self, server: &str, frame: &mut Frame) {
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        let enc = &mut conn.enc;
        let mut pressed = |act: &mut String| {
            let at = enc.presses.iter().position(|(core, _)| core == act);
            at.map(|at| *act = enc.presses.remove(at).1).is_some()
        };
        match frame {
            Frame::Acted { id } => {
                pressed(id);
            }
            Frame::Error {
                code,
                message,
                reference: Some(of),
                ..
            } => {
                let pressed = pressed(of);
                let words = match code.as_str() {
                    // Said with a name by whoever asked.
                    "enc_no_device" => "enc_no_device",
                    "enc_no_key" => "encrypted.noEdit",
                    "enc_not_now" => "encrypted.busy",
                    "enc_closed" if pressed => "encrypted.busy",
                    "enc_closed" | "enc_invalid" => "encrypted.notNow",
                    _ => "",
                };
                if !words.is_empty() {
                    *message = words.to_owned();
                }
                if of == "mls_device" {
                    enc.out = match code.as_str() {
                        "full" => Some(Out::Full),
                        "no_device" => Some(Out::Removed),
                        _ => enc.out,
                    };
                    enc.dirty = true;
                } else if of == "mls_device_del" {
                    // Which one it says not: they are all there again.
                    enc.gone.clear();
                    enc.dirty = true;
                }
            }
            Frame::Encrypted(news) => match &**news {
                News::Channel(is) => {
                    enc.channels.insert(is.channel.clone());
                    enc.dirty = true;
                }
                News::Devices { new, .. } => {
                    enc.new.extend(new.iter().cloned());
                    enc.dirty = true;
                }
                News::Trouble { why } => {
                    enc.trouble = Some(*why);
                    enc.dirty = true;
                }
                News::Unread { .. } => enc.dirty = true,
                _ => {}
            },
            Frame::Read { channel, .. } if is_enc_channel(channel) => enc.dirty = true,
            _ => {}
        }
    }

    /// Without a key for what is to be kept there are no encrypted channels,
    /// and a server that has some is told apart from one that has none.
    pub(crate) fn encrypted_up(&mut self, server: &str) {
        let none = self.devices.is_none();
        if let Some(conn) = self.conns.get_mut(server)
            && none
            && conn.state.as_ref().is_some_and(|s| s.server.has(FEATURE))
        {
            conn.enc.trouble = Some(Trouble::Locked);
            conn.enc.dirty = true;
        }
    }

    /// Deletes what this phone kept of the encrypted channels of a server
    /// that is taken off the list, unless the same one is still in it under
    /// another address.
    pub(crate) fn encrypted_gone(&self, conn: &engine::Conn) {
        let (Some(devices), Some(pin)) = (self.devices.clone(), conn.pin.clone()) else {
            return;
        };
        let Some(me) = self.identity(&conn.who).map(|i| i.id().to_owned()) else {
            return;
        };
        let other = |c: &engine::Conn| {
            c.pin.as_ref() == Some(&pin) && self.identity(&c.who).is_some_and(|i| i.id() == me)
        };
        if self.conns.values().any(other) {
            return;
        }
        tokio::spawn(async move {
            if devices.forget(&pin, &me).await.is_err() {
                log::warn!("what was kept of a server could not be deleted");
            }
        });
    }
}

/// [`at_once`] for what gives something back.
fn at_once_of<T>(done: impl Future<Output = Result<T, Error>>) -> Result<T, Error> {
    let mut given = None;
    at_once(async { done.await.map(|it| given = Some(it)) })?;
    given.ok_or(Error::Closed)
}

/// Whether the channel can be written in by now: what was said there and is
/// not confirmed is lost only then.
pub(crate) fn waits(state: Option<&State>, channel: &str) -> bool {
    use schatter_core::wire::Access;
    is_enc_channel(channel)
        && state
            .and_then(|s| s.encrypted(channel))
            .is_some_and(|e| e.access != Access::Open)
}

/// The lines of a channel that is open, if it is one of these.
pub(crate) fn lines(state: &State, channel: &str) -> Vec<schatter_core::wire::Line> {
    match is_enc_channel(channel) {
        true => {
            let newest = state.lines(channel).into_iter().rev();
            let mut lines = bounds::fit(newest, bounds::LIST);
            lines.reverse();
            lines
        }
        false => Vec::new(),
    }
}
