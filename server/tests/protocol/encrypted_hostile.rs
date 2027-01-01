//! Clients nobody sends out: what an honest machine would not make, made with
//! its own keys, and true things said at the wrong time.

use std::time::Instant;

use schatter_mls::Founding;
use schatter_mls::testing::empty_places;

use super::*;

/// What the device signs with, which stands first on its disk.
fn device_key(dev: &Dev) -> SigningKey {
    SigningKey::from_bytes(dev.store["device"][16..48].try_into().unwrap())
}

/// A group of one device in a tree of 65 536 places, as many as a frame has
/// room for: signed, sound, and a fifth of a second of hashing at every look
/// and every later step, while everybody else waits. A channel does not begin with it,
/// and a keeper does not begin one anew with it.
#[tokio::test(flavor = "multi_thread")]
async fn a_group_in_an_empty_tree() {
    let (server, app, channel, mut devs) = room(&["Mia"]).await;
    let key = device_key(&devs[0]);
    let signs = |said: &[u8]| key.sign(said).to_bytes().to_vec();
    let bad = |state: &State| empty_places(state, 16, &signs);

    let (id, mut frame) = creating(&mut devs[0], "wide").await;
    let state = bad(&serde_json::from_value(frame["state"].clone()).unwrap());
    let act = devs[0].signed(json!({
        "k": "channel_create", "name": "wide", "kind": "text", "enc": 2, "id": id,
        "state": Founding::hash(&state).unwrap(),
    }));
    for (key, value) in serde_json::to_value(act).unwrap().as_object().unwrap() {
        frame[key] = value.clone();
    }
    frame["state"] = serde_json::to_value(&state).unwrap();
    let started = Instant::now();
    devs[0].c.send(frame).await;
    assert_eq!(refusal(&mut devs[0]).await["code"], "mls_refused");
    assert!(!app.db.mls_channels().unwrap().contains(&id));

    let at = devs[0].now();
    let out = devs[0].machine.restart(&channel, &[], None, at).unwrap();
    let Some(Request::MlsRestart {
        generation, state, ..
    }) = out.send.into_iter().next()
    else {
        panic!("a restart");
    };
    let state = bad(&state);
    let said = schatter_proto::group_payload(
        &devs[0].c.server_id,
        &channel,
        generation,
        &Founding::hash(&state).unwrap(),
    );
    let restart = Request::MlsRestart {
        channel: channel.clone(),
        generation,
        state,
        sig: devs[0].c.sign(&said),
        act: None,
    };
    let before = held(&server, &app, &channel);
    devs[0].ask(&restart).await;
    assert_eq!(refusal(&mut devs[0]).await["code"], "mls_refused");
    assert_eq!(held(&server, &app, &channel), before);
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
}

/// True things said again: a commit that was taken, a restart
/// that is over, by who made it and by others. Each changes nothing, and is
/// passed on to nobody.
#[tokio::test(flavor = "multi_thread")]
async fn what_was_said_before() {
    let (server, app, channel, mut devs) = room(&["Mia", "Max"]).await;
    let ids: Vec<String> = devs.iter().map(|d| d.c.id.clone()).collect();
    let mut old = Vec::new();
    for dev in &mut devs {
        dev.held = Some(Vec::new());
    }
    let at = devs[0].now();
    let out = devs[0]
        .machine
        .name_keepers(&channel, &ids[..2], at)
        .unwrap();
    devs[0].done(out).await;
    old.push(commit_of(&mut devs[0], &channel).await);
    for dev in &mut devs {
        dev.held = None;
    }
    devs[0].c.send(old[0].clone()).await;
    let mut all: Vec<&mut Dev> = devs.iter_mut().collect();
    agree(&mut all, &channel).await;
    let at = devs[1].now();
    let out = devs[1].machine.restart(&channel, &[], None, at).unwrap();
    let restart = serde_json::to_value(&out.send[0]).unwrap();
    devs[1].done(out).await;
    old.push(restart);
    let mut all: Vec<&mut Dev> = devs.iter_mut().collect();
    agree(&mut all, &channel).await;

    let before = held(&server, &app, &channel);
    let mut numbered = Vec::new();
    for frame in &old {
        for dev in 0..3 {
            numbered.push((dev, frame.clone()));
            // The same bytes, said to belong to where the group is now.
            let ((generation, epoch), _) = group(&app, &channel);
            let mut now = frame.clone();
            now["generation"] = json!(generation + u32::from(frame["t"] == "mls_restart"));
            now["epoch"] = json!(epoch);
            numbered.push((dev, now));
        }
    }
    for dev in &mut devs {
        settle(&mut [dev]).await;
        dev.came.clear();
    }
    for (dev, frame) in numbered {
        devs[dev].c.send(frame.clone()).await;
        for _ in 0..3 {
            devs[dev].step().await;
        }
        let answered = devs[dev]
            .came
            .iter()
            .any(|f| f["t"] == "error" || f["t"] == "mls_stale");
        assert!(answered, "{}", frame["t"]);
        assert_eq!(held(&server, &app, &channel), before);
        devs[dev].came.clear();
    }
    for dev in &mut devs {
        while dev.step().await {}
        assert!(dev.took("mls_commit").is_empty() && dev.took("mls_restart").is_empty());
    }
}

/// Commits for an epoch that is over cost nothing of the budget for commits.
/// So they have to cost the server little as well: here each has 350 kB, and
/// somebody else asks for something meanwhile.
#[tokio::test(flavor = "multi_thread")]
async fn many_that_come_too_late() {
    let (server, _, channel, mut devs) = room(&["Mia"]).await;
    let junk = "A".repeat(340_000);
    let late = json!({
        "t": "mls_commit", "channel": channel, "generation": 1, "epoch": 0,
        "commit": junk, "info": "AAAA",
    });
    let started = Instant::now();
    for _ in 0..60 {
        devs[1].c.send(late.clone()).await;
    }
    let sent = started.elapsed();
    let (mut other, _) = again(&server, &devs[0].c.key, "x").await;
    other.send(json!({"t": "invite_list"})).await;
    other.recv_t("invites").await;
    println!(
        "sent in {sent:?}, somebody else answered after {:?}",
        started.elapsed()
    );
    assert!(started.elapsed() < Duration::from_secs(5));
}
