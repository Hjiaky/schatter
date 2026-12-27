//! Sealed conversations: the bytes, which the web client is held to as well
//! (`dm-vectors.json`, `client/scripts/dm.check.mjs`), and two people who
//! write to each other on the real server, which is not to find out what.

// Tests may end on what they did not expect; the code they test may not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::sync::{Arc, Mutex};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::{Client, join, start_with, wait, with_owner};
use schatter_core::dm::{Conversation, MAX_CHARS, Purpose, sealed_file_len};
use schatter_core::ephemeral::{self, Incoming, Piece};
use schatter_core::wire::{Dm, Frame, Message, Request};
use schatter_core::{Identity, Options, Pins, Seal, Session, State, new_id};
use serde_json::Value;

fn vectors() -> Value {
    serde_json::from_str(include_str!("dm-vectors.json")).unwrap()
}

fn text<'a>(of: &'a Value, key: &str) -> &'a str {
    of[key].as_str().unwrap_or_else(|| panic!("{key} in {of}"))
}

fn nonce(of: &Value) -> [u8; 24] {
    hex::decode(text(of, "nonce")).unwrap().try_into().unwrap()
}

fn purpose(of: &Value) -> Purpose {
    match text(of, "purpose") {
        "msg" => Purpose::Message,
        "edit" => Purpose::Edit,
        "eph" => Purpose::Ephemeral,
        other => panic!("{other}"),
    }
}

fn people(v: &Value) -> Vec<Identity> {
    let all = v["people"].as_array().unwrap().iter();
    all.map(|p| {
        let id = Identity::from_secret_hex(text(p, "secret"), text(p, "name")).unwrap();
        assert_eq!(id.id(), text(p, "id"));
        id
    })
    .collect()
}

#[test]
fn both_sides_seal_to_the_same_bytes_as_the_web_client_and_open_its() {
    let v = vectors();
    let server = text(&v, "server");
    let [ada, mo, eve] = &people(&v)[..] else {
        panic!()
    };
    let talks = [(ada, mo), (mo, ada)].map(|(me, peer)| {
        let talk = Conversation::new(me, server, peer.id()).unwrap();
        assert_eq!(talk.channel(), text(&v, "channel"));
        talk
    });
    let outsider = Conversation::new(eve, server, ada.id()).unwrap();
    for talk in &talks {
        for t in v["texts"].as_array().unwrap() {
            let what = text(t, "what");
            let (author, id, meta) = (text(t, "author"), text(t, "id"), text(t, "meta"));
            let sealed = talk.seal_with(purpose(t), author, id, meta, text(t, "text"), nonce(t));
            let content = text(t, "content");
            assert_eq!(sealed.as_deref(), Some(content), "{what}");
            let opened = talk.open(purpose(t), author, id, content);
            let inside = Some((meta.to_owned(), text(t, "text").to_owned()));
            assert_eq!(opened, inside, "{what}");
            assert_eq!(outsider.open(purpose(t), author, id, content), None);
        }
        for f in v["files"].as_array().unwrap() {
            let what = text(f, "what");
            let n = |key: &str| f[key].as_u64().unwrap() as usize;
            let (author, id, at, size) = (text(f, "author"), text(f, "id"), n("at"), n("size"));
            let data: Vec<u8> = (0..size)
                .map(|k| ((k * 7 + n("first")) % 251) as u8)
                .collect();
            let sealed = STANDARD.decode(text(f, "sealed")).unwrap();
            assert_eq!(sealed.len() as u64, sealed_file_len(size as u64));
            let made = talk.seal_file_with(author, id, at, &data, nonce(f));
            assert!(made.as_deref() == Some(&*sealed), "{what}");
            let open = |id: &str, at, size, sealed: &[u8]| {
                talk.open_file(author, id, at, size as u64, sealed)
            };
            assert!(open(id, at, size, &sealed) == Some(data), "{what}");
            assert!(open(id, at + 1, size, &sealed).is_none());
            assert!(open(&format!("{id}x"), at, size, &sealed).is_none());
            assert!(open(id, at, size - 1, &sealed).is_none());
            let mut broken = sealed;
            broken[50] ^= 1;
            assert!(open(id, at, size, &broken).is_none());
        }
        for r in v["refused"].as_array().unwrap() {
            let (author, id) = (text(r, "author"), text(r, "id"));
            let opened = talk.open(purpose(r), author, id, text(r, "content"));
            assert_eq!(opened, None, "{}", text(r, "what"));
        }
    }
    for n in v["nobody"].as_array().unwrap() {
        let talk = Conversation::new(ada, server, text(n, "id"));
        assert!(talk.is_none(), "{}", text(n, "what"));
    }
    assert!(Conversation::new(ada, server, ada.id()).is_none());
}

#[test]
fn whatever_is_changed_nothing_opens_and_nothing_breaks() {
    let v = vectors();
    let [ada, mo, _] = &people(&v)[..] else {
        panic!()
    };
    let talk = Conversation::new(ada, text(&v, "server"), mo.id()).unwrap();
    let seal = |text: &str| talk.seal(Purpose::Message, ada.id(), "samesamesamesame1", "", text);
    let open = |sealed: &[u8]| {
        let content = STANDARD.encode(sealed);
        talk.open(Purpose::Message, ada.id(), "samesamesamesame1", &content)
    };
    // Each time another nonce, and one of nine lengths.
    let (one, two) = (seal("same").unwrap(), seal("same").unwrap());
    assert!(one != two && one.len() == two.len());
    for n in [0, 1, 125, 126, 2000, MAX_CHARS] {
        for text in ["x".repeat(n), "🦀".repeat(n)] {
            let sealed = STANDARD.decode(seal(&text).unwrap()).unwrap();
            assert!(schatter_proto::sealed_len_ok(sealed.len()), "{n}");
            assert_eq!(open(&sealed).unwrap().1, text);
        }
    }
    // A server cannot count what it cannot read, so nobody seals more.
    assert!(seal(&"x".repeat(MAX_CHARS + 1)).is_err());
    assert!(seal(&"🦀".repeat(MAX_CHARS + 1)).is_err());
    let raw = STANDARD.decode(&one).unwrap();
    for at in 0..raw.len() {
        let mut broken = raw.clone();
        broken[at] ^= 1 << (at % 8);
        assert_eq!(open(&broken), None);
        assert_eq!(open(&raw[..at]), None);
        let mut longer = raw.clone();
        longer.resize(raw.len() + at + 1, 7);
        assert_eq!(open(&longer), None);
    }
}

// ------------------------------------------------------ on the real server

/// The next message in the conversation, as its session passes it on.
async fn heard(client: &mut Client) -> Message {
    wait(client, |f| match f {
        Frame::Message { m } => Some(m.clone()),
        _ => None,
    })
    .await
}

async fn open_dm(client: &mut Client, peer: &str) -> Dm {
    let user = peer.to_owned();
    client.request(Request::DmOpen { user }).await.unwrap();
    wait(client, |f| match f {
        Frame::Dm { dm } if dm.peer == peer => Some(dm.clone()),
        _ => None,
    })
    .await
}

/// Waits until the server passed on that `peer` can open sealed messages.
async fn stated(client: &mut Client, peer: &str) {
    wait(client, |f| match f {
        Frame::Member { member } if member.id == peer && member.dm_key.is_some() => Some(()),
        _ => None,
    })
    .await;
}

/// Everything under the server's directory.
fn on_disk(dir: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(on_disk(&path));
        } else {
            let bytes = std::fs::read(&path).unwrap_or_default();
            out.push((path, bytes));
        }
    }
    out
}

fn holds(disk: &[(std::path::PathBuf, Vec<u8>)], needle: &str) -> bool {
    let found = |b: &[u8]| b.windows(needle.len()).any(|w| w == needle.as_bytes());
    disk.iter().any(|(_, bytes)| found(bytes))
}

#[tokio::test]
async fn two_people_write_and_the_server_does_not_find_out_what() {
    let (server, olivia, mut hers, ready) = with_owner().await;
    let mut her = State::new(ready);
    let (gus, mut his, ready) = join(&server, &mut hers, "Gus").await;
    let mut him = State::new(ready);
    // Each says once that they can, without being told to.
    stated(&mut hers, gus.id()).await;
    let dm = open_dm(&mut his, olivia.id()).await;
    him.apply(&Frame::Dm { dm: dm.clone() });
    assert_eq!(him.seals(&dm.channel), Some(true));
    assert_eq!(him.seals("nowhere"), None);

    let secret = "the spare key is under the blue pot";
    let id = his.say(&dm.channel, secret, None).await.unwrap();
    let m = heard(&mut hers).await;
    assert_eq!((m.id.as_str(), m.content.as_str()), (id.as_str(), secret));
    assert!(m.verified && m.seal == Seal::Open && m.meta.is_none());
    let mine = heard(&mut his).await;
    assert_eq!((mine.content.as_str(), mine.seal), (secret, Seal::Open));

    // An answer with a bot's commands: what it answers is seen by the
    // server, what is offered is not.
    let meta = format!(
        r#"{{"re":"{id}","at":["{}"],"cmds":["/bluepot"]}}"#,
        gus.id()
    );
    let answer = "thanks, taken\nfrom the blue pot";
    let reply = hers.say(&dm.channel, answer, Some(&meta)).await.unwrap();
    let m = heard(&mut his).await;
    assert_eq!((m.content.as_str(), m.seal), (answer, Seal::Open));
    let shown: Value = serde_json::from_str(m.meta.as_deref().unwrap()).unwrap();
    assert_eq!(shown, serde_json::json!({"re": id, "cmds": ["/bluepot"]}));
    him.apply(&Frame::Message { m });

    // An edit, which names no author: whoever keeps the message takes it.
    let edited = "thanks, taken from under the blue pot";
    hers.edit(&dm.channel, &reply, edited, Some(&meta))
        .await
        .unwrap();
    let frame = wait(&mut his, |f| {
        matches!(f, Frame::Edited { .. }).then(|| f.clone())
    })
    .await;
    him.apply(&frame);
    let kept = him.log(&dm.channel).unwrap().messages.last().unwrap();
    assert_eq!((kept.content.as_str(), kept.seal), (edited, Seal::Open));
    assert!(kept.verified && kept.edit.is_some());
    let offered = schatter_core::wire::commands_in(kept.meta.as_deref());
    assert_eq!(offered, ["/bluepot"]);

    // The history, and a message by its id, on another device of hers that
    // has only the key.
    let (second, ready) = Session::connect(&olivia, &server.options()).await.unwrap();
    let mut second = Client::from(second);
    let mut fresh = State::new(ready);
    let channel = dm.channel.clone();
    let history = Request::History {
        channel: channel.clone(),
        before: None,
        after: None,
        around: None,
        limit: None,
    };
    second.request(history).await.unwrap();
    let page = wait(&mut second, |f| {
        matches!(f, Frame::History { .. }).then(|| f.clone())
    })
    .await;
    fresh.apply(&page);
    let log = &fresh.log(&channel).unwrap().messages;
    let texts: Vec<&str> = log.iter().map(|m| m.content.as_str()).collect();
    assert_eq!(texts, [secret, edited]);
    assert!(log.iter().all(|m| m.verified && m.seal == Seal::Open));
    let ids = vec![id.clone()];
    let one = Request::MessagesGet {
        channel: channel.clone(),
        ids,
    };
    second.request(one).await.unwrap();
    let got = wait(&mut second, |f| match f {
        Frame::Messages { messages, .. } => Some(messages.clone()),
        _ => None,
    })
    .await;
    assert_eq!(got[0].content, secret);
    her.apply(&Frame::Dm { dm });

    // Nothing of it is anywhere in what the server keeps.
    let disk = on_disk(&server.dir);
    assert!(holds(&disk, &id), "the message itself is there");
    for plain in ["blue pot", "/bluepot", "thanks"] {
        assert!(!holds(&disk, plain), "{plain}");
    }
}

#[tokio::test]
async fn ephemeral_messages_and_their_files_go_sealed_too() {
    let (server, olivia, mut hers, _) = with_owner().await;
    let (gus, mut his, ready) = join(&server, &mut hers, "Gus").await;
    stated(&mut hers, gus.id()).await;
    let channel = open_dm(&mut his, olivia.id()).await.channel;
    let most = ready.server.limits.eph_piece;

    let datas = [
        (0..most + 1000)
            .map(|i| (i % 251) as u8)
            .collect::<Vec<u8>>(),
        b"-----BEGIN KEY-----".to_vec(),
    ];
    let files: Vec<ephemeral::File> = datas
        .iter()
        .enumerate()
        .map(|(n, data)| ephemeral::File {
            name: format!("bank-key-{n}.pem"),
            size: data.len() as u64,
            hash: ephemeral::hash(data),
            mime: "text/plain".into(),
            spoiler: n == 1,
        })
        .collect();
    let id = new_id().unwrap();
    let data = datas.iter().cloned().map(Arc::new).collect();
    let packed = his.pack(&channel, &id, &files, data).unwrap();
    assert!(packed.len() > (most + 1000) as u64);
    // Packed for this message and no other.
    let other = new_id().unwrap();
    let refused = his.ephemeral_as(&other, &channel, "x", &packed, 60).await;
    assert!(refused.is_err());
    his.ephemeral_as(&id, &channel, "the code is 4711", &packed, 60)
        .await
        .unwrap();
    wait(&mut his, |f| match f {
        Frame::EphSent { relay, .. } => relay.then_some(()),
        _ => None,
    })
    .await;
    let e = wait(&mut hers, |f| match f {
        Frame::Eph { e } => Some(e.clone()),
        _ => None,
    })
    .await;
    assert_eq!(
        (e.content.as_str(), e.seal),
        ("the code is 4711", Seal::Open)
    );
    let listed = ephemeral::files(e.meta.as_deref()).unwrap();
    assert_eq!(listed, files, "named as the files are, not as they travel");

    let mut incoming = Incoming::of(&e, &listed);
    let mut whole = Vec::new();
    for (n, data) in packed.data().iter().enumerate() {
        for (at, piece) in data.chunks(most).enumerate() {
            let at = (at * most) as u64;
            his.eph_piece(&id, n as u32, at, piece).await.unwrap();
            wait(&mut his, |f| {
                matches!(f, Frame::EphAck { .. }).then_some(())
            })
            .await;
            let (file, at, piece) = wait(&mut hers, |f| match f {
                Frame::EphPiece { file, at, data, .. } => Some((*file, *at, data.clone())),
                _ => None,
            })
            .await;
            assert!(!piece.contains("BEGIN"));
            match incoming.take(file, at, &piece).unwrap() {
                Piece::More => assert!(incoming.got(n) <= files[n].size),
                Piece::Whole { data, .. } => whole.push(data),
            }
        }
    }
    assert!(whole == datas && incoming.over());

    // A text alone.
    his.ephemeral(&channel, "burn after reading", 60)
        .await
        .unwrap();
    let e = wait(&mut hers, |f| match f {
        Frame::Eph { e } => Some(e.clone()),
        _ => None,
    })
    .await;
    assert_eq!(
        (e.content.as_str(), e.seal),
        ("burn after reading", Seal::Open)
    );
    assert!(e.meta.is_none());
}

/// Someone whose client is from before this: it says nothing, and what is
/// written to them stays readable. From the moment they have one that says
/// so, nothing goes out in the clear any more.
#[tokio::test]
async fn it_begins_when_the_other_one_can_and_does_not_end() {
    // A server that does not list the feature gets no statements.
    let old = start_with(&["--open", "--only-features=act,dm"]).await;
    let olivia = Identity::generate("Olivia").unwrap();
    let gus = Identity::generate("Gus").unwrap();
    let pins = Pins::new();
    let written = Arc::new(Mutex::new(String::new()));
    let keep = written.clone();
    pins.on_change(move |text| *keep.lock().unwrap() = text.to_owned());
    let options = |pins: &Pins| Options {
        pins: pins.clone(),
        ..old.options()
    };
    let connect = |who: Identity, options: Options| async move {
        let (session, ready) = Session::connect(&who, &options).await.unwrap();
        (Client::from(session), ready)
    };
    let (mut his, _) = connect(gus.clone(), old.options()).await;
    let (mut hers, ready) = connect(olivia.clone(), options(&pins)).await;
    let mut her = State::new(ready);
    let dm = open_dm(&mut hers, gus.id()).await;
    her.apply(&Frame::Dm { dm: dm.clone() });
    assert_eq!(her.seals(&dm.channel), Some(false));
    hers.say(&dm.channel, "in the clear", None).await.unwrap();
    let m = heard(&mut his).await;
    assert_eq!((m.content.as_str(), m.seal), ("in the clear", Seal::Plain));

    // He says he can, as a newer client of his would.
    let ts = 1_700_000_000_000;
    let payload = schatter_proto::dm_key_payload(his.server_id(), 1, ts);
    let sig = gus.sign(&payload);
    let statement = schatter_core::wire::DmKey { enc: 1, ts, sig };
    his.request(Request::DmKey(statement)).await.unwrap();
    stated(&mut hers, gus.id()).await;
    // What is asked of a state is as of now: no frame has to be taken in.
    assert_eq!(her.seals(&dm.channel), Some(true));
    hers.say(&dm.channel, "sealed", None).await.unwrap();
    let m = heard(&mut his).await;
    assert_eq!((m.content.as_str(), m.seal), ("sealed", Seal::Open));
    assert!(written.lock().unwrap().contains(&gus.id()[..16]));

    // A sealed message is as good as a statement: his other client has
    // seen neither until it reads this.
    let (mut second, ready) = connect(gus.clone(), old.options()).await;
    let him = State::new(ready);
    assert_eq!(him.seals(&dm.channel), Some(false));
    hers.say(&dm.channel, "again", None).await.unwrap();
    heard(&mut second).await;
    assert_eq!(him.seals(&dm.channel), Some(true));

    // The next run of her program, from what was written down.
    let again = Pins::read(&written.lock().unwrap());
    assert!(again.has(hers.server_id(), gus.id()));
    assert!(!again.has(hers.server_id(), olivia.id()));
    assert!(!again.has(gus.id(), gus.id()), "of another server");
}

/// On the real server, which is honest and lists no conversation nobody has
/// written in: one is opened, the connection is lost, and the first message
/// goes out after that. The program kept its state, as each of them does.
#[tokio::test]
async fn the_first_message_after_a_lost_connection_is_sealed() {
    let server = start_with(&["--open"]).await;
    let olivia = Identity::generate("Olivia").unwrap();
    let gus = Identity::generate("Gus").unwrap();
    let options = Options {
        pins: Pins::new(),
        ..server.options()
    };
    let (his, _) = Session::connect(&gus, &server.options()).await.unwrap();
    let mut his = Client::from(his);
    let (hers, ready) = Session::connect(&olivia, &options).await.unwrap();
    let (mut hers, mut her) = (Client::from(hers), State::new(ready));
    let dm = open_dm(&mut hers, gus.id()).await;
    her.apply(&Frame::Dm { dm: dm.clone() });
    drop(hers);

    let (hers, ready) = Session::connect(&olivia, &options).await.unwrap();
    assert!(ready.dms.is_empty(), "as every server does");
    her.apply(&Frame::Ready(Box::new(ready)));
    assert_eq!(her.dms.len(), 1);
    assert_eq!(her.seals(&dm.channel), Some(true));
    hers.say(&dm.channel, "the spare key is out", None)
        .await
        .unwrap();
    let m = heard(&mut his).await;
    assert_eq!((&*m.content, m.seal), ("the spare key is out", Seal::Open));
    // Asked for and written in at once, before the server has answered.
    let ida = Identity::generate("Ida").unwrap();
    let (ida, _) = Session::connect(&ida, &server.options()).await.unwrap();
    let channel = schatter_proto::dm_channel_id(ida.server_id(), ida.user_id(), gus.id());
    let user = gus.id().to_owned();
    ida.request(Request::DmOpen { user }).await.unwrap();
    ida.say(&channel, "the spare key, too", None).await.unwrap();
    let m = heard(&mut his).await;
    assert_eq!((&*m.content, m.seal), ("the spare key, too", Seal::Open));
    assert!(!holds(&on_disk(&server.dir), "the spare key"));
}

#[test]
fn what_is_remembered_ends_in_everyone_and_not_in_nobody() {
    let server = "5e".repeat(32);
    let id = |n: usize| format!("{n:08x}").repeat(8);
    let line = |n: usize| {
        let people: String = (0..n).map(|n| id(n)[..16].to_owned()).collect();
        format!("{server} {people}\n")
    };
    let few = Pins::read(&line(3));
    assert!(few.has(&server, &id(2)) && !few.has(&server, &id(3)));
    assert_eq!(few.text(), line(3));
    let full = Pins::read(&line(Pins::MOST));
    assert!(full.has(&server, &id(Pins::MOST + 7)));
    assert!(!full.has(&"5f".repeat(32), &id(1)), "another server");
    assert_eq!(Pins::read(&line(Pins::MOST + 50)).text(), full.text());
    // What is no such file costs what it says of it, and nothing else.
    for damaged in ["", "\n", "x", &server, &format!("{server} zz\n"), "a b c"] {
        assert!(!Pins::read(damaged).has(&server, &id(1)), "{damaged}");
    }
    let mended = Pins::read(&format!("garbage\n{}", line(3)));
    assert!(mended.has(&server, &id(1)));
    // As many servers as there may be: any other counts as full.
    let many: String = (0..Pins::MOST_SERVERS)
        .map(|n| format!("{} {}\n", id(n), &id(1)[..16]))
        .collect();
    assert!(Pins::read(&many).has(&server, &id(9)));
}
