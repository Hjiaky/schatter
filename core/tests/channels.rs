//! Encrypted channels: people with their devices, each a real session with a
//! disk of its own, and a server in memory between them (`common/hub.rs`).
//! What a server that lies can do is in `hostile.rs`.

// Tests may end on what they did not expect; the code they test may not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "common/hub.rs"]
mod hub;

use std::time::Duration;

use hub::{Person, Shared, now, two};
use schatter_core::wire::{Access, Broken, Ended, Frame, News, Request, Shut, What};
use schatter_core::{Devices, Error, Event, Identity, Seal, Session};
use serde_json::json;

#[tokio::test]
async fn people_write_edit_react_and_delete() {
    let server = Shared::start().await;
    let (mut olivia, mut mo, c) = two(&server).await;
    assert_eq!(olivia.of(&c).code, mo.of(&c).code);
    let digits = olivia.of(&c).code.chars().filter(char::is_ascii_digit);
    assert_eq!(digits.count(), 30);
    assert!(olivia.of(&c).keeper && !mo.of(&c).keeper);
    assert_eq!(mo.of(&c).name, "plans");
    let let_in = What::LetIn {
        by: olivia.id(),
        who: vec![mo.id()],
    };
    assert_eq!(olivia.lines(&c), std::slice::from_ref(&let_in));
    assert_eq!(mo.lines(&c), [let_in]);

    let first = olivia.session().say(&c, "a secret", None).await.unwrap();
    mo.reads(&c, &first, "a secret").await;
    // A reply that calls her, and what the server saw of it.
    let meta = json!({"re": first, "at": [olivia.id()]}).to_string();
    let reply = mo.session().say(&c, "what?", Some(&meta)).await.unwrap();
    olivia.reads(&c, &reply, "what?").await;
    let m = olivia.message(&c, &reply).unwrap();
    assert!(m.ping && m.meta.as_deref().unwrap().contains(&olivia.id()));
    {
        let hub = server.lock();
        let all = format!("{:?}{:?}", hub.messages, hub.heard);
        assert!(!all.contains("a secret") && !all.contains("what?"));
        let outside = hub.messages[1]["meta"].as_str().unwrap();
        assert!(!outside.contains(&olivia.id()) && outside.contains(&first));
    }
    // An edit, a reaction, a deletion.
    let edited = olivia.session().edit(&c, &first, "no secret", None);
    edited.await.unwrap();
    mo.reads(&c, &first, "no secret").await;
    olivia.reads(&c, &first, "no secret").await;
    // And once more.
    let edited = olivia.session().edit(&c, &first, "nothing", None);
    edited.await.unwrap();
    mo.reads(&c, &first, "nothing").await;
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

    // What is kept by nobody.
    let said = mo.session().ephemeral(&c, "psst", 60).await.unwrap();
    olivia
        .until("an ephemeral message", |p| {
            p.frames.iter().any(|f| {
                matches!(f, Frame::Eph { e }
                    if e.id == said && e.content == "psst" && e.seal == Seal::Open)
            })
        })
        .await;

    // Who comes later has nothing of before, and everything after.
    let mut ada = Person::new(&server, "Ada").await;
    ada.until("her device", |p| !p.state.devices.is_empty())
        .await;
    olivia.let_in(&c, &[ada.id()]).await;
    ada.people(&c, 3).await;
    ada.page(&c).await;
    let m = ada.message(&c, &first).unwrap();
    assert_eq!((m.seal, m.shut), (Seal::Shut, Some(Shut::NoKey)));
    assert!(!ada.state.older(&c), "nothing before it is for her");
    assert_eq!(m.content, "");
    mo.people(&c, 3).await;
    let second = mo.session().say(&c, "hello Ada", None).await.unwrap();
    ada.reads(&c, &second, "hello Ada").await;
    // Mo loads the page, with the edit in it; and edits over an epoch.
    mo.page(&c).await;
    mo.reads(&c, &first, "nothing").await;
    let edited = olivia.session().edit(&c, &first, "over an epoch", None);
    edited.await.unwrap();
    mo.reads(&c, &first, "over an epoch").await;
}

/// Files and games have no place there yet, and nothing goes out past the
/// seal, whoever made it.
#[tokio::test]
async fn nothing_leaves_in_the_clear() {
    let server = Shared::start().await;
    let (olivia, _mo, c) = two(&server).await;
    let s = olivia.session();
    let id = "msg00000000000000001";
    for meta in [r#"{"files":[]}"#, r#"{"game":{}}"#] {
        let said = s.say(&c, "x", Some(meta)).await;
        assert_eq!(said.err(), Some(Error::Unsealed));
    }
    let clear = |t: &str| -> Request {
        let frame = json!({"t": t, "channel": c, "id": id, "ts": 1, "ttl": 60, "sig": "",
            "content": "a secret", "sdp": "x", "call": id, "size": 1, "sha256": "",
            "meta": r#"{"enc":1}"#});
        serde_json::from_value(frame).unwrap()
    };
    for t in [
        "send",
        "edit",
        "eph",
        "voice_join",
        "file_begin",
        "table_join",
        "files_list",
    ] {
        assert_eq!(s.request(clear(t)).await, Err(Error::Unsealed), "{t}");
    }
    let act = schatter_core::wire::Action::FileMove {
        file: id.into(),
        from: c.clone(),
        folder: "/".into(),
        name: "x".into(),
    };
    assert_eq!(s.act(&act).await.err(), Some(Error::Unsealed));
    // And without a device there is nothing to seal with.
    let options = schatter_core::Options::new(&server.url);
    let (bare, _) = Session::connect(&Identity::generate("x").unwrap(), &options)
        .await
        .unwrap();
    assert_eq!(
        bare.say(&c, "a secret", None).await.err(),
        Some(Error::NoDevice)
    );
    assert!(!format!("{:?}", server.lock().heard).contains("a secret"));
}

/// What was written under a key that was over when it arrived goes out again
/// by itself, once and in order; so does what was written while this device
/// was still catching up.
#[tokio::test]
async fn what_came_too_late_is_sealed_and_sent_again() {
    let server = Shared::start().await;
    let (mut olivia, mut mo, c) = two(&server).await;
    let mut ada = Person::new(&server, "Ada").await;
    ada.until("her device", |p| !p.state.devices.is_empty())
        .await;
    server.lock().hold(&mo.id());
    olivia.let_in(&c, &[ada.id()]).await;
    let mut ids = Vec::new();
    for n in 0..3 {
        let text = format!("number {n}");
        ids.push(mo.session().say(&c, &text, None).await.unwrap());
    }
    let sent = |server: &Shared| {
        let hub = server.lock();
        let sent = hub.heard.iter().filter(|f| f["t"] == "send");
        sent.count()
    };
    while sent(&server) < 3 {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(server.lock().messages.is_empty());
    server.lock().release(&mo.id());
    for (n, id) in ids.iter().enumerate() {
        ada.people(&c, 3).await;
        ada.reads(&c, id, &format!("number {n}")).await;
        mo.reads(&c, id, &format!("number {n}")).await;
    }
    let order: Vec<String> = server
        .lock()
        .messages
        .iter()
        .map(|m| m["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(order, ids);

    // He was away, and writes at once: before the channel is caught up with.
    drop(mo.session.take());
    while !server.lock().lines_of(&mo.id()).is_empty() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let act = olivia.session().take_out(&c, &[ada.id()]).await.unwrap();
    olivia.acted(&act).await;
    let away = olivia.session().say(&c, "while away", None).await.unwrap();
    olivia.reads(&c, &away, "while away").await;
    mo.again(&server, false).await;
    assert!(mo.state.channel(&c).is_some(), "it stays in the list");
    let early = mo.session().say(&c, "early", None).await.unwrap();
    mo.page(&c).await;
    mo.reads(&c, &early, "early").await;
    mo.reads(&c, &away, "while away").await;
    olivia.reads(&c, &early, "early").await;
}

/// A new device comes in by itself, and everybody hears so; it is taken back
/// by a press.
#[tokio::test]
async fn a_second_device_comes_by_itself_and_goes() {
    let server = Shared::start().await;
    let (mut olivia, mut mo, c) = two(&server).await;
    let mut phone = Person::with(&server, mo.me.clone(), "android").await;
    phone.people(&c, 3).await;
    olivia.people(&c, 3).await;
    let device = What::Device {
        user: mo.id(),
        kind: "android".into(),
    };
    assert!(olivia.lines(&c).contains(&device));
    assert!(
        phone
            .state
            .devices
            .iter()
            .any(|d| !d.here && d.seen == Some(1234))
    );
    let id = phone
        .session()
        .say(&c, "from the phone", None)
        .await
        .unwrap();
    mo.reads(&c, &id, "from the phone").await;

    // Who let whom in is still to be read after a start, and once.
    let before = olivia.lines(&c);
    olivia.again(&server, true).await;
    olivia.people(&c, 3).await;
    olivia
        .until("the lines", |p| p.lines(&c).len() >= before.len())
        .await;
    assert_eq!(olivia.lines(&c), before);
    olivia.again(&server, false).await;
    olivia.people(&c, 3).await;
    assert_eq!(olivia.lines(&c), before);

    // It was not there when this one was last, and its person is told.
    mo.again(&server, true).await;
    let key = phone
        .state
        .devices
        .iter()
        .find(|d| d.here)
        .unwrap()
        .key
        .clone();
    mo.until("a new device", |p| {
        p.frames.iter().any(|f| {
            matches!(f, Frame::Encrypted(news)
                if matches!(&**news, News::Devices { new, .. } if new.contains(&key)))
        })
    })
    .await;
    mo.people(&c, 3).await;
    mo.session().remove_device(&key).await.unwrap();
    olivia.people(&c, 2).await;
    let gone = What::DeviceGone {
        user: mo.id(),
        kind: "android".into(),
    };
    assert!(olivia.lines(&c).contains(&gone));
}

/// The program ends at the worst moment: what was written down before it was
/// sent is made good.
#[tokio::test]
async fn a_crash_between_writing_down_and_the_answer_is_made_good() {
    for taken in [false, true] {
        let server = Shared::start().await;
        let (mut olivia, mut mo, c) = two(&server).await;
        let before = olivia.session().say(&c, "before", None).await.unwrap();
        mo.reads(&c, &before, "before").await;
        server.lock().cut = Some(taken);
        let two = [olivia.id(), mo.id()];
        olivia.session().name_keepers(&c, &two).await.unwrap();
        olivia.closed().await;
        olivia.again(&server, true).await;
        olivia.people(&c, 2).await;
        mo.until("both", |p| {
            let c = p.of(&c);
            c.access == Access::Open && c.keeper == taken
        })
        .await;
        olivia
            .until("the keepers", |p| {
                let keepers = p.of(&c).readers.iter().filter(|r| r.keeper);
                keepers.count() == if taken { 2 } else { 1 }
            })
            .await;
        assert_eq!(olivia.of(&c).code, mo.of(&c).code);
        olivia.page(&c).await;
        olivia.reads(&c, &before, "before").await;
        let after = olivia.session().say(&c, "after", None).await.unwrap();
        mo.reads(&c, &after, "after").await;
    }
}

/// A channel that was to be made when the connection ended is not one that is
/// missing.
#[tokio::test]
async fn a_channel_the_server_never_had_is_let_go() {
    let server = Shared::start().await;
    let mut olivia = Person::new(&server, "Olivia").await;
    olivia
        .until("her device", |p| !p.state.devices.is_empty())
        .await;
    // It never hears that it is there.
    server.lock().hold(&olivia.id());
    let (_, c) = olivia.session().create_encrypted("plans").await.unwrap();
    while server.lock().mls.rooms.is_empty() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    server.lock().cut_all();
    server.lock().mls.rooms.clear();
    olivia.closed().await;
    olivia.frames.clear();
    olivia.again(&server, true).await;
    olivia
        .until("her device", |p| !p.state.devices.is_empty())
        .await;
    let c2 = olivia.make().await;
    assert!(olivia.state.encrypted(&c).is_none() && olivia.state.missing().count() == 0);
    assert!(olivia.state.encrypted(&c2).is_some());
}

/// The server is set back to a backup. Nothing is written until a keeper has
/// repaired the channel.
#[tokio::test]
async fn a_server_that_was_set_back_is_repaired() {
    let server = Shared::start().await;
    let (mut olivia, mut mo, c) = two(&server).await;
    let id = olivia.session().say(&c, "before", None).await.unwrap();
    mo.reads(&c, &id, "before").await;
    let backup = server.lock().mls.backup(&c);
    let mut ada = Person::new(&server, "Ada").await;
    ada.until("her device", |p| !p.state.devices.is_empty())
        .await;
    olivia.let_in(&c, &[ada.id()]).await;
    mo.people(&c, 3).await;
    {
        let mut hub = server.lock();
        hub.mls.restore(backup);
        hub.cut_all();
    }
    for p in [&mut olivia, &mut mo] {
        p.closed().await;
        p.again(&server, false).await;
        let why = Broken::SetBack;
        p.access(&c, Access::Broken { why }).await;
        let said = p.session().say(&c, "x", None).await.unwrap();
        assert_eq!(p.refused(&said).await, "enc_closed");
    }
    // Only a keeper can, and Ada is left out.
    let act = mo.session().restart(&c, &[]).await.unwrap();
    assert_eq!(mo.refused(&act).await, "enc_not_now");
    assert_eq!(olivia.of(&c).repair.len(), 3);
    let act = olivia.session().restart(&c, &[ada.id()]).await.unwrap();
    olivia.acted(&act).await;
    olivia.people(&c, 2).await;
    mo.people(&c, 2).await;
    assert_eq!(olivia.of(&c).code, mo.of(&c).code);
    let restarted = What::Restarted { by: olivia.id() };
    assert!(mo.lines(&c).contains(&restarted));
    let id = mo.session().say(&c, "after", None).await.unwrap();
    olivia.reads(&c, &id, "after").await;
}

/// Where the server no longer has what happened, this device names who is new
/// and writes nothing until its person says that this is right.
#[tokio::test]
async fn whoever_is_new_after_commits_were_lost_is_named() {
    let server = Shared::start().await;
    let (mut olivia, mut mo, c) = two(&server).await;
    let id = olivia.session().say(&c, "before", None).await.unwrap();
    mo.reads(&c, &id, "before").await;
    drop(mo.session.take());
    let mut ada = Person::new(&server, "Ada").await;
    ada.until("her device", |p| !p.state.devices.is_empty())
        .await;
    olivia.let_in(&c, &[ada.id()]).await;
    let missed = olivia.session().say(&c, "missed", None).await.unwrap();
    olivia.reads(&c, &missed, "missed").await;
    server.lock().mls.forget_log(&c);
    mo.again(&server, false).await;
    let strangers = vec![ada.id()];
    mo.access(&c, Access::Unproven { strangers }).await;
    assert!(mo.lines(&c).contains(&What::Missed));
    let said = mo.session().say(&c, "a secret", None).await.unwrap();
    assert_eq!(mo.refused(&said).await, "enc_closed");
    // Reading goes on, and what was missed says so.
    mo.page(&c).await;
    mo.reads(&c, &id, "before").await;
    let closed = mo.message(&c, &missed).unwrap();
    assert_eq!(closed.shut, Some(Shut::NoKey));
    // Also after the program was started again.
    mo.again(&server, true).await;
    let strangers = vec![ada.id()];
    mo.access(&c, Access::Unproven { strangers }).await;
    // And as a new device, whose keys know her by now: that is no yes.
    for closed in [false, true] {
        mo.until("his device", |p| !p.state.devices.is_empty())
            .await;
        if closed {
            drop(mo.session.take());
            mo.devices = Devices::new("native", "", None);
            tokio::time::sleep(Duration::from_millis(300)).await;
            mo.devices = Devices::new("native", &mo.dir, Some([7; 32]));
        }
        let before = mo
            .state
            .devices
            .iter()
            .find(|d| d.here)
            .unwrap()
            .key
            .clone();
        mo.devices.renew(server.key.id(), mo.me.id()).await.unwrap();
        mo.again(&server, true).await;
        let strangers = vec![ada.id()];
        mo.access(&c, Access::Unproven { strangers }).await;
        mo.until("his device", |p| !p.state.devices.is_empty())
            .await;
        let here = mo.state.devices.iter().find(|d| d.here).unwrap();
        assert_ne!(here.key, before);
        mo.page(&c).await;
        mo.reads(&c, &id, "before").await;
        let said = mo.session().say(&c, "a secret", None).await.unwrap();
        assert_eq!(mo.refused(&said).await, "enc_closed");
    }
    assert!(!format!("{:?}", server.lock().messages).contains("a secret"));
    // A yes to others than are there is none.
    let act = mo.session().accept(&c, &[olivia.id()]).await.unwrap();
    assert_eq!(mo.refused(&act).await, "enc_not_now");
    assert!(matches!(mo.of(&c).access, Access::Unproven { .. }));
    let act = mo.session().accept(&c, &[ada.id()]).await.unwrap();
    mo.acted(&act).await;
    mo.open(&c).await;
    let said = mo.session().say(&c, "fine", None).await.unwrap();
    ada.reads(&c, &said, "fine").await;
}

/// The server cannot look who is called, so the client does: what is unread,
/// and only those whom the rules let call everybody.
#[tokio::test]
async fn unread_messages_that_call_somebody_are_counted() {
    let server = Shared::start().await;
    let (mut olivia, mut mo, c) = two(&server).await;
    let first = olivia.session().say(&c, "first", None).await.unwrap();
    mo.reads(&c, &first, "first").await;
    mo.session()
        .request(Request::Read {
            channel: c.clone(),
            seq: 1,
        })
        .await
        .unwrap();
    mo.until("read", |p| {
        p.frames.iter().any(|f| matches!(f, Frame::Read { .. }))
    })
    .await;
    drop(mo.session.take());
    let mut ada = Person::new(&server, "Ada").await;
    ada.until("her device", |p| !p.state.devices.is_empty())
        .await;
    olivia.let_in(&c, &[ada.id()]).await;
    ada.people(&c, 3).await;
    let at = json!({"at": [mo.id()]}).to_string();
    let mut last = String::new();
    // A keeper may call all, she may not.
    for (who, meta) in [
        (&ada, at.as_str()),
        (&ada, r#"{"all":true}"#),
        (&olivia, r#"{"all":true}"#),
        (&olivia, r#"{"here":true}"#),
    ] {
        last = who.session().say(&c, "x", Some(meta)).await.unwrap();
    }
    for _ in 0..60 {
        last = ada.session().say(&c, "x", None).await.unwrap();
    }
    ada.reads(&c, &last, "x").await;
    mo.frames.clear();
    mo.again(&server, false).await;
    // Meanwhile he reads there himself, and gets what he asked for.
    mo.open(&c).await;
    mo.page(&c).await;
    mo.until("the count", |p| p.state.channel(&c).unwrap().mentions == 2)
        .await;
    assert!(!mo.state.more_mentions(&c));
    // Another `ready` of the same connection reads nothing for him.
    let n = mo.frames.len();
    let lines = server.lock().lines_of(&mo.id());
    for line in lines {
        server.lock().ready_again(line);
    }
    mo.until("a ready", |p| {
        p.frames
            .iter()
            .skip(n)
            .any(|f| matches!(f, Frame::Ready(_)))
    })
    .await;
    assert_eq!(mo.state.channel(&c).unwrap().mentions, 2);
    let pages = mo.frames.iter();
    let pages = pages.filter(|f| matches!(f, Frame::History { .. })).count();
    assert_eq!(pages, 1, "those that were asked for to count are not his");
    // What comes from now on says so itself.
    let called = olivia.session().say(&c, "x", Some(r#"{"here":true}"#));
    let called = called.await.unwrap();
    mo.reads(&c, &called, "x").await;
    assert!(mo.message(&c, &called).unwrap().ping);
    let not = ada.session().say(&c, "x", Some(r#"{"all":true}"#));
    let not = not.await.unwrap();
    mo.reads(&c, &not, "x").await;
    let m = mo.message(&c, &not).unwrap();
    assert!(!m.ping && m.meta.is_none());
}

/// Taken out by a signed action, the channel is closed and its keys stay for
/// a while; left by one's own press, all of it goes at once.
#[tokio::test]
async fn who_goes_and_how() {
    let server = Shared::start().await;
    let (mut olivia, mut mo, c) = two(&server).await;
    let mut ada = Person::new(&server, "Ada").await;
    ada.until("her device", |p| !p.state.devices.is_empty())
        .await;
    olivia.let_in(&c, &[ada.id()]).await;
    ada.people(&c, 3).await;
    let keys = |p: &Person| {
        let of = p.dir.join(server.key.id()).join(p.me.id());
        let all = std::fs::read_dir(of).unwrap();
        let name = |e: std::io::Result<std::fs::DirEntry>| e.unwrap().file_name();
        let all: Vec<String> = all
            .map(|e| name(e).to_string_lossy().into_owned())
            .collect();
        let of = |kind: &str| {
            let names = all.iter().filter(|n| n.starts_with(kind));
            names.count()
        };
        // The lines go and stay with the keys.
        assert_eq!(of("keys-"), of("lines-"), "{all:?}");
        of("keys-")
    };
    mo.people(&c, 3).await;
    let act = olivia.session().take_out(&c, &[ada.id()]).await.unwrap();
    olivia.acted(&act).await;
    ada.until("closed", |p| p.state.channel(&c).is_none()).await;
    let why = Some(Ended::TakenOut {
        by: Some(olivia.id()),
    });
    assert_eq!(ada.of(&c).access, Access::Closed { why });
    assert_eq!(ada.state.missing().count(), 0);
    assert_eq!(keys(&ada), 1);
    mo.people(&c, 2).await;
    let taken_out = What::TakenOut {
        who: vec![ada.id()],
    };
    assert!(mo.lines(&c).contains(&taken_out), "{:?}", mo.lines(&c));
    // She can come back.
    olivia.let_in(&c, &[ada.id()]).await;
    ada.people(&c, 3).await;

    let act = mo.session().leave_channel(&c).await.unwrap();
    mo.acted(&act).await;
    let left = Access::Closed {
        why: Some(Ended::Left),
    };
    mo.access(&c, left.clone()).await;
    assert_eq!((keys(&mo), mo.state.missing().count()), (0, 0));
    // Somebody was asked to take him out, and did.
    let taken_out = What::TakenOut { who: vec![mo.id()] };
    olivia
        .until("him gone", |p| p.lines(&c).contains(&taken_out))
        .await;
    ada.people(&c, 2).await;

    // Deleted by who made it.
    let delete = schatter_core::wire::Action::ChannelDelete { id: c.clone() };
    olivia.session().act(&delete).await.unwrap();
    olivia.access(&c, left).await;
    let why = Some(Ended::Deleted { by: olivia.id() });
    let deleted = Access::Closed { why };
    ada.access(&c, deleted.clone()).await;
    // Also for a program that was started again since.
    ada.again(&server, true).await;
    ada.access(&c, deleted).await;
    assert!(ada.state.channel(&c).is_none());
    assert_eq!((keys(&olivia), keys(&ada)), (0, 1));
    assert_eq!(ada.state.missing().count(), 0);
}

/// The channel that is open stays there over a lost connection and every
/// `ready`, until the server has said which there are: else a program would
/// open another, and the next line would go there in the clear.
#[tokio::test]
async fn an_open_channel_does_not_vanish_while_the_server_has_not_answered() {
    let server = Shared::start().await;
    let (_olivia, mut mo, c) = two(&server).await;
    server.lock().mute = true;
    mo.again(&server, false).await;
    for _ in 0..3 {
        // One as at the login, without it: what a server may say at any time.
        let ready = server.lock().bare_ready(&mo.id());
        server.lock().send_to(&mo.id(), &ready);
    }
    let end = json!({"t": "poked", "id": "x"});
    server.lock().send_to(&mo.id(), &end);
    while !mo.frames.iter().any(|f| matches!(f, Frame::Poked { .. })) {
        assert!(mo.next().await);
        assert!(mo.state.channel(&c).is_some(), "the row");
        let is = mo.of(&c);
        assert!(!is.missing && !matches!(is.access, Access::Closed { .. }));
    }
    // Once it has answered without it, that is said, and it is still known.
    server.lock().mute = false;
    server.lock().mls.rooms.clear();
    mo.again(&server, false).await;
    mo.until("missing", |p| p.of(&c).missing).await;
    assert!(mo.state.channel(&c).is_none());
    assert!(
        mo.state.encrypted(&"c5".repeat(16)).is_none(),
        "never there"
    );
}

/// Nobody is let in who has no device, and that is said.
#[tokio::test]
async fn who_has_no_device_cannot_be_let_in() {
    let server = Shared::start().await;
    let (mut olivia, mut mo, c) = two(&server).await;
    let nobody = Identity::generate("x").unwrap().id().to_owned();
    let act = olivia
        .session()
        .let_in(&c, std::slice::from_ref(&nobody))
        .await
        .unwrap();
    assert_eq!(olivia.refused(&act).await, "enc_no_device");
    assert!(olivia.frames.iter().any(|f| matches!(f, Frame::Encrypted(n)
        if matches!(&**n, News::NoDevice { users, .. } if *users == [nobody.clone()]))));
    // Who is no keeper cannot.
    let act = mo.session().let_in(&c, &[nobody]).await.unwrap();
    assert_eq!(mo.refused(&act).await, "enc_not_now");
    // One press right after another waits for it, in order.
    let mut ada = Person::new(&server, "Ada").await;
    ada.until("her device", |p| !p.state.devices.is_empty())
        .await;
    let her = [ada.id()];
    let mut acts = Vec::new();
    for _ in 0..2 {
        acts.push(olivia.session().let_in(&c, &her).await.unwrap());
        acts.push(olivia.session().take_out(&c, &her).await.unwrap());
    }
    for act in &acts {
        olivia.acted(act).await;
    }
    olivia.people(&c, 2).await;
    let went = |w: &What| matches!(w, What::TakenOut { .. });
    assert_eq!(olivia.lines(&c).iter().filter(|w| went(w)).count(), 2);
    mo.people(&c, 2).await;
    // Somebody on the server's list who waits to be let in stays on it; and
    // where it lacks somebody who is in, it is not signed.
    let waits = Identity::generate("x").unwrap().id().to_owned();
    let on_list = |user: &str, on: bool| {
        let mut hub = server.lock();
        let list = &mut hub.mls.rooms.get_mut(&c).unwrap().list;
        match on {
            true => list.insert(user.to_owned()),
            false => list.remove(user),
        }
    };
    on_list(&waits, true);
    olivia.let_in(&c, &her).await;
    assert!(on_list(&waits, false), "it was still there");
    on_list(&mo.id(), false);
    let act = olivia.session().take_out(&c, &her).await.unwrap();
    assert_eq!(olivia.refused(&act).await, "enc_not_now");
    on_list(&mo.id(), true);
    let act = olivia.session().take_out(&c, &her).await.unwrap();
    olivia.acted(&act).await;
    // Another keeper can, and the first one is one still.
    let both = [olivia.id(), mo.id()];
    let act = olivia.session().name_keepers(&c, &both).await.unwrap();
    olivia.acted(&act).await;
    mo.until("a keeper", |p| p.of(&c).keeper).await;
    let line = What::Keeper {
        by: olivia.id(),
        who: mo.id(),
    };
    assert!(mo.lines(&c).contains(&line));
}

/// Two programs with one folder would undo each other's steps.
#[tokio::test]
async fn a_folder_has_one_program() {
    let server = Shared::start().await;
    let mut olivia = Person::new(&server, "Olivia").await;
    let c = olivia.make().await;
    let other = Devices::new("native", &olivia.dir, Some([7; 32]));
    let options = server.options(&other);
    let (mut session, _) = Session::connect(&olivia.me, &options).await.unwrap();
    let news = loop {
        match session.next().await.unwrap() {
            Event::Frame(Frame::Encrypted(news)) => break *news,
            Event::Closed(why) => panic!("{why:?}"),
            _ => {}
        }
    };
    let why = schatter_core::wire::Trouble::InUse;
    assert_eq!(news, News::Trouble { why });
    // All of it goes with the server.
    drop(olivia.session.take());
    olivia
        .devices
        .forget(server.key.id(), olivia.me.id())
        .await
        .unwrap();
    assert!(
        !olivia
            .dir
            .join(server.key.id())
            .join(olivia.me.id())
            .exists()
    );
    assert!(now() > 0 && !c.is_empty());
}

/// What cannot be written down is not sent: after a crash nobody would know
/// of it.
#[tokio::test]
async fn nothing_goes_out_that_is_not_on_the_disk() {
    let server = Shared::start().await;
    let (mut olivia, mut mo, c) = two(&server).await;
    std::fs::remove_dir_all(&olivia.dir).unwrap();
    server.lock().heard.clear();
    let both = [olivia.id(), mo.id()];
    let act = olivia.session().name_keepers(&c, &both).await.unwrap();
    assert_eq!(olivia.refused(&act).await, "enc_closed");
    let why = Broken::Storage;
    assert_eq!(olivia.of(&c).access, Access::Broken { why });
    let said = olivia.session().say(&c, "a secret", None).await.unwrap();
    assert_eq!(olivia.refused(&said).await, "enc_closed");
    let of = |f: &&Frame| matches!(f, Frame::Error { reference, .. } if reference.as_deref() == Some(&act));
    assert_eq!(olivia.frames.iter().filter(of).count(), 1);
    let sent = |f: &serde_json::Value| f["t"] == "mls_commit" || f["t"] == "send";
    assert!(!server.lock().heard.iter().any(sent));
    // The others go on.
    let said = mo.session().say(&c, "still here", None).await.unwrap();
    mo.reads(&c, &said, "still here").await;
}

/// Somebody with the identity file takes this device out and comes with one of
/// their own: whoever uses this one again is told of theirs. Also where the
/// device's file, or the list of who was told of, is damaged meanwhile.
#[tokio::test]
async fn a_device_that_came_while_this_one_was_out_is_named() {
    for damaged in ["", "device", "more"] {
        let server = Shared::start().await;
        let (_olivia, mut mo, c) = two(&server).await;
        mo.until("his device", |p| !p.state.devices.is_empty())
            .await;
        mo.stop().await;
        let mut thief = Person::with(&server, mo.me.clone(), "web").await;
        thief.people(&c, 3).await;
        let here = thief.state.devices.iter().find(|d| d.here);
        let theirs = here.unwrap().key.clone();
        mo.devices = Devices::new("native", &mo.dir, Some([7; 32]));
        if damaged.is_empty() {
            let (server, me) = (server.key.id(), mo.me.id());
            mo.devices.renew(server, me).await.unwrap();
        } else {
            let of = mo.dir.join(server.key.id()).join(mo.me.id());
            std::fs::write(of.join(damaged), b"\0damaged").unwrap();
        }
        mo.frames.clear();
        mo.again(&server, true).await;
        mo.until("theirs", |p| {
            p.frames.iter().any(|f| {
                matches!(f, Frame::Encrypted(news)
                    if matches!(&**news, News::Devices { new, .. } if new.contains(&theirs)))
            })
        })
        .await;
    }
}

/// A folder that was copied, or put back from a backup, makes two programs one
/// device. One gives way and begins anew by itself, and both read and write in
/// the end. A second time within a day it waits for its person, as a device
/// that was taken back does, also after the program was started again.
#[tokio::test]
async fn two_programs_on_one_copied_folder_come_to_rest() {
    let server = Shared::start().await;
    let (mut olivia, mut mo, c) = two(&server).await;
    let old = olivia.session().say(&c, "old", None).await.unwrap();
    mo.reads(&c, &old, "old").await;
    let key = |p: &Person| {
        let here = p.state.devices.iter().find(|d| d.here);
        here.map(|d| d.key.clone())
    };
    let stopped = |p: &Person| {
        p.frames.iter().any(|f| {
            matches!(f, Frame::Error { code, reference, .. }
                if code == "device_copied" && reference.as_deref() == Some("mls_device"))
        })
    };
    let mut first = key(&olivia).unwrap();
    for again in [false, true] {
        olivia.stop().await;
        let mut twin = Person::with(&server, olivia.me.clone(), "native").await;
        twin.stop().await;
        hub::copy(&olivia.dir, &twin.dir);
        for p in [&mut olivia, &mut twin] {
            p.frames.clear();
            p.again(&server, true).await;
            p.open(&c).await;
            assert_eq!(key(p).as_ref(), Some(&first));
        }
        // The one makes a change, and the other sees its own key at work.
        let (me, him) = (olivia.id(), mo.id());
        let keepers = if again { vec![me] } else { vec![me, him] };
        let act = twin.session().name_keepers(&c, &keepers).await.unwrap();
        twin.acted(&act).await;
        if again {
            // At once, at the next connection and after a start.
            for start in [None, Some(false), Some(true)] {
                if let Some(start) = start {
                    olivia.frames.clear();
                    olivia.again(&server, start).await;
                }
                olivia.until("it has stopped", stopped).await;
                let said = olivia.session().say(&c, "x", None).await.unwrap();
                assert_eq!(olivia.refused(&said).await, "device_copied");
                let pressed = olivia.session().name_keepers(&c, &keepers).await;
                let pressed = pressed.unwrap();
                assert_eq!(olivia.refused(&pressed).await, "device_copied");
                let taken_back =
                    |f: &Frame| matches!(f, Frame::Error { code, .. } if code == "no_device");
                assert!(!olivia.frames.iter().any(taken_back));
            }
            let id = olivia.me.id().to_owned();
            olivia.devices.renew(server.key.id(), &id).await.unwrap();
            olivia.again(&server, true).await;
        } else {
            olivia.closed().await;
            olivia.again(&server, false).await;
        }
        olivia
            .until("a new device", |p| key(p).is_some_and(|k| k != first))
            .await;
        olivia.open(&c).await;
        twin.open(&c).await;
        assert_eq!(key(&twin).as_ref(), Some(&first));
        for p in [&mut olivia, &mut twin] {
            p.page(&c).await;
            p.reads(&c, &old, "old").await;
            let id = p.session().say(&c, "here", None).await.unwrap();
            mo.reads(&c, &id, "here").await;
        }
        // It is no stranger to itself.
        let new = |f: &Frame| {
            matches!(f, Frame::Encrypted(news)
                if matches!(&**news, News::Devices { new, .. } if new.contains(&first)))
        };
        let own = key(&olivia).unwrap();
        let told = |f: &Frame| {
            matches!(f, Frame::Encrypted(news)
                if matches!(&**news, News::Devices { new, .. } if new.contains(&own)))
        };
        assert!(!olivia.frames.iter().any(|f| new(f) || told(f)));
        first = own;
    }
}
