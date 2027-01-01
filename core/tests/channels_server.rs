//! Encrypted channels with the real server between the sessions. What can only
//! be seen by holding a server back or cutting it off is in `channels.rs`.

// Tests may end on what they did not expect; the code they test may not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "common/hub.rs"]
mod hub;

use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::Parser;
use hub::{Person, Shared};
use schatter_core::wire::{Access, Action, Broken, Ended, Frame, Request, Role, Shut, What};
use schatter_core::{Error, Seal};
use schatter_server::Server;
use schatter_server::config::Config;
use serde_json::json;
use tokio::sync::oneshot;

struct Real {
    way: Shared,
    dir: PathBuf,
    stop: Option<oneshot::Sender<()>>,
    over: Option<tokio::task::JoinHandle<()>>,
}

impl Drop for Real {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
        let _ = std::fs::remove_dir_all(self.backup());
    }
}

fn copy(from: &Path, to: &Path) {
    let _ = std::fs::remove_dir_all(to);
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        match entry.file_type().unwrap().is_dir() {
            true => copy(&entry.path(), &to),
            false => drop(std::fs::copy(entry.path(), to).unwrap()),
        }
    }
}

impl Real {
    async fn start() -> Self {
        let id = schatter_core::new_id().unwrap();
        let dir = std::env::temp_dir().join(format!("schatter-real-{id}"));
        let mut real = Self {
            way: Shared::to("").await,
            dir,
            stop: None,
            over: None,
        };
        real.run("127.0.0.1:0").await;
        real
    }

    fn backup(&self) -> PathBuf {
        self.dir.with_extension("backup")
    }

    async fn run(&mut self, listen: &str) {
        let args = [
            "schatter".to_owned(),
            format!("--listen={listen}"),
            "--voice-port=0".to_owned(),
            "--voice-ip=127.0.0.1".to_owned(),
            format!("--data-dir={}", self.dir.display()),
            "--guest-mode=off".to_owned(),
            "--trial-encrypted-channels".to_owned(),
        ];
        let server = Server::bind(Config::parse_from(args)).await.unwrap();
        self.way.url = format!("http://{}", server.addr);
        self.way.claim.clone_from(&server.claim_token);
        let (stop, stopped) = oneshot::channel();
        self.stop = Some(stop);
        self.over = Some(tokio::spawn(async move {
            let _ = server
                .serve(async {
                    let _ = stopped.await;
                })
                .await;
        }));
    }

    /// Ends it, lets `between` at its files, and starts it where it was.
    async fn stopped(&mut self, between: impl FnOnce(&Path, &Path)) {
        drop(self.stop.take());
        if let Some(over) = self.over.take() {
            let ended = tokio::time::timeout(Duration::from_secs(20), over);
            ended.await.expect("the server does not end").unwrap();
        }
        between(&self.dir, &self.backup());
        let at = self.way.url.trim_start_matches("http://").to_owned();
        self.run(&at).await;
    }

    async fn owner(&mut self) -> Person {
        let mut olivia = Person::new(&self.way, "Olivia").await;
        self.way.claim = None;
        let invite = Action::InviteCreate {
            max_uses: None,
            expires_in: None,
        };
        olivia.session().act(&invite).await.unwrap();
        let code = |p: &Person| {
            p.frames.iter().find_map(|f| match f {
                Frame::Invite { code } => Some(code.clone()),
                _ => None,
            })
        };
        olivia.until("an invite", |p| code(p).is_some()).await;
        self.way.invite = code(&olivia);
        olivia.until("her device", has_device).await;
        olivia
    }

    async fn person(&self, name: &str) -> Person {
        let mut person = Person::new(&self.way, name).await;
        person.until("a device", has_device).await;
        // The server has its key package before anybody asks for it: what
        // is answered next came after that.
        let done = Request::MembersGet { ids: Vec::new() };
        person.session().request(done).await.unwrap();
        person
            .until("the package", |p| {
                p.frames.iter().any(|f| matches!(f, Frame::Members { .. }))
            })
            .await;
        person
    }
}

fn has_device(p: &Person) -> bool {
    !p.state.devices.is_empty()
}

async fn two() -> (Real, Person, Person, String) {
    let mut real = Real::start().await;
    let mut olivia = real.owner().await;
    let mut mo = real.person("Mo").await;
    let channel = olivia.make().await;
    olivia.let_in(&channel, &[mo.id()]).await;
    mo.people(&channel, 2).await;
    olivia.people(&channel, 2).await;
    (real, olivia, mo, channel)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_life_of_a_channel() {
    let (real, mut olivia, mut mo, c) = two().await;
    assert_eq!(olivia.of(&c).code, mo.of(&c).code);
    let first = olivia.session().say(&c, "a secret", None).await.unwrap();
    mo.reads(&c, &first, "a secret").await;
    let meta = json!({"re": first, "at": [olivia.id()]}).to_string();
    let reply = mo.session().say(&c, "what?", Some(&meta)).await.unwrap();
    olivia.reads(&c, &reply, "what?").await;
    assert!(olivia.message(&c, &reply).unwrap().ping);
    let edit = olivia.session().edit(&c, &first, "no secret", None);
    edit.await.unwrap();
    mo.reads(&c, &first, "no secret").await;
    mo.session().react(&c, &first, "👍", true).await.unwrap();
    olivia
        .until("a reaction", |p| {
            p.message(&c, &first)
                .is_some_and(|m| !m.reactions.is_empty())
        })
        .await;
    mo.session().delete(&c, &reply).await.unwrap();
    olivia
        .until("a deletion", |p| p.message(&c, &reply).is_none())
        .await;
    let said = mo.session().ephemeral(&c, "psst", 60).await.unwrap();
    olivia
        .until("an ephemeral message", |p| {
            p.frames.iter().any(|f| {
                matches!(f, Frame::Eph { e }
                    if e.id == said && e.content == "psst" && e.seal == Seal::Open)
            })
        })
        .await;

    // Somebody comes while others write: each message arrives once.
    let mut ada = real.person("Ada").await;
    let act = olivia.session().let_in(&c, &[ada.id()]).await.unwrap();
    let mut ids = Vec::new();
    // (No more than a server takes at once.)
    for n in 0..5 {
        let text = format!("number {n}");
        ids.push(mo.session().say(&c, &text, None).await.unwrap());
    }
    olivia.acted(&act).await;
    for (n, id) in ids.iter().enumerate() {
        olivia.reads(&c, id, &format!("number {n}")).await;
        mo.reads(&c, id, &format!("number {n}")).await;
    }
    let order = olivia.state.log(&c).unwrap().messages.iter();
    let order: Vec<&str> = order.map(|m| m.id.as_str()).skip(1).collect();
    assert_eq!(order, ids);
    ada.people(&c, 3).await;
    olivia.people(&c, 3).await;
    assert_eq!(ada.of(&c).code, olivia.of(&c).code);

    // A phone comes by itself, writes, and goes.
    let mut phone = Person::with(&real.way, mo.me.clone(), "android").await;
    phone.people(&c, 4).await;
    let id = phone
        .session()
        .say(&c, "from the phone", None)
        .await
        .unwrap();
    for p in [&mut olivia, &mut mo, &mut ada] {
        p.reads(&c, &id, "from the phone").await;
    }
    let key = phone.state.devices.iter().find(|d| d.here).unwrap();
    let key = key.key.clone();
    mo.session().remove_device(&key).await.unwrap();
    olivia.people(&c, 3).await;

    // Away for a while, and the program started again.
    drop(mo.session.take());
    let both = [olivia.id(), ada.id()];
    let act = olivia.session().name_keepers(&c, &both).await.unwrap();
    olivia.acted(&act).await;
    let at = json!({"at": [mo.id()]}).to_string();
    let away = olivia.session().say(&c, "while away", Some(&at));
    let away = away.await.unwrap();
    olivia.reads(&c, &away, "while away").await;
    mo.again(&real.way, true).await;
    mo.open(&c).await;
    mo.page(&c).await;
    mo.reads(&c, &away, "while away").await;
    mo.reads(&c, &first, "no secret").await;

    // What the server kept says nothing.
    drop((olivia, mo, ada, phone));
    let mut files = vec![real.dir.clone()];
    while let Some(at) = files.pop() {
        match at.is_dir() {
            true => files.extend(std::fs::read_dir(at).unwrap().map(|e| e.unwrap().path())),
            false => {
                let bytes = std::fs::read(&at).unwrap();
                for said in [&b"no secret"[..], b"while away", b"from the phone"] {
                    assert!(!bytes.windows(said.len()).any(|w| w == said), "{at:?}");
                }
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn who_is_taken_out_and_what_is_deleted() {
    let (real, mut olivia, mut mo, c) = two().await;
    let mut ada = real.person("Ada").await;
    olivia.let_in(&c, &[ada.id()]).await;
    ada.people(&c, 3).await;
    let old = olivia.session().say(&c, "old", None).await.unwrap();
    ada.reads(&c, &old, "old").await;

    let act = olivia.session().take_out(&c, &[ada.id()]).await.unwrap();
    olivia.acted(&act).await;
    let why = Some(Ended::TakenOut {
        by: Some(olivia.id()),
    });
    ada.access(&c, Access::Closed { why: why.clone() }).await;
    assert_eq!(ada.state.missing().count(), 0);
    ada.until("no row", |p| p.state.channel(&c).is_none()).await;
    let said = ada.session().say(&c, "x", None).await.unwrap();
    assert_eq!(ada.refused(&said).await, "enc_closed");
    mo.people(&c, 2).await;
    let id = mo.session().say(&c, "without her", None).await.unwrap();
    olivia.reads(&c, &id, "without her").await;
    // She is told again at the next login, and can come back.
    ada.again(&real.way, true).await;
    ada.access(&c, Access::Closed { why }).await;
    olivia.let_in(&c, &[ada.id()]).await;
    ada.people(&c, 3).await;
    let id = ada.session().say(&c, "back", None).await.unwrap();
    mo.reads(&c, &id, "back").await;

    // Kicked from the server: one device is asked, and takes him out.
    let kick = Action::Kick {
        user: mo.id(),
        reason: None,
    };
    olivia.session().act(&kick).await.unwrap();
    olivia.people(&c, 2).await;
    ada.people(&c, 2).await;
    let id = ada.session().say(&c, "without him", None).await.unwrap();
    olivia.reads(&c, &id, "without him").await;

    let delete = Action::ChannelDelete { id: c.clone() };
    olivia.session().act(&delete).await.unwrap();
    let why = Some(Ended::Left);
    olivia.access(&c, Access::Closed { why }).await;
    let why = Some(Ended::Deleted { by: olivia.id() });
    ada.access(&c, Access::Closed { why }).await;
}

/// An admin who is not in it sees the row and nothing else.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_admin_outside_reads_nothing() {
    let mut real = Real::start().await;
    let mut olivia = real.owner().await;
    let mut mo = real.person("Mo").await;
    let role = Action::Role {
        user: mo.id(),
        role: Role::Admin,
    };
    let act = olivia.session().act(&role).await.unwrap();
    olivia.acted(&act).await;
    let c = mo.make().await;
    let id = mo.session().say(&c, "a secret", None).await.unwrap();
    mo.reads(&c, &id, "a secret").await;
    olivia
        .until("the row", |p| p.state.channel(&c).is_some())
        .await;
    assert!(olivia.state.channel(&c).unwrap().can.is_empty());
    assert!(olivia.state.encrypted(&c).is_none(), "never in it");
    assert!(olivia.state.log(&c).is_none());
    let said = olivia.session().say(&c, "x", None).await.unwrap();
    assert_eq!(olivia.refused(&said).await, "enc_closed");
    let clear = olivia.session().request(Request::VoiceJoin {
        channel: c,
        sdp: "x".into(),
        call: id,
    });
    assert_eq!(clear.await, Err(Error::Unsealed));
}

/// A backup is put back: nothing is written until the keeper has repaired the
/// channel, and who was let in since is there again only by that.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_backup_that_was_put_back() {
    let (mut real, mut olivia, mut mo, c) = two().await;
    let id = olivia.session().say(&c, "before", None).await.unwrap();
    mo.reads(&c, &id, "before").await;
    let mut ada = real.person("Ada").await;
    real.stopped(copy).await;
    for p in [&mut olivia, &mut mo, &mut ada] {
        p.closed().await;
        p.again(&real.way, false).await;
    }
    olivia.people(&c, 2).await;
    olivia.let_in(&c, &[ada.id()]).await;
    mo.people(&c, 3).await;
    let lost = mo.session().say(&c, "lost", None).await.unwrap();
    olivia.reads(&c, &lost, "lost").await;
    real.stopped(|dir, backup| copy(backup, dir)).await;
    for p in [&mut olivia, &mut mo] {
        p.closed().await;
        p.again(&real.way, false).await;
        let why = Broken::SetBack;
        p.access(&c, Access::Broken { why }).await;
    }
    ada.closed().await;
    let act = olivia.session().restart(&c, &[ada.id()]).await.unwrap();
    olivia.acted(&act).await;
    olivia.people(&c, 2).await;
    mo.people(&c, 2).await;
    assert!(mo.lines(&c).contains(&What::Restarted { by: olivia.id() }));
    let after = mo.session().say(&c, "after", None).await.unwrap();
    olivia.reads(&c, &after, "after").await;
    mo.page(&c).await;
    mo.reads(&c, &id, "before").await;
    assert!(mo.message(&c, &after).unwrap().shut != Some(Shut::Old));
}

/// Each goes by their own press, but for the last one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn by_ones_own_press() {
    let (_real, mut olivia, mut mo, c) = two().await;
    let act = olivia.session().leave_channel(&c).await.unwrap();
    olivia.acted(&act).await;
    let why = Some(Ended::Left);
    olivia.access(&c, Access::Closed { why }).await;
    mo.people(&c, 1).await;
    let act = mo.session().leave_channel(&c).await.unwrap();
    mo.refused(&act).await;
    let id = mo.session().say(&c, "alone", None).await.unwrap();
    mo.reads(&c, &id, "alone").await;
}

/// A device that was taken back from another one hears so at once and writes
/// nothing more, until it is used again: as a new one that reads what it could.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_that_was_taken_back_is_used_again() {
    let (real, mut olivia, mut mo, c) = two().await;
    let old = olivia.session().say(&c, "old", None).await.unwrap();
    mo.reads(&c, &old, "old").await;
    let mut phone = Person::with(&real.way, mo.me.clone(), "android").await;
    phone.people(&c, 3).await;
    let key = mo.state.devices.iter().find(|d| d.here).unwrap();
    let key = key.key.clone();
    phone.session().remove_device(&key).await.unwrap();
    for start in [false, true] {
        if start {
            mo.frames.clear();
            mo.again(&real.way, false).await;
        }
        assert_eq!(mo.refused("mls_device").await, "no_device");
        let said = mo.session().say(&c, "a secret", None).await.unwrap();
        assert_eq!(mo.refused(&said).await, "no_device");
    }
    olivia.people(&c, 2).await;
    let server = mo.session().server_id().to_owned();
    mo.devices.renew(&server, mo.me.id()).await.unwrap();
    mo.again(&real.way, true).await;
    mo.people(&c, 3).await;
    let here = mo.state.devices.iter().find(|d| d.here).unwrap();
    assert_ne!(here.key, key);
    mo.page(&c).await;
    mo.reads(&c, &old, "old").await;
    let id = mo.session().say(&c, "again", None).await.unwrap();
    olivia.reads(&c, &id, "again").await;
}
