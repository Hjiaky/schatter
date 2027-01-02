//! People with devices, a server in memory between them, and time that
//! passes when a test says so.
// Tests may end on what they did not expect; the code they test may not.
#![allow(dead_code, clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeMap;

use ed25519_dalek::{Signer, SigningKey};
use schatter_mls::machine::{Came, Kind, NotSealed, Opened, Sealed};
use schatter_mls::message::What;
use schatter_mls::testing::{Refusal, Server};
use schatter_mls::wire::{Act, Frame, Request};
use schatter_mls::{Event, Machine, Out, Status};
use schatter_proto as proto;
use zeroize::Zeroizing;

pub const START: i64 = 1_800_000_000_000;
pub const SECOND: i64 = 1000;
pub const DAY: i64 = 24 * 60 * 60 * SECOND;

pub fn key(person: u8) -> SigningKey {
    SigningKey::from_bytes(&[person; 32])
}

pub fn user(person: u8) -> String {
    hex::encode(key(person).verifying_key().to_bytes())
}

pub fn sign(person: u8, text: &str) -> String {
    hex::encode(key(person).sign(text.as_bytes()).to_bytes())
}

#[derive(Debug)]
pub struct Dev {
    pub person: u8,
    pub machine: Machine,
    /// Its disk.
    pub store: BTreeMap<String, Zeroizing<Vec<u8>>>,
    pub told: Vec<Event>,
    pub online: bool,
}

pub struct World {
    pub server: Server,
    pub devs: Vec<Dev>,
    pub now: i64,
    pub channel: String,
    /// What the server said no to.
    pub refused: Vec<(usize, Refusal)>,
    acts: u64,
}

impl World {
    pub fn new() -> Self {
        Self {
            server: Server::new(&"5e".repeat(32), START),
            devs: Vec::new(),
            now: START,
            channel: "c4".repeat(16),
            refused: Vec::new(),
            acts: 0,
        }
    }

    fn open(&self, person: u8, store: &BTreeMap<String, Zeroizing<Vec<u8>>>) -> (Machine, Out) {
        let stored = store.iter().map(|(k, v)| (k.clone(), v.clone()));
        let signer = Box::new(move |text: &str| sign(person, text));
        let (id, user) = (&self.server.id, user(person));
        Machine::open(id, &user, "native", stored, signer, self.now).unwrap()
    }

    /// A new device, connected.
    pub fn device(&mut self, person: u8) -> usize {
        let (machine, out) = self.open(person, &BTreeMap::new());
        let at = self.devs.len();
        self.devs.push(Dev {
            person,
            machine,
            store: BTreeMap::new(),
            told: Vec::new(),
            online: false,
        });
        self.done(at, out);
        self.online(at);
        at
    }

    pub fn online(&mut self, at: usize) {
        self.server.connect(at, &user(self.devs[at].person));
        self.devs[at].online = true;
        let out = self.devs[at].machine.connected(self.now);
        self.done(at, out);
    }

    pub fn offline(&mut self, at: usize) {
        self.server.disconnect(at);
        self.devs[at].online = false;
        self.devs[at].machine.disconnected();
    }

    /// The program ends at once and is started again, offline.
    pub fn crash(&mut self, at: usize) {
        self.server.disconnect(at);
        let (machine, out) = self.open(self.devs[at].person, &self.devs[at].store);
        self.devs[at].machine = machine;
        self.devs[at].online = false;
        self.done(at, out);
    }

    /// Writes down, sends, tells: in this order.
    pub fn done(&mut self, at: usize, out: Out) {
        for put in out.store {
            match put.value {
                Some(value) => self.devs[at].store.insert(put.key, value),
                None => self.devs[at].store.remove(&put.key),
            };
        }
        for request in out.send {
            self.send(at, request);
        }
        let copied = out.tell.contains(&Event::Copied);
        self.devs[at].told.extend(out.tell);
        if copied {
            // What a client does then: it begins as a new device.
            self.devs[at].store.remove("device");
            self.crash(at);
            self.online(at);
        }
    }

    fn send(&mut self, at: usize, request: Request) {
        if !self.devs[at].online {
            return;
        }
        // As it goes over the wire.
        let text = serde_json::to_string(&request).unwrap();
        assert!(
            text.len() < 256 * 1024 / 3 * 4 + 4096 || text.contains("mls_restart"),
            "a frame"
        );
        let request = serde_json::from_str(&text).unwrap();
        let commit = matches!(
            request,
            Request::MlsCommit { .. } | Request::MlsRestart { .. }
        );
        if let Err(why) = self.server.take(at, request) {
            self.refused.push((at, why));
            if commit && why != Refusal::Stale {
                let channel = self.channel.clone();
                let out = self.devs[at].machine.refused(&channel, self.now);
                self.done(at, out);
            }
        }
    }

    /// Hands out what the server has for anybody, until there is nothing.
    pub fn settle(&mut self) {
        for round in 0.. {
            assert!(round < 100_000, "it goes in a circle");
            let mut any = false;
            for at in 0..self.devs.len() {
                if let Some(frame) = self.server.next(at) {
                    any = true;
                    let text = serde_json::to_string(&frame).unwrap();
                    let frame: Frame = serde_json::from_str(&text).unwrap();
                    let out = self.devs[at].machine.take(frame, self.now);
                    self.done(at, out);
                }
            }
            if !any {
                return;
            }
        }
    }

    pub fn pass(&mut self, ms: i64) {
        self.now += ms;
        self.server.tick(self.now);
        for at in 0..self.devs.len() {
            let out = self.devs[at].machine.tick(self.now);
            self.done(at, out);
        }
        self.settle();
    }

    /// Seconds enough for whatever waits a while.
    pub fn rest(&mut self) {
        for _ in 0..30 {
            self.pass(3 * SECOND);
        }
    }

    pub fn act(&mut self, by: u8, people: &[u8]) -> Act {
        self.acts += 1;
        let subjects: Vec<String> = people.iter().map(|p| format!("u:{}", user(*p))).collect();
        let act = serde_json::json!({
            "k": "acl_set", "channel": self.channel, "perm": "view", "subjects": subjects,
        })
        .to_string();
        let id = format!("act{:020}", self.acts);
        let sig = sign(
            by,
            &proto::act_payload(&self.server.id, &id, self.now, &act),
        );
        Act {
            user: Some(user(by)),
            id,
            ts: self.now,
            act,
            sig,
        }
    }

    /// A channel of the first device's, with everybody else let in by it.
    pub fn with(people: &[u8]) -> Self {
        let mut world = Self::new();
        for person in people {
            world.device(*person);
        }
        world.settle();
        world.make(people);
        world
    }

    pub fn make(&mut self, people: &[u8]) {
        let channel = self.channel.clone();
        let (state, out) = self.devs[0].machine.create(&channel, self.now).unwrap();
        self.done(0, out);
        self.server.create(0, &channel, &state).unwrap();
        self.settle();
        let mut others = people.to_vec();
        others.retain(|p| *p != self.devs[0].person);
        if !others.is_empty() {
            self.let_in(0, &others, people);
        }
    }

    pub fn let_in(&mut self, by: usize, who: &[u8], list: &[u8]) {
        let act = self.act(self.devs[by].person, list);
        let users: Vec<String> = who.iter().map(|p| user(*p)).collect();
        let channel = self.channel.clone();
        let machine = &mut self.devs[by].machine;
        let out = machine.let_in(&channel, &users, act, self.now).unwrap();
        self.done(by, out);
        self.settle();
    }

    pub fn status(&self, at: usize) -> Option<Status> {
        self.devs[at].machine.status(&self.channel)
    }

    pub fn code(&self, at: usize) -> Option<String> {
        let (_, code) = self.devs[at].machine.readers(&self.channel)?;
        Some(code)
    }

    /// These are open, in one group at one epoch, and can read each other.
    pub fn agree(&mut self, devs: &[usize]) {
        for at in devs {
            assert_eq!(
                self.status(*at),
                Some(Status::Open),
                "{at}: {:?}",
                self.devs[*at].told.last()
            );
            assert_eq!(self.code(*at), self.code(devs[0]), "{at}");
        }
        for writer in [devs[0], devs[devs.len() - 1]] {
            let id = "message0000000000000";
            let mut sealed = self.seal(writer, What::Message, id, None, "hello");
            if sealed == Err(NotSealed::Wait) {
                // Its epoch had served its time.
                self.settle();
                sealed = self.seal(writer, What::Message, id, None, "hello");
            }
            let sealed = sealed.unwrap();
            for reader in devs {
                let opened = self.open_as(*reader, writer, id, &sealed, Kind::Message, true);
                let Opened::Open { text, .. } = opened else {
                    panic!("{reader} of {writer}: {opened:?}");
                };
                assert_eq!(text, "hello");
            }
        }
    }

    pub fn seal(
        &mut self,
        at: usize,
        what: What,
        id: &str,
        meta: Option<&str>,
        text: &str,
    ) -> Result<Sealed, NotSealed> {
        let channel = self.channel.clone();
        let machine = &mut self.devs[at].machine;
        let (sealed, out) = machine.seal(&channel, what, id, meta, text, self.now);
        self.done(at, out);
        sealed
    }

    pub fn open_as(
        &self,
        reader: usize,
        writer: usize,
        id: &str,
        sealed: &Sealed,
        kind: Kind,
        new: bool,
    ) -> Opened {
        self.devs[reader].machine.open_message(Came {
            channel: &self.channel,
            author: &user(self.devs[writer].person),
            id,
            meta: &sealed.meta,
            content: &sealed.content,
            kind,
            new,
        })
    }
}
