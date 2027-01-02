//! The door for the web client: one machine in an instance of its own, asked
//! in JSON. `client/src/lib/mls/` has the other side of it.
//!
//! The host puts a request at [`mls_alloc`], calls [`mls_call`], and reads the
//! answer where the result says: its address in the upper 32 bits, its
//! length in the lower. Both are the host's to give back with [`mls_free`],
//! which overwrites them. An answer is `{"ok": …}` or `{"no": "why"}`. What
//! the module asks of its host is a signature (`env.sign`), and of WASI
//! chance, a clock the library stamps its state with, and a place to say why
//! it ended.

#![allow(unsafe_code)]

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zeroize::{Zeroize, Zeroizing};

use crate::machine::{Came, Machine, Opened, Out, Shut, new_channel};
use crate::message::{What, in_order};
use crate::wire::{Act, Frame, State};
use crate::{Error, exit};

static MACHINE: Mutex<Option<Machine>> = Mutex::new(None);

#[link(wasm_import_module = "env")]
unsafe extern "C" {
    /// The identity's signature over the text: 128 hex digits, put at `out`.
    fn sign(text: *const u8, len: usize, out: *mut u8);
}

fn signed(text: &str) -> String {
    let mut out = [0u8; 128];
    // SAFETY: the host reads `len` bytes of ours and writes 128.
    unsafe { sign(text.as_ptr(), text.len(), out.as_mut_ptr()) };
    String::from_utf8_lossy(&out).into_owned()
}

/// `len` bytes for the host to write a request into.
#[unsafe(no_mangle)]
pub extern "C" fn mls_alloc(len: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; len].into_boxed_slice()).cast()
}

/// Takes back what [`mls_alloc`] or [`mls_call`] gave, and overwrites it.
///
/// # Safety
/// `at` and `len` are those of one of the two, and not given back before.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mls_free(at: *mut u8, len: usize) {
    // SAFETY: as above: a boxed slice of ours.
    let mut bytes = unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(at, len)) };
    bytes.zeroize();
}

/// Answers the request at `at`.
///
/// # Safety
/// `len` bytes at `at` are the host's, as [`mls_alloc`] gave them.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mls_call(at: *const u8, len: usize) -> u64 {
    // SAFETY: as above.
    let request = unsafe { std::slice::from_raw_parts(at, len) };
    let answer = match serde_json::from_slice(request) {
        Ok(ask) => answer(ask),
        Err(_) => Err(Error::Invalid),
    };
    let answer = match answer {
        Ok(ok) => json!({ "ok": ok }),
        Err(why) => json!({ "no": why.to_string() }),
    };
    let bytes = answer.to_string().into_bytes().into_boxed_slice();
    let len = bytes.len() as u64;
    let at = Box::into_raw(bytes).cast::<u8>() as usize as u64;
    (at << 32) | len
}

#[derive(Deserialize)]
#[serde(tag = "f", rename_all = "snake_case")]
enum Ask<'a> {
    /// The first call, and again after an error. `stored`: what
    /// [`Out::store`] asked for, in base64.
    Open {
        server: &'a str,
        user: &'a str,
        kind: &'a str,
        stored: BTreeMap<String, String>,
        now: i64,
    },
    Connected {
        now: i64,
    },
    Disconnected,
    Take {
        frame: Frame,
        now: i64,
    },
    Tick {
        now: i64,
    },
    NewChannel,
    Create {
        channel: &'a str,
        now: i64,
    },
    LetIn {
        channel: &'a str,
        users: Vec<String>,
        act: Act,
        now: i64,
    },
    TakeOut {
        channel: &'a str,
        users: Vec<String>,
        act: Act,
        now: i64,
    },
    NameKeepers {
        channel: &'a str,
        keepers: Vec<String>,
        now: i64,
    },
    RestartWith {
        channel: &'a str,
        but: Vec<String>,
    },
    Restart {
        channel: &'a str,
        but: Vec<String>,
        act: Option<Act>,
        now: i64,
    },
    Accept {
        channel: &'a str,
        shown: Vec<String>,
        now: i64,
    },
    Refused {
        channel: &'a str,
        now: i64,
    },
    Forget {
        channel: &'a str,
        now: i64,
    },
    Ended {
        channel: &'a str,
        now: i64,
    },
    Seal {
        channel: &'a str,
        what: What,
        id: &'a str,
        meta: Option<String>,
        text: String,
        now: i64,
    },
    /// Of any length: each is opened by itself.
    OpenMessages {
        messages: Vec<Value>,
    },
    InOrder {
        at: Vec<crate::At>,
    },
    Readers {
        channel: &'a str,
    },
    ReadsFrom {
        channel: &'a str,
    },
    Channels,
    MayLeave {
        frame: Value,
    },
}

#[derive(Serialize)]
struct Made {
    state: State,
    hash: String,
    out: Out,
}

fn value(it: impl Serialize) -> Result<Value, Error> {
    serde_json::to_value(it).map_err(|_| Error::Library)
}

fn answer(ask: Ask<'_>) -> Result<Value, Error> {
    let mut machine = MACHINE.lock().unwrap_or_else(PoisonError::into_inner);
    match ask {
        Ask::Open {
            server,
            user,
            kind,
            stored,
            now,
        } => {
            let stored = stored
                .into_iter()
                .map(|(key, value)| Ok((key, Zeroizing::new(STANDARD.decode(value)?))))
                .collect::<Result<Vec<_>, base64::DecodeError>>()
                .map_err(|_| Error::Damaged)?;
            let (opened, out) = Machine::open(server, user, kind, stored, Box::new(signed), now)?;
            let device = opened.device().clone();
            *machine = Some(opened);
            return Ok(json!({ "device": device, "out": value(out)? }));
        }
        Ask::NewChannel => return value(new_channel()?),
        Ask::InOrder { at } => return value(in_order(&at)),
        Ask::MayLeave { frame } => return value(exit::may_leave(&frame)),
        _ => {}
    }
    let machine = machine.as_mut().ok_or(Error::NotNow)?;
    match ask {
        Ask::Connected { now } => value(machine.connected(now)),
        Ask::Disconnected => {
            machine.disconnected();
            Ok(Value::Null)
        }
        Ask::Take { frame, now } => value(machine.take(frame, now)),
        Ask::Tick { now } => value(machine.tick(now)),
        Ask::Create { channel, now } => {
            let (state, out) = machine.create(channel, now)?;
            let hash = crate::Founding::hash(&state)?;
            value(Made { state, hash, out })
        }
        Ask::LetIn {
            channel,
            users,
            act,
            now,
        } => value(machine.let_in(channel, &users, act, now)?),
        Ask::TakeOut {
            channel,
            users,
            act,
            now,
        } => value(machine.take_out(channel, &users, act, now)?),
        Ask::NameKeepers {
            channel,
            keepers,
            now,
        } => value(machine.name_keepers(channel, &keepers, now)?),
        Ask::RestartWith { channel, but } => value(machine.restart_with(channel, &but)),
        Ask::Restart {
            channel,
            but,
            act,
            now,
        } => value(machine.restart(channel, &but, act, now)?),
        Ask::Accept {
            channel,
            shown,
            now,
        } => value(machine.accept(channel, &shown, now)?),
        Ask::Refused { channel, now } => value(machine.refused(channel, now)),
        Ask::Forget { channel, now } => value(machine.forget(channel, now)),
        Ask::Ended { channel, now } => value(machine.ended(channel, now)),
        Ask::Seal {
            channel,
            what,
            id,
            meta,
            text,
            now,
        } => {
            let (sealed, out) = machine.seal(channel, what, id, meta.as_deref(), &text, now);
            let out = value(out)?;
            Ok(match sealed {
                Ok(sealed) => json!({ "sealed": sealed, "out": out }),
                Err(why) => json!({ "not": why, "out": out }),
            })
        }
        Ask::OpenMessages { messages } => {
            let opened = messages
                .into_iter()
                .map(|m| match serde_json::from_value::<Mine>(m) {
                    Ok(came) => machine.open_message(came.came()),
                    Err(_) => Opened::Shut { why: Shut::Form },
                });
            value(opened.collect::<Vec<_>>())
        }
        Ask::Readers { channel } => Ok(match machine.readers(channel) {
            None => Value::Null,
            Some((roster, code)) => json!({
                "devices": roster.devices.into_values().collect::<Vec<_>>(),
                "keepers": roster.keepers,
                "code": code,
                "mark": machine.mark(channel),
            }),
        }),
        Ask::ReadsFrom { channel } => value(machine.reads_from(channel)),
        Ask::Channels => value(machine.channels().collect::<Vec<_>>()),
        Ask::Open { .. } | Ask::NewChannel | Ask::InOrder { .. } | Ask::MayLeave { .. } => {
            Err(Error::NotNow)
        }
    }
}

/// [`Came`], with its texts.
#[derive(Deserialize)]
struct Mine {
    channel: String,
    author: String,
    id: String,
    meta: String,
    content: String,
    kind: crate::machine::Kind,
    new: bool,
}

impl Mine {
    fn came(&self) -> Came<'_> {
        Came {
            channel: &self.channel,
            author: &self.author,
            id: &self.id,
            meta: &self.meta,
            content: &self.content,
            kind: self.kind,
            new: self.new,
        }
    }
}
