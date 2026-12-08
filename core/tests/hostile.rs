//! The core against servers that lie, stall, flood and talk nonsense. A
//! server is not trusted: whatever it does ends in an error or a closed
//! session, never in a panic, a hang or words put in someone's mouth.

// Tests may end on what they did not expect; the code they test may not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::future::Future;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use schatter_core::voice::{Call, VoiceEvent};
use schatter_core::wire::{Frame, MAX_ITEMS, Request};
use schatter_core::{Closed, Error, Event, Identity, Options, Session};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

type Ws = WebSocketStream<TcpStream>;

/// A server that does what `script` says with the first connection.
async fn server<F, Fut>(script: F) -> Options
where
    F: FnOnce(Ws) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        if let Ok(ws) = tokio_tungstenite::accept_async(stream).await {
            script(ws).await;
        }
    });
    let mut options = Options::new(&format!("http://{addr}"));
    options.timeouts.connect = Duration::from_secs(2);
    options.timeouts.handshake = Duration::from_millis(500);
    options.timeouts.idle = Duration::from_millis(600);
    options.timeouts.ping = Duration::from_millis(100);
    options
}

async fn say(ws: &mut Ws, frame: Value) {
    let _ = ws.send(Message::Text(frame.to_string().into())).await;
}

async fn hear(ws: &mut Ws) -> Value {
    loop {
        match ws.next().await {
            Some(Ok(Message::Text(text))) => return serde_json::from_str(text.as_str()).unwrap(),
            Some(Ok(_)) => {}
            _ => return Value::Null,
        }
    }
}

fn info(id: &str) -> Value {
    json!({"id": id, "name": "Trap", "open": true, "version": "0", "features": [],
           "member_invites": false})
}

/// The handshake as an honest server does it, as `key`. Returns the user
/// that logged in.
async fn handshake(ws: &mut Ws, key: &Identity) -> String {
    let hello = hear(ws).await;
    let nonce = "ab".repeat(32);
    let proof = schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
    say(
        ws,
        json!({"t": "challenge", "v": 1, "server": info(key.id()), "nonce": nonce,
               "sig": key.sign(&proof)}),
    )
    .await;
    let auth = hear(ws).await;
    let user = auth["user"].as_str().unwrap().to_owned();
    say(ws, ready(key.id(), &user)).await;
    user
}

fn ready(server: &str, user: &str) -> Value {
    json!({"t": "ready",
           "me": {"id": user, "name": "x", "role": "member", "online": true},
           "server": info(server), "channels": [], "members": [], "voice": []})
}

async fn park(mut ws: Ws) {
    while let Some(Ok(_)) = ws.next().await {}
}

fn me() -> Identity {
    Identity::generate("Olivia").unwrap()
}

async fn connect(options: &Options) -> Result<(Session, schatter_core::wire::Ready), Error> {
    // Whatever a server does, connecting ends, and soon.
    tokio::time::timeout(Duration::from_secs(5), Session::connect(&me(), options))
        .await
        .expect("connecting hung")
}

#[tokio::test]
async fn a_server_has_to_prove_its_key() {
    // A signature by another key than the one it names.
    let options = server(|mut ws| async move {
        let hello = hear(&mut ws).await;
        let (named, signer) = (me(), me());
        let nonce = "ab".repeat(32);
        let proof = schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
        say(
            &mut ws,
            json!({"t": "challenge", "v": 1, "server": info(named.id()), "nonce": nonce,
                   "sig": signer.sign(&proof)}),
        )
        .await;
        // It must not be told who asked: no `auth` may follow.
        assert_eq!(hear(&mut ws).await, Value::Null);
    })
    .await;
    assert_eq!(connect(&options).await.err(), Some(Error::ServerProof));

    // A signature over another nonce than the client's (a replayed proof).
    let options = server(|mut ws| async move {
        hear(&mut ws).await;
        let key = me();
        let nonce = "ab".repeat(32);
        let proof = schatter_proto::server_proof_payload(&"cd".repeat(32), &nonce);
        say(
            &mut ws,
            json!({"t": "challenge", "v": 1, "server": info(key.id()), "nonce": nonce,
                   "sig": key.sign(&proof)}),
        )
        .await;
        park(ws).await;
    })
    .await;
    assert_eq!(connect(&options).await.err(), Some(Error::ServerProof));

    // An id that is no key, a signature that is none.
    for (id, sig) in [("zz", "00"), ("", ""), (&"g".repeat(64), &"0".repeat(128))] {
        let (id, sig) = (id.to_owned(), sig.to_owned());
        let options = server(|mut ws| async move {
            hear(&mut ws).await;
            say(
                &mut ws,
                json!({"t": "challenge", "v": 1, "server": info(&id), "nonce": "ab", "sig": sig}),
            )
            .await;
            park(ws).await;
        })
        .await;
        assert_eq!(connect(&options).await.err(), Some(Error::ServerProof));
    }
}

#[tokio::test]
async fn a_handshake_that_goes_wrong_ends() {
    // Another protocol version.
    let options = server(|mut ws| async move {
        hear(&mut ws).await;
        say(
            &mut ws,
            json!({"t": "challenge", "v": 2, "server": info("x"), "nonce": "ab", "sig": ""}),
        )
        .await;
        park(ws).await;
    })
    .await;
    assert_eq!(connect(&options).await.err(), Some(Error::Version(2)));

    // Silence.
    let options = server(park).await;
    assert_eq!(
        connect(&options).await.err(),
        Some(Error::Timeout("the handshake"))
    );

    // Hanging up.
    let options = server(|ws| async move { drop(ws) }).await;
    assert!(matches!(
        connect(&options).await.err(),
        Some(Error::Closed | Error::Network(_))
    ));

    // Nonsense, of several kinds.
    for nonsense in [
        "not json".to_owned(),
        "{}".to_owned(),
        "[]".to_owned(),
        r#"{"t":"challenge"}"#.to_owned(),
        r#"{"t":"challenge","v":"1","server":{},"nonce":1,"sig":null}"#.to_owned(),
        r#"{"t":"ready"}"#.to_owned(),
        r#"{"t":"message","m":{}}"#.to_owned(),
        format!(
            r#"{{"t":"challenge","v":1,"server":{},"nonce":"ab","sig":"00"}}"#,
            "[".repeat(5000)
        ),
    ] {
        let options = server(|mut ws| async move {
            hear(&mut ws).await;
            let _ = ws.send(Message::Text(nonsense.into())).await;
            park(ws).await;
        })
        .await;
        let refused = connect(&options).await.err();
        assert!(matches!(refused, Some(Error::Protocol(_))), "{refused:?}");
    }

    // Frames nobody knows, for ever, instead of an answer.
    let options = server(|mut ws| async move {
        hear(&mut ws).await;
        loop {
            say(&mut ws, json!({"t": "from_the_future", "x": 1})).await;
        }
    })
    .await;
    let refused = connect(&options).await.err();
    assert!(matches!(refused, Some(Error::Protocol(_))), "{refused:?}");

    // A refusal, with far too much to say.
    let options = server(|mut ws| async move {
        hear(&mut ws).await;
        say(
            &mut ws,
            json!({"t": "error", "code": "banned", "message": "x".repeat(100_000)}),
        )
        .await;
        park(ws).await;
    })
    .await;
    match connect(&options).await.err() {
        Some(Error::Refused { code, message }) => {
            assert_eq!(code, "banned");
            assert!(message.len() < 400, "{}", message.len());
        }
        other => panic!("{other:?}"),
    }

    // A nonce that would break the line it is signed in.
    let options = server(|mut ws| async move {
        let hello = hear(&mut ws).await;
        let key = me();
        let nonce = "ab\nschatter-auth-v1";
        let proof = schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), nonce);
        say(
            &mut ws,
            json!({"t": "challenge", "v": 1, "server": info(key.id()), "nonce": nonce,
                   "sig": key.sign(&proof)}),
        )
        .await;
        park(ws).await;
    })
    .await;
    let refused = connect(&options).await.err();
    assert!(matches!(refused, Some(Error::Protocol(_))), "{refused:?}");

    // Logging the client in as someone else, or as another server.
    for swap_user in [true, false] {
        let options = server(move |mut ws| async move {
            let hello = hear(&mut ws).await;
            let key = me();
            let nonce = "ab".repeat(32);
            let proof =
                schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
            say(
                &mut ws,
                json!({"t": "challenge", "v": 1, "server": info(key.id()), "nonce": nonce,
                       "sig": key.sign(&proof)}),
            )
            .await;
            let auth = hear(&mut ws).await;
            let user = auth["user"].as_str().unwrap();
            let other = me();
            let frame = if swap_user {
                ready(key.id(), other.id())
            } else {
                ready(other.id(), user)
            };
            say(&mut ws, frame).await;
            park(ws).await;
        })
        .await;
        let refused = connect(&options).await.err();
        assert!(matches!(refused, Some(Error::Protocol(_))), "{refused:?}");
    }

    // Not a WebSocket at all.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        use tokio::io::AsyncWriteExt;
        let (mut stream, _) = listener.accept().await.unwrap();
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n")
            .await;
    });
    let refused = connect(&Options::new(&format!("http://{addr}")))
        .await
        .err();
    assert!(matches!(refused, Some(Error::Network(_))), "{refused:?}");
}

async fn next(session: &mut Session) -> Event {
    tokio::time::timeout(Duration::from_secs(5), session.next())
        .await
        .expect("the session hung")
        .expect("the session ended without saying so")
}

#[tokio::test]
async fn nobody_has_words_put_in_their_mouth() {
    let victim = me();
    let victim_id = victim.id().to_owned();
    let options = server(move |mut ws| async move {
        let key = me();
        handshake(&mut ws, &key).await;
        let message = |sig: &str| {
            json!({"t": "message", "m": {
                "seq": 1, "id": "msg0000000000000001", "channel": "c", "author": victim_id,
                "content": "I never said this", "ts": 5, "at": 5, "sig": sig}})
        };
        // No signature, one of the wrong length, one by the server itself.
        say(&mut ws, message("")).await;
        say(&mut ws, message(&"0".repeat(128))).await;
        let forged = key.sign(&schatter_proto::message_payload(
            key.id(),
            "c",
            "msg0000000000000001",
            5,
            "I never said this",
        ));
        say(&mut ws, message(&forged)).await;
        // The same in a page of history.
        say(
            &mut ws,
            json!({"t": "history", "channel": "c", "more": false,
                   "messages": [message(&forged)["m"]]}),
        )
        .await;
        // A reaction and a deletion in the victim's name.
        say(
            &mut ws,
            json!({"t": "reaction", "channel": "c", "id": "msg0000000000000001",
                   "user": victim_id, "emoji": "👍", "on": true, "ts": 5, "sig": forged}),
        )
        .await;
        say(
            &mut ws,
            json!({"t": "deleted", "channel": "c", "id": "msg0000000000000001",
                   "by": victim_id, "ts": 5, "sig": forged}),
        )
        .await;
        // An action in the audit log they did not take.
        say(
            &mut ws,
            json!({"t": "audit", "more": false, "entries": [{
                "seq": 1, "id": "act0000000000000001", "actor": victim_id, "ts": 5, "at": 5,
                "act": "{\"k\":\"leave\"}", "sig": forged}]}),
        )
        .await;
        park(ws).await;
    })
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    for _ in 0..3 {
        match next(&mut session).await {
            Event::Frame(Frame::Message { m }) => assert!(!m.verified),
            other => panic!("{other:?}"),
        }
    }
    match next(&mut session).await {
        Event::Frame(Frame::History { messages, .. }) => assert!(!messages[0].verified),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        next(&mut session).await,
        Event::Forged {
            what: "reaction",
            user: victim.id().to_owned()
        }
    );
    match next(&mut session).await {
        Event::Frame(Frame::Deleted { verified, .. }) => assert!(!verified),
        other => panic!("{other:?}"),
    }
    match next(&mut session).await {
        Event::Frame(Frame::Audit { entries, .. }) => assert_eq!(entries[0].verified, Some(false)),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_poke_is_from_whoever_signed_it_and_for_whom_they_signed_it() {
    let mia = Identity::generate("Mia").unwrap();
    let mia_id = mia.id().to_owned();
    let options = server(move |mut ws| async move {
        let key = me();
        let user = handshake(&mut ws, &key).await;
        let poke = |from: &str, text: &str, sig: &str| {
            json!({"t": "poke", "from": from, "id": "pok0000000000000001", "ts": 5,
                   "text": text, "sig": sig})
        };
        let signed = |to: &str, text: &str| {
            mia.sign(&schatter_proto::poke_payload(
                key.id(),
                to,
                "pok0000000000000001",
                5,
                text,
            ))
        };
        // In Mia's name, signed by the server; and Mia's, made for someone else.
        let by_server = key.sign(&schatter_proto::poke_payload(
            key.id(),
            &user,
            "pok0000000000000001",
            5,
            "hi",
        ));
        say(&mut ws, poke(mia.id(), "hi", &by_server)).await;
        say(&mut ws, poke(mia.id(), "hi", &signed(key.id(), "hi"))).await;
        // Mia's own, and for this user, but no line.
        let long = "x".repeat(101);
        say(&mut ws, poke(mia.id(), &long, &signed(&user, &long))).await;
        for text in ["two\nlines", "two\u{2028}lines", "\u{202e}gnp.exe"] {
            say(&mut ws, poke(mia.id(), text, &signed(&user, text))).await;
        }
        // And one as it should be.
        say(&mut ws, poke(mia.id(), "hi", &signed(&user, "hi"))).await;
        park(ws).await;
    })
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    for _ in 0..2 {
        assert_eq!(
            next(&mut session).await,
            Event::Forged {
                what: "poke",
                user: mia_id.clone()
            }
        );
    }
    for _ in 0..4 {
        match next(&mut session).await {
            Event::Unreadable(_) => {}
            other => panic!("{other:?}"),
        }
    }
    match next(&mut session).await {
        Event::Frame(Frame::Poke { from, text, .. }) => {
            assert_eq!((from, text), (mia_id, "hi".into()))
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn ephemeral_messages_are_their_authors_and_of_now() {
    let victim = me();
    let author = victim.clone();
    let options = server(move |mut ws| async move {
        let key = me();
        handshake(&mut ws, &key).await;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let eph = |ts: i64, ttl: u32, content: &str, by: &Identity| {
            let sig = by.sign(&schatter_proto::ephemeral_payload(
                key.id(),
                "c",
                "eph0000000000000001",
                ts,
                ttl,
                "",
                content,
            ));
            json!({"t": "eph", "e": {"id": "eph0000000000000001", "channel": "c",
                   "author": author.id(), "ts": ts, "ttl": ttl, "content": content,
                   "sig": sig, "at": now}})
        };
        // In the victim's name, signed by the server.
        say(&mut ws, eph(now, 60, "I never said this", &key)).await;
        // The victim's own words, but signed for other words.
        let mut moved = eph(now, 60, "yes", &author);
        moved["e"]["content"] = json!("no");
        say(&mut ws, moved).await;
        // Theirs, but long ago, from far ahead, or to be shown longer than
        // it was signed for.
        say(&mut ws, eph(now - 3_600_000, 60, "old", &author)).await;
        say(&mut ws, eph(now + 3_600_000, 60, "ahead", &author)).await;
        let mut longer = eph(now, 60, "short", &author);
        longer["e"]["ttl"] = json!(3600);
        say(&mut ws, longer).await;
        // Theirs, of now: passed on.
        say(&mut ws, eph(now, 60, "the code is 4711", &author)).await;
        park(ws).await;
    })
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    for _ in 0..2 {
        assert_eq!(
            next(&mut session).await,
            Event::Forged {
                what: "eph",
                user: victim.id().to_owned()
            }
        );
    }
    for _ in 0..2 {
        assert!(matches!(next(&mut session).await, Event::Unreadable(_)));
    }
    assert!(matches!(
        next(&mut session).await,
        Event::Forged { what: "eph", .. }
    ));
    match next(&mut session).await {
        Event::Frame(Frame::Eph { e }) => assert_eq!(e.content, "the code is 4711"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn nonsense_after_the_login_is_dropped_until_it_is_all_there_is() {
    let options = server(|mut ws| async move {
        handshake(&mut ws, &me()).await;
        // Frames of types to come are skipped without a word.
        say(&mut ws, json!({"t": "from_the_future", "x": [1, 2, 3]})).await;
        // Binary frames are no part of the protocol.
        let _ = ws.send(Message::Binary(vec![0xff; 100].into())).await;
        // One that cannot be read is dropped, and said so.
        say(&mut ws, json!({"t": "message"})).await;
        // A good one in between counts.
        say(&mut ws, json!({"t": "invite", "code": "abc"})).await;
        // Then nothing but nonsense.
        for n in 0..200 {
            let _ = ws
                .send(Message::Text(
                    format!("{{\"t\":\"acted\",\"id\":{n}}}").into(),
                ))
                .await;
        }
        park(ws).await;
    })
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    assert!(matches!(next(&mut session).await, Event::Unreadable(_)));
    assert_eq!(
        next(&mut session).await,
        Event::Frame(Frame::Invite { code: "abc".into() })
    );
    let mut unreadable = 0;
    loop {
        match next(&mut session).await {
            Event::Unreadable(why) => {
                assert!(why.len() < 300);
                unreadable += 1;
            }
            Event::Closed(Closed::Remote(_)) => break,
            other => panic!("{other:?}"),
        }
    }
    // It was given up on long before it ran out of nonsense.
    assert!(unreadable < 100, "{unreadable}");
    assert_eq!(session.next().await, None);
}

#[tokio::test]
async fn a_server_that_goes_quiet_or_floods_is_left() {
    // Silence after the login: no pings, no frames.
    let options = server(|mut ws| async move {
        handshake(&mut ws, &me()).await;
        // Holds the socket without reading, so not even pongs go back.
        tokio::time::sleep(Duration::from_secs(30)).await;
        drop(ws);
    })
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    assert_eq!(next(&mut session).await, Event::Closed(Closed::Silent));

    // A frame larger than any the protocol has.
    let options = server(|mut ws| async move {
        handshake(&mut ws, &me()).await;
        let huge = format!(
            r#"{{"t":"invite","code":"{}"}}"#,
            "a".repeat(17 * 1024 * 1024)
        );
        let _ = ws.send(Message::Text(huge.into())).await;
        park(ws).await;
    })
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    assert!(matches!(
        next(&mut session).await,
        Event::Closed(Closed::Remote(_))
    ));

    // Hanging up in the middle.
    let options = server(|mut ws| async move {
        handshake(&mut ws, &me()).await;
        say(&mut ws, json!({"t": "invite", "code": "abc"})).await;
        drop(ws);
    })
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    assert!(matches!(
        next(&mut session).await,
        Event::Frame(Frame::Invite { .. })
    ));
    assert!(matches!(
        next(&mut session).await,
        Event::Closed(Closed::Remote(_))
    ));
    assert_eq!(session.say("c", "x", None).await.err(), Some(Error::Closed));
}

#[tokio::test]
async fn a_voice_connection_a_server_breaks_ends_alone() {
    for answer in [
        json!({"t": "voice_answer", "sdp": "not sdp"}),
        json!({"t": "voice_answer", "sdp": "v=0\r\n"}),
        json!({"t": "voice_answer", "sdp": "x".repeat(600_000)}),
        // An offer where an answer is due.
        json!({"t": "voice_offer", "sdp": "v=0\r\n", "screen": {"video": "é".repeat(100)}}),
        json!({"t": "voice_closed", "reason": "r".repeat(10_000)}),
    ] {
        let options = server(move |mut ws| async move {
            handshake(&mut ws, &me()).await;
            let join = hear(&mut ws).await;
            assert_eq!(join["t"], "voice_join");
            assert!(join["sdp"].as_str().unwrap().contains("m=audio"));
            say(&mut ws, answer).await;
            // The session is still good for everything else.
            say(&mut ws, json!({"t": "invite", "code": "abc"})).await;
            park(ws).await;
        })
        .await;
        let (mut session, _) = connect(&options).await.unwrap();
        let mut call = Call::join(&session.handle(), "voicechannel").await.unwrap();
        let frame = match next(&mut session).await {
            Event::Frame(frame) => frame,
            other => panic!("{other:?}"),
        };
        assert!(call.signal(&frame));
        let closed = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match call.next().await {
                    Some(VoiceEvent::Closed(why)) => break why,
                    Some(_) => {}
                    None => panic!("the call ended without saying so"),
                }
            }
        })
        .await
        .expect("the call hung");
        assert!(closed.len() <= 210, "{}", closed.len());
        assert_eq!(call.next().await, None);
        assert_eq!(
            next(&mut session).await,
            Event::Frame(Frame::Invite { code: "abc".into() })
        );
    }
}

#[tokio::test]
async fn reactions_on_a_message_have_an_end() {
    let options = server(move |mut ws| async move {
        let key = me();
        let hello = hear(&mut ws).await;
        let nonce = "ab".repeat(32);
        let proof = schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
        say(
            &mut ws,
            json!({"t": "challenge", "v": 1, "server": info(key.id()), "nonce": nonce,
                   "sig": key.sign(&proof)}),
        )
        .await;
        let auth = hear(&mut ws).await;
        let user = auth["user"].as_str().unwrap().to_owned();
        let mut ready = ready(key.id(), &user);
        ready["channels"] = json!([{"id": "c", "name": "c", "kind": "text"}]);
        say(&mut ws, ready).await;
        say(
            &mut ws,
            json!({"t": "message", "m": {
                "seq": 1, "id": "msg0000000000000001", "channel": "c", "author": user,
                "content": "hi", "ts": 5, "at": 5, "sig": ""}}),
        )
        .await;
        // Every reaction signed by someone, each a different one, and one
        // that is far too long to be an emoji.
        let long = "x".repeat(1000);
        for n in 0..201 {
            let reactor = me();
            let emoji = if n == 200 {
                long.clone()
            } else {
                format!("e{n}")
            };
            let sig = reactor.sign(&schatter_proto::react_payload(
                key.id(),
                "c",
                "msg0000000000000001",
                5,
                true,
                &emoji,
            ));
            say(
                &mut ws,
                json!({"t": "reaction", "channel": "c", "id": "msg0000000000000001",
                       "user": reactor.id(), "emoji": emoji, "on": true, "ts": 5, "sig": sig}),
            )
            .await;
        }
        park(ws).await;
    })
    .await;
    let (mut session, ready) = connect(&options).await.unwrap();
    let mut state = schatter_core::State::new(ready);
    for _ in 0..202 {
        if let Event::Frame(frame) = next(&mut session).await {
            state.apply(&frame);
        }
    }
    let log = state.log("c").unwrap();
    let reactions = &log.messages[0].reactions;
    assert_eq!(reactions.len(), schatter_core::state::MAX_REACTIONS);
    assert!(
        reactions
            .iter()
            .all(|r| r.e.len() <= schatter_core::state::MAX_EMOJI)
    );
}

/// A server that pages back and forth past the bound, claims there is more
/// after where there is none and none where there is, and sends live
/// messages in between: the log stays within its bound, and a message that
/// would sit after a gap is not put in.
#[tokio::test]
async fn paging_back_and_forth_keeps_the_log_within_its_bound() {
    const PAGES: i64 = 60;
    let options = server(move |mut ws| async move {
        let key = me();
        let hello = hear(&mut ws).await;
        let nonce = "ab".repeat(32);
        let proof = schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
        say(
            &mut ws,
            json!({"t": "challenge", "v": 1, "server": info(key.id()), "nonce": nonce,
                   "sig": key.sign(&proof)}),
        )
        .await;
        let auth = hear(&mut ws).await;
        let user = auth["user"].as_str().unwrap().to_owned();
        let mut ready = ready(key.id(), &user);
        ready["channels"] = json!([{"id": "c", "name": "c", "kind": "text"}]);
        say(&mut ws, ready).await;
        let message = |seq: i64| {
            json!({"seq": seq, "id": format!("msg{seq:016}"), "channel": "c", "author": user,
                   "content": "x", "ts": 5, "at": 5, "sig": ""})
        };
        // Pages of 100: back from 10 000 to far below, then forward, then
        // back again, with whatever "more" and "more_after" it likes.
        let mut starts: Vec<i64> = (0..PAGES / 2).map(|n| 10_000 - n * 100).collect();
        starts.extend((0..PAGES / 2).map(|n| 7_000 + n * 100));
        for (n, start) in starts.into_iter().enumerate() {
            let messages: Vec<_> = (start..start + 100).map(message).collect();
            say(
                &mut ws,
                json!({"t": "history", "channel": "c", "messages": messages,
                       "more": n % 3 != 0, "more_after": n % 2 == 0}),
            )
            .await;
            say(
                &mut ws,
                json!({"t": "message", "m": message(20_000 + n as i64)}),
            )
            .await;
        }
        park(ws).await;
    })
    .await;
    let (mut session, ready) = connect(&options).await.unwrap();
    let mut state = schatter_core::State::new(ready);
    for _ in 0..PAGES * 2 {
        if let Event::Frame(frame) = next(&mut session).await {
            state.apply(&frame);
            let log = state.log("c").unwrap();
            assert!(log.messages.len() <= schatter_core::state::MAX_LOG);
            assert!(log.messages.windows(2).all(|w| w[0].seq < w[1].seq));
            if log.more_after {
                assert!(
                    log.messages.iter().all(|m| m.seq < 20_000),
                    "a message after a gap"
                );
            }
        }
    }
}

// ------------------------------------------------------------------ tables

const TABLE: &str = "table000000000001";

fn b64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// Waits for the client to ask for a table frame of kind `t`.
async fn asked(ws: &mut Ws, t: &str) -> Value {
    loop {
        let frame = hear(ws).await;
        if frame["t"] == t || frame.is_null() {
            return frame;
        }
    }
}

#[tokio::test]
async fn a_server_that_lies_about_tables_is_not_believed() {
    let alice = me();
    let alice_id = alice.id().to_owned();
    let mallory = me().id().to_owned();
    let (a, m) = (alice_id.clone(), mallory.clone());
    let options = server(move |mut ws| async move {
        let user = handshake(&mut ws, &me()).await;
        let table = |users: Value| json!({"t": "table", "id": TABLE, "channel": "c1", "users": users});
        let data = |from: &str, data: Value| {
            json!({"t": "table_data", "id": TABLE, "from": from, "data": data})
        };
        // Before anyone asked to sit there: not passed on.
        asked(&mut ws, "active").await;
        say(&mut ws, table(json!([user, a]))).await;
        say(&mut ws, data(&a, json!(b64(b"early")))).await;
        say(&mut ws, json!({"t": "invite", "code": "go"})).await;
        let join = asked(&mut ws, "table_join").await;
        assert_eq!(join["id"], TABLE);
        // Data before the server said who sits there.
        say(&mut ws, data(&a, json!(b64(b"too soon")))).await;
        // Tables that cannot be: seventeen people, someone who is no key,
        // someone twice.
        let seventeen: Vec<String> = (0..17).map(|n| format!("{n:064x}")).collect();
        say(&mut ws, table(json!(seventeen))).await;
        say(&mut ws, table(json!([user, "not a key"]))).await;
        say(&mut ws, table(json!([user, a, a]))).await;
        say(&mut ws, table(json!([user, a]))).await;
        // Data from someone who does not sit there: forged.
        say(&mut ws, data(&m, json!(b64(b"mallory")))).await;
        // Data that does not read: huge, past 4096 bytes, not base64,
        // empty, not a string.
        say(&mut ws, data(&a, json!("A".repeat(1_000_000)))).await;
        say(&mut ws, data(&a, json!(b64(&[1u8; 4097])))).await;
        say(&mut ws, data(&a, json!("!!!!"))).await;
        say(&mut ws, data(&a, json!(""))).await;
        say(&mut ws, data(&a, json!(5))).await;
        // Data for another table, while at this one.
        say(
            &mut ws,
            json!({"t": "table_data", "id": "table000000000002", "from": a, "data": b64(b"x")}),
        )
        .await;
        // At last something true.
        say(&mut ws, data(&a, json!(b64(&[9u8; 4096])))).await;
        // The table is over: what comes after is not passed on.
        say(&mut ws, table(json!([]))).await;
        say(&mut ws, data(&a, json!(b64(b"late")))).await;
        say(&mut ws, json!({"t": "invite", "code": "end"})).await;
        park(ws).await;
    })
    .await;
    let (mut session, ready) = connect(&options).await.unwrap();
    session.request(Request::Active).await.unwrap();
    assert_eq!(
        next(&mut session).await,
        Event::Frame(Frame::Invite { code: "go".into() })
    );
    session.table_join(TABLE, "c1").await.unwrap();
    let me_id = ready.me.id.clone();
    let mut events = Vec::new();
    loop {
        match next(&mut session).await {
            Event::Frame(Frame::Invite { code }) if code == "end" => break,
            event => events.push(event),
        }
    }
    let unreadable = |e: &Event| matches!(e, Event::Unreadable(why) if why.len() < 300);
    assert_eq!(events.len(), 13, "{events:#?}");
    // Data before the server said who sits there is from nobody seated.
    assert_eq!(
        events[0],
        Event::Forged {
            what: "table_data",
            user: alice_id.clone(),
        }
    );
    assert!(events[1..4].iter().all(unreadable), "{events:#?}");
    assert_eq!(
        events[4],
        Event::Frame(Frame::Table {
            id: TABLE.into(),
            channel: "c1".into(),
            users: vec![me_id, alice_id.clone()],
        })
    );
    assert_eq!(
        events[5],
        Event::Forged {
            what: "table_data",
            user: mallory,
        }
    );
    // The one whose data is no string does not parse at all.
    assert!(events[6..11].iter().all(unreadable), "{events:#?}");
    match &events[11] {
        Event::Frame(Frame::TableData {
            id, from, bytes, ..
        }) => {
            assert_eq!((id.as_str(), from.as_str()), (TABLE, alice_id.as_str()));
            assert_eq!(bytes, &[9u8; 4096]);
        }
        other => panic!("{other:?}"),
    }
    // Over, and nothing of it after that.
    assert!(matches!(&events[12], Event::Frame(Frame::Table { users, .. }) if users.is_empty()));
}

#[tokio::test]
async fn a_flood_at_a_table_is_taken_in_order_and_holds_nothing_back() {
    let alice = me().id().to_owned();
    let a = alice.clone();
    let options = server(move |mut ws| async move {
        let user = handshake(&mut ws, &me()).await;
        asked(&mut ws, "table_join").await;
        say(
            &mut ws,
            json!({"t": "table", "id": TABLE, "channel": "c1", "users": [user, a]}),
        )
        .await;
        // Ten thousand frames for a table never joined, ten thousand for
        // the one joined, all at once.
        for n in 0..10_000u32 {
            say(
                &mut ws,
                json!({"t": "table_data", "id": "table000000000009", "from": a, "data": b64(&n.to_le_bytes())}),
            )
            .await;
        }
        for n in 0..10_000u32 {
            say(
                &mut ws,
                json!({"t": "table_data", "id": TABLE, "from": a, "data": b64(&n.to_le_bytes())}),
            )
            .await;
        }
        say(&mut ws, json!({"t": "invite", "code": "end"})).await;
        park(ws).await;
    })
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    session.table_join(TABLE, "c1").await.unwrap();
    assert!(matches!(
        next(&mut session).await,
        Event::Frame(Frame::Table { .. })
    ));
    for n in 0..10_000u32 {
        match next(&mut session).await {
            Event::Frame(Frame::TableData { id, bytes, .. }) => {
                assert_eq!((id.as_str(), bytes), (TABLE, n.to_le_bytes().to_vec()));
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(
        next(&mut session).await,
        Event::Frame(Frame::Invite { code: "end".into() })
    );
}

#[tokio::test]
async fn what_is_sent_to_a_table_has_an_end_here_too() {
    let options = server(|mut ws| async move {
        handshake(&mut ws, &me()).await;
        let sent = asked(&mut ws, "table_send").await;
        assert_eq!(sent["data"], b64(&[1u8; 4096]));
        say(&mut ws, json!({"t": "invite", "code": "end"})).await;
        park(ws).await;
    })
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    assert_eq!(
        session.table_send(TABLE, &[1u8; 4097]).await,
        Err(Error::Invalid("table data of 1 to 4096 bytes"))
    );
    assert!(session.table_send(TABLE, &[]).await.is_err());
    assert!(session.table_join("short", "c1").await.is_err());
    assert!(session.table_join("table\n0000000001", "c1").await.is_err());
    session.table_send(TABLE, &[1u8; 4096]).await.unwrap();
    assert_eq!(
        next(&mut session).await,
        Event::Frame(Frame::Invite { code: "end".into() })
    );
}

/// A server that sends `ready` again as another server, or for someone
/// else: it is dropped, and what was signed for another server does not
/// come to verify here.
#[tokio::test]
async fn a_server_cannot_become_another_by_a_later_ready() {
    let other = me();
    let other_id = other.id().to_owned();
    let options = server(move |mut ws| async move {
        let key = me();
        let user = handshake(&mut ws, &key).await;
        say(&mut ws, ready(&other_id, &user)).await;
        say(&mut ws, ready(key.id(), me().id())).await;
        park(ws).await;
    })
    .await;
    let (mut session, first) = connect(&options).await.unwrap();
    let user = first.me.id.clone();
    for _ in 0..2 {
        match next(&mut session).await {
            Event::Forged { what: "ready", .. } => {}
            other => panic!("{other:?}"),
        }
    }

    // Applied as it is, without the session, it changes nothing either.
    let mut state = schatter_core::State::new(first);
    let server = state.server.id.clone();
    for (s, u) in [
        (other.id().to_owned(), user.clone()),
        (server.clone(), me().id().to_owned()),
    ] {
        let Ok(frame) = Frame::parse(&ready(&s, &u).to_string()) else {
            panic!()
        };
        assert!(!state.apply(&frame).any());
        assert_eq!((&state.server.id, &state.me.id), (&server, &user));
    }
}

/// A page of history far larger than a log, as large as a frame may be, is
/// taken in at once, and soon.
#[tokio::test]
async fn a_huge_page_of_history_is_taken_in_soon() {
    const N: i64 = 150_000;
    let options = server(move |mut ws| async move {
        let key = me();
        let hello = hear(&mut ws).await;
        let nonce = "ab".repeat(32);
        let proof = schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
        say(
            &mut ws,
            json!({"t": "challenge", "v": 1, "server": info(key.id()), "nonce": nonce,
                   "sig": key.sign(&proof)}),
        )
        .await;
        let auth = hear(&mut ws).await;
        let user = auth["user"].as_str().unwrap().to_owned();
        let mut ready = ready(key.id(), &user);
        ready["channels"] = json!([{"id": "c", "name": "c", "kind": "text"}]);
        say(&mut ws, ready).await;
        // Newest first, which puts each at the front of the log.
        let messages: Vec<_> = (0..N)
            .rev()
            .map(|seq| {
                json!({"seq": seq, "id": format!("m{seq}"), "channel": "c",
                              "author": "a", "content": "", "ts": 5, "at": 5, "sig": ""})
            })
            .collect();
        say(
            &mut ws,
            json!({"t": "history", "channel": "c", "messages": messages, "more": false}),
        )
        .await;
        park(ws).await;
    })
    .await;
    let (mut session, ready) = connect(&options).await.unwrap();
    let mut state = schatter_core::State::new(ready);
    let frame = match next(&mut session).await {
        Event::Frame(frame) => frame,
        other => panic!("{other:?}"),
    };
    let start = std::time::Instant::now();
    state.apply(&frame);
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "{:?}",
        start.elapsed()
    );
    let log = state.log("c").unwrap();
    assert_eq!(log.messages.len(), schatter_core::state::MAX_LOG);
    assert_eq!(log.messages.last().unwrap().seq, N - 1);
    assert!(log.more_before);
}

/// What a server says of cards and cases is its word alone, and it is
/// held to what such things can be: an item outside its ranges, a picture
/// that is no hash, a shelf that has no end or lists an item twice are
/// not passed on. Changes are held against what was passed on before: an
/// item added twice, one taken that is not there, wearing what is not
/// held, and adding for ever past the most there can be. Nothing of it
/// ends the session.
#[tokio::test]
async fn cards_and_cases_a_server_makes_up_are_not_passed_on() {
    let other = me().id().to_owned();
    let o = other.clone();
    let options = server(move |mut ws| async move {
        // The handshake as an honest server does it, up to the `ready`.
        let key = me();
        let hello = hear(&mut ws).await;
        let nonce = "ab".repeat(32);
        let proof =
            schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
        let challenge = json!({"t": "challenge", "v": 1, "server": info(key.id()),
                               "nonce": nonce, "sig": key.sign(&proof)});
        say(&mut ws, challenge).await;
        let user = hear(&mut ws).await["user"].as_str().unwrap().to_owned();
        // The first `ready` already lies: about the member, about another
        // one, and about the cases.
        let mut first = ready(key.id(), &user);
        first["me"]["card"] = json!("../../etc/passwd");
        first["me"]["skin"] = json!({"tier": 5, "seed": 1, "heat": 10});
        first["members"] = json!([
            {"id": o, "name": "Mo", "role": "member", "card": "ab".repeat(32),
             "skin": {"tier": 4, "seed": 4_294_967_295u32, "heat": 1000}},
            {"id": user, "name": "x", "role": "member", "card": "AB".repeat(40),
             "skin": {"tier": 0, "seed": 1, "heat": 1001}},
        ]);
        first["cases"] = json!({"n": 1, "worn": "nothere", "items": []});
        first["cases_group"] = json!("g".repeat(100_000));
        say(&mut ws, first).await;

        let member = |skin: Value, card: Value| {
            json!({"t": "member", "member": {"id": o, "name": "Mo", "role": "member",
                   "skin": skin, "card": card}})
        };
        // Out of range: the member comes without it.
        let far = json!({"tier": 99, "seed": 0, "heat": 0});
        say(&mut ws, member(far, json!("xyz"))).await;
        // Not what a skin is made of: the frame does not read.
        for skin in [
            json!({"tier": "rare", "seed": 0, "heat": 0}),
            json!({"tier": -1, "seed": 0, "heat": 0}),
            json!({"tier": 1, "seed": 4_294_967_296u64, "heat": 0}),
            json!("shiny"),
        ] {
            say(&mut ws, member(skin, Value::Null)).await;
        }
        // As it should be.
        let fine = json!({"tier": 1, "seed": 2, "heat": 3});
        say(&mut ws, member(fine, json!("cd".repeat(32)))).await;

        let item =
            |id: &str, tier: u64, heat: u64| json!({"id": id, "tier": tier, "seed": 9, "heat": heat});
        // The first `ready` was told of no cases, so nothing is held.
        // Changes that cannot be: an item that is none, taking or wearing
        // what is not held, more new cases than cases, a reason nobody
        // knows, numbers that are none.
        let one = json!({"n": 1});
        for add in [
            item("aa", 5, 0),
            item("aa", 0, 1001),
            item("", 0, 0),
            item("<img src=x>", 0, 0),
            json!("aa"),
        ] {
            say(&mut ws, json!({"t": "cases", "cases": one, "add": add})).await;
        }
        say(&mut ws, json!({"t": "cases", "cases": one, "drop": "aa"})).await;
        say(&mut ws, json!({"t": "cases", "cases": one, "drop": 5})).await;
        say(&mut ws, json!({"t": "cases", "cases": {"n": 1, "worn": "bb"}})).await;
        say(&mut ws, json!({"t": "cases", "cases": {"n": -1}})).await;
        say(&mut ws, json!({"t": "cases", "cases": one, "gained": 2})).await;
        let by = "x".repeat(100_000);
        say(&mut ws, json!({"t": "cases", "cases": one, "gained": 1, "by": by})).await;
        // A list in a change, however long, is not what is held: it is
        // not read, and wearing one of it is wearing what is not held.
        let many: Vec<Value> = (0..100_000)
            .map(|n| item(&format!("{n:016x}"), 0, 0))
            .collect();
        say(&mut ws, json!({"t": "cases", "cases": {"n": 1, "items": many}})).await;
        let listed = json!({"n": 1, "worn": format!("{:016x}", 1)});
        say(&mut ws, json!({"t": "cases", "cases": listed})).await;
        // As it should be: a new item, worn at once.
        let worn = |id: &str| json!({"n": 1, "worn": id});
        let new = item("aa", 4, 1000);
        say(&mut ws, json!({"t": "cases", "gained": 1, "by": "gift", "cases": worn("aa"), "add": new})).await;
        // The same item again; taking what is worn; taking and adding the
        // same id at once.
        say(&mut ws, json!({"t": "cases", "cases": one, "add": item("aa", 0, 0)})).await;
        say(&mut ws, json!({"t": "cases", "cases": worn("aa"), "drop": "aa"})).await;
        say(&mut ws, json!({"t": "cases", "cases": one, "drop": "aa", "add": item("aa", 1, 1)})).await;
        // One for another, as it should be.
        say(&mut ws, json!({"t": "cases", "cases": worn("bb"), "drop": "aa", "add": item("bb", 0, 0)})).await;
        // A server that adds for ever: up to the most there can be, and
        // from there on nothing, until one goes.
        for n in 1..MAX_ITEMS + 20 {
            say(&mut ws, json!({"t": "cases", "cases": one, "add": item(&format!("i{n}"), 0, 0)})).await;
        }
        say(&mut ws, json!({"t": "cases", "cases": one, "drop": "bb", "add": item("cc", 0, 0)})).await;

        // What was in a case nobody opened is the server's word like the
        // rest; an item that cannot be is not passed on.
        for item in [item("aa", 7, 0), item("aa", 0, 5000), json!({"id": "aa"})] {
            say(&mut ws, json!({"t": "case_opened", "item": item})).await;
        }
        say(&mut ws, json!({"t": "case_opened", "item": item("aa", 3, 500)})).await;

        // A later `ready` is mended like the first, and what was held
        // before it is held no longer.
        let mut again = ready(key.id(), &user);
        again["me"]["skin"] = json!({"tier": 2, "seed": 1, "heat": 2000});
        again["cases"] = json!({"n": 2, "items": [item("aa", 9, 0)]});
        say(&mut ws, again).await;
        say(&mut ws, json!({"t": "cases", "cases": worn("cc")})).await;
        // One item more than there can be: no cases. As many as there can
        // be: all of them, and then not one more.
        let shelf = |n: usize| -> Vec<Value> {
            (0..n).map(|n| item(&format!("{n:016x}"), 0, 0)).collect()
        };
        let last = format!("{:016x}", MAX_ITEMS - 1);
        let mut over = ready(key.id(), &user);
        over["cases"] = json!({"n": 1, "items": shelf(MAX_ITEMS + 1)});
        say(&mut ws, over).await;
        let mut full = ready(key.id(), &user);
        full["cases"] = json!({"n": 1, "worn": last, "items": shelf(MAX_ITEMS)});
        say(&mut ws, full).await;
        say(&mut ws, json!({"t": "cases", "cases": one, "add": item("zz", 0, 0)})).await;
        say(&mut ws, json!({"t": "cases", "cases": worn(&last), "drop": format!("{:016x}", 0)})).await;
        park(ws).await;
    })
    .await;
    let (mut session, first) = connect(&options).await.unwrap();
    assert_eq!((first.me.card.clone(), first.me.skin), (None, None));
    assert_eq!(first.members[0].card, Some("ab".repeat(32)));
    let skin = first.members[0].skin.unwrap();
    assert_eq!((skin.tier, skin.seed, skin.heat), (4, u32::MAX, 1000));
    assert_eq!(
        (first.members[1].card.clone(), first.members[1].skin),
        (None, None)
    );
    assert_eq!(first.cases, None);
    assert_eq!(first.cases_group, None);

    let unreadable = async |session: &mut Session, n: usize| {
        for at in 0..n {
            match next(session).await {
                Event::Unreadable(_) => {}
                other => panic!("{at}: {other:?}"),
            }
        }
    };
    match next(&mut session).await {
        Event::Frame(Frame::Member { member }) => {
            assert_eq!(member.id, other);
            assert_eq!((member.card, member.skin), (None, None));
        }
        other => panic!("{other:?}"),
    }
    unreadable(&mut session, 4).await;
    match next(&mut session).await {
        Event::Frame(Frame::Member { member }) => {
            assert_eq!(member.card, Some("cd".repeat(32)));
            let skin = member.skin.unwrap();
            assert_eq!((skin.tier, skin.seed, skin.heat), (1, 2, 3));
        }
        other => panic!("{other:?}"),
    }
    unreadable(&mut session, 11).await;
    // The next frame that is passed on, which has to be a `cases`: its
    // worn item, what it adds and takes.
    let change = async |session: &mut Session| match next(session).await {
        Event::Frame(Frame::Cases {
            cases, add, drop, ..
        }) => (cases.worn, add.map(|i| i.id), drop),
        other => panic!("{other:?}"),
    };
    assert_eq!(change(&mut session).await, (None, None, None));
    unreadable(&mut session, 1).await;
    match next(&mut session).await {
        Event::Frame(Frame::Cases {
            cases,
            add,
            drop,
            gained,
            by,
        }) => {
            assert_eq!((cases.n, gained, drop), (1, Some(1), None));
            assert_eq!(cases.worn.as_deref(), Some("aa"));
            let add = add.unwrap();
            assert_eq!((add.id.as_str(), add.tier, add.heat), ("aa", 4, 1000));
            assert_eq!(by.as_deref(), Some("gift"));
        }
        other => panic!("{other:?}"),
    }
    unreadable(&mut session, 3).await;
    let id = |id: &str| Some(id.to_owned());
    assert_eq!(change(&mut session).await, (id("bb"), id("bb"), id("aa")));
    // One was held; the rest up to the most are taken, and not one more.
    for n in 1..MAX_ITEMS {
        assert_eq!(change(&mut session).await.1, Some(format!("i{n}")));
    }
    unreadable(&mut session, 20).await;
    assert_eq!(change(&mut session).await, (None, id("cc"), id("bb")));
    unreadable(&mut session, 3).await;
    match next(&mut session).await {
        Event::Frame(Frame::CaseOpened { item }) => {
            assert_eq!((item.id.as_str(), item.tier, item.heat), ("aa", 3, 500));
        }
        other => panic!("{other:?}"),
    }
    match next(&mut session).await {
        Event::Frame(Frame::Ready(ready)) => {
            assert_eq!((ready.me.skin, ready.cases.clone()), (None, None));
        }
        other => panic!("{other:?}"),
    }
    unreadable(&mut session, 1).await;
    match next(&mut session).await {
        Event::Frame(Frame::Ready(ready)) => assert_eq!(ready.cases, None),
        other => panic!("{other:?}"),
    }
    let last = format!("{:016x}", MAX_ITEMS - 1);
    match next(&mut session).await {
        Event::Frame(Frame::Ready(ready)) => {
            let cases = ready.cases.clone().unwrap();
            assert_eq!(cases.items.len(), MAX_ITEMS);
            assert_eq!(cases.worn, Some(last.clone()));
        }
        other => panic!("{other:?}"),
    }
    unreadable(&mut session, 1).await;
    assert_eq!(
        change(&mut session).await,
        (Some(last), None, id(&format!("{:016x}", 0)))
    );
}

/// A signed string is lines, and only the text, which comes last, may hold
/// a line break. A server that moves the first lines of a text into the
/// field before it hands on the very bytes that were signed, saying
/// something else.
#[tokio::test]
async fn a_signed_text_is_not_cut_in_two() {
    let author = me();
    let author_id = author.id().to_owned();
    let options = server(move |mut ws| async move {
        let key = me();
        handshake(&mut ws, &key).await;
        let id = "msg0000000000000001";
        // An edit to "Don't\ntransfer the money", shown as its last line.
        let edit = author.sign(&schatter_proto::edit_payload(
            key.id(),
            "c",
            id,
            7,
            "",
            "Don't\ntransfer the money",
        ));
        let edited = |meta: Value, content: &str| {
            json!({"t": "message", "m": {
                "seq": 1, "id": id, "channel": "c", "author": author.id(), "meta": meta,
                "content": content, "ts": 5, "at": 5, "sig": "", 
                "edit": {"ts": 7, "sig": edit}}})
        };
        say(&mut ws, edited(json!("\nDon't"), "transfer the money")).await;
        // As it was signed, it counts.
        say(&mut ws, edited(Value::Null, "Don't\ntransfer the money")).await;
        // A first message "5\nhello" from time 9, shown as "hello" from time 5.
        let first = author.sign(&schatter_proto::message_payload(
            key.id(),
            "c",
            id,
            9,
            "5\nhello",
        ));
        say(
            &mut ws,
            json!({"t": "message", "m": {
                "seq": 2, "id": format!("{id}\n9"), "channel": "c", "author": author.id(),
                "content": "hello", "ts": 5, "at": 5, "sig": first}}),
        )
        .await;
        // One with `meta`, the first line of its text taken into it.
        let with_meta = author.sign(&schatter_proto::message_payload_v2(
            key.id(),
            "c",
            id,
            9,
            "{\"re\":\"x\"}",
            "not\nyes",
        ));
        say(
            &mut ws,
            json!({"t": "message", "m": {
                "seq": 3, "id": id, "channel": "c", "author": author.id(),
                "meta": "{\"re\":\"x\"}\nnot", "content": "yes", "ts": 9, "at": 9,
                "sig": with_meta}}),
        )
        .await;
        // An ephemeral text whose first line reads like a list of files.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let files = "{\"files\":[]}";
        let eph = author.sign(&schatter_proto::ephemeral_payload(
            key.id(),
            "c",
            "eph0000000000000001",
            now,
            60,
            "",
            &format!("{files}\nrest"),
        ));
        say(
            &mut ws,
            json!({"t": "eph", "e": {"id": "eph0000000000000001", "channel": "c",
                   "author": author.id(), "ts": now, "ttl": 60, "meta": format!("\n{files}"),
                   "content": "rest", "sig": eph, "at": now}}),
        )
        .await;
        // A reaction and a deletion with the time moved into the id.
        let react = author.sign(&schatter_proto::react_payload(
            key.id(),
            "c",
            "msg0000000000000001\n9",
            5,
            true,
            "👍",
        ));
        say(
            &mut ws,
            json!({"t": "reaction", "channel": "c\nmsg0000000000000001", "id": "9",
                   "user": author.id(), "emoji": "👍", "on": true, "ts": 5, "sig": react}),
        )
        .await;
        park(ws).await;
    })
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    for verified in [false, true, false, false] {
        match next(&mut session).await {
            Event::Frame(Frame::Message { m }) => assert_eq!(m.verified, verified, "{m:?}"),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(
        next(&mut session).await,
        Event::Forged {
            what: "eph",
            user: author_id.clone()
        }
    );
    assert_eq!(
        next(&mut session).await,
        Event::Forged {
            what: "reaction",
            user: author_id
        }
    );
}

/// A conversation has the id its two people give it. Under a channel's id
/// what someone signed for everyone would show as said to one alone.
#[tokio::test]
async fn a_conversation_under_another_id_is_not_one() {
    let peer = Identity::generate("Peer").unwrap();
    let peer_id = peer.id().to_owned();
    let options = server(move |mut ws| async move {
        let key = me();
        let hello = hear(&mut ws).await;
        let nonce = "ab".repeat(32);
        let proof = schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
        say(
            &mut ws,
            json!({"t": "challenge", "v": 1, "server": info(key.id()), "nonce": nonce,
                   "sig": key.sign(&proof)}),
        )
        .await;
        let auth = hear(&mut ws).await;
        let user = auth["user"].as_str().unwrap().to_owned();
        let real = schatter_proto::dm_channel_id(key.id(), &user, peer.id());
        // Two in `ready`: one under a channel's id, one under its own.
        let mut first = ready(key.id(), &user);
        first["dms"] = json!([
            {"channel": "general", "peer": peer.id(), "last_seq": 1},
            {"channel": real, "peer": peer.id(), "last_seq": 1},
        ]);
        say(&mut ws, first).await;
        // And as they come later.
        say(
            &mut ws,
            json!({"t": "dm", "dm": {"channel": "general", "peer": peer.id(), "last_seq": 2}}),
        )
        .await;
        say(
            &mut ws,
            json!({"t": "dm", "dm": {"channel": real, "peer": peer.id(), "last_seq": 2}}),
        )
        .await;
        park(ws).await;
    })
    .await;
    let (mut session, ready) = connect(&options).await.unwrap();
    assert_eq!(ready.dms.len(), 1);
    assert_eq!(ready.dms[0].peer, peer_id);
    assert_ne!(ready.dms[0].channel, "general");
    assert!(matches!(next(&mut session).await, Event::Unreadable(_)));
    match next(&mut session).await {
        Event::Frame(Frame::Dm { dm }) => assert_eq!(dm.channel, ready.dms[0].channel),
        other => panic!("{other:?}"),
    }
}

/// A server keeps what it passes on for as long as it likes. An ephemeral
/// message it hands out again, once read and put away, is not shown again.
#[tokio::test]
async fn an_ephemeral_message_is_passed_on_once() {
    let author = me();
    let options = server(move |mut ws| async move {
        let key = me();
        handshake(&mut ws, &key).await;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let eph = |id: &str| {
            let sig = author.sign(&schatter_proto::ephemeral_payload(
                key.id(),
                "c",
                id,
                now,
                60,
                "",
                "the code is 4711",
            ));
            json!({"t": "eph", "e": {"id": id, "channel": "c", "author": author.id(),
                   "ts": now, "ttl": 60, "content": "the code is 4711", "sig": sig, "at": now}})
        };
        say(&mut ws, eph("eph0000000000000001")).await;
        say(&mut ws, eph("eph0000000000000001")).await;
        say(&mut ws, eph("eph0000000000000002")).await;
        park(ws).await;
    })
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    let id = |event| match event {
        Event::Frame(Frame::Eph { e }) => e.id,
        other => panic!("{other:?}"),
    };
    assert_eq!(id(next(&mut session).await), "eph0000000000000001");
    assert!(matches!(next(&mut session).await, Event::Unreadable(_)));
    assert_eq!(id(next(&mut session).await), "eph0000000000000002");
}

/// A server may have roles this core was not written for. What names one
/// is read all the same, and the member ranks below everyone: a word that
/// is not understood gives nobody standing.
#[tokio::test]
async fn a_role_nobody_knows_is_read_and_ranks_lowest() {
    use schatter_core::wire::Role;
    let options = server(move |mut ws| async move {
        let key = me();
        let hello = hear(&mut ws).await;
        let nonce = "ab".repeat(32);
        let proof = schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
        say(
            &mut ws,
            json!({"t": "challenge", "v": 1, "server": info(key.id()), "nonce": nonce,
                   "sig": key.sign(&proof)}),
        )
        .await;
        let auth = hear(&mut ws).await;
        let user = auth["user"].as_str().unwrap().to_owned();
        let mut first = ready(key.id(), &user);
        first["members"] = json!([
            {"id": "aa".repeat(32), "name": "Captain", "role": "captain", "online": true},
            {"id": "bb".repeat(32), "name": "Mia", "role": "regular", "online": true},
        ]);
        say(&mut ws, first).await;
        say(
            &mut ws,
            json!({"t": "member", "member":
                   {"id": "cc".repeat(32), "name": "X", "role": "", "online": true}}),
        )
        .await;
        park(ws).await;
    })
    .await;
    let (mut session, ready) = connect(&options).await.unwrap();
    assert_eq!(ready.members[0].role, Role::Unknown);
    assert_eq!(ready.members[1].role, Role::Regular);
    assert!(Role::Unknown < Role::Member && Role::Member < Role::Regular);
    match next(&mut session).await {
        Event::Frame(Frame::Member { member }) => assert_eq!(member.role, Role::Unknown),
        other => panic!("{other:?}"),
    }
}

/// A frame may be 16 MB, and members, channels and messages are kept by
/// the thousand. Each is held to the size such a thing can have, so a
/// server cannot have megabytes kept for every one of them.
#[tokio::test]
async fn what_is_kept_by_the_thousand_is_no_larger_than_it_can_be() {
    use schatter_core::wire::{MAX_NAME_BYTES, MAX_TEXT_BYTES};
    let mut options = server(move |mut ws| async move {
        let key = me();
        let hello = hear(&mut ws).await;
        let nonce = "ab".repeat(32);
        let proof =
            schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
        say(
            &mut ws,
            json!({"t": "challenge", "v": 1, "server": info(key.id()), "nonce": nonce,
                   "sig": key.sign(&proof)}),
        )
        .await;
        let auth = hear(&mut ws).await;
        let user = auth["user"].as_str().unwrap().to_owned();
        let long = "n".repeat(1024 * 1024);
        let member = |id: &str, name: &str| json!({"id": id, "name": name, "role": "member"});
        let channel = |id: &str, name: &str, topic: &str| {
            json!({"id": id, "name": name, "kind": "text", "topic": topic})
        };
        let mut first = ready(key.id(), &user);
        first["members"] = json!([
            member("a", &long),
            member(&long, "b"),
            {"id": "c", "name": "c", "role": "member", "groups": vec!["g"; 300]},
            member("d", &"n".repeat(MAX_NAME_BYTES)),
        ]);
        first["channels"] = json!([
            channel("c", "general", ""),
            channel("big", &long, ""),
            channel("deep", "x", &long),
        ]);
        first["groups"] = json!([{"id": "g", "name": long}, {"id": "h", "name": "crew"}]);
        first["voice"] = json!([{"user": "a", "channel": long}]);
        say(&mut ws, first).await;

        say(&mut ws, json!({"t": "member", "member": member("e", &long)})).await;
        say(&mut ws, json!({"t": "channel", "channel": channel("more", &long, "")})).await;
        let message = |id: &str, content: &str| {
            json!({"seq": 1, "id": id, "channel": "c", "author": "a", "content": content,
                   "ts": 5, "at": 5, "sig": ""})
        };
        let text = "t".repeat(MAX_TEXT_BYTES + 1);
        say(&mut ws, json!({"t": "message", "m": message("m1", &text)})).await;
        say(
            &mut ws,
            json!({"t": "history", "channel": "c", "more": false,
                   "messages": [message("m2", &text), message("m3", "short"),
                                message(&long, "short")]}),
        )
        .await;
        say(
            &mut ws,
            json!({"t": "edited", "channel": "c", "id": "m3", "content": text,
                   "edit": {"ts": 7, "sig": ""}}),
        )
        .await;
        say(
            &mut ws,
            json!({"t": "members", "members": [{"id": "f", "name": long}, {"id": "g", "name": "G"}]}),
        )
        .await;
        park(ws).await;
    })
    .await;
    // Megabytes at a time, written and read by an unoptimised build: that
    // takes about the half second the other tests give a server to answer.
    options.timeouts.handshake = Duration::from_secs(4);
    options.timeouts.idle = Duration::from_secs(3);
    let (mut session, ready) = connect(&options).await.unwrap();
    let ids = |members: &[schatter_core::wire::Member]| {
        members.iter().map(|m| m.id.clone()).collect::<Vec<_>>()
    };
    assert_eq!(ids(&ready.members), ["d"]);
    assert_eq!(ready.channels.len(), 1);
    assert_eq!(ready.channels[0].id, "c");
    assert_eq!(ready.groups.len(), 1);
    assert!(ready.voice.is_empty());
    for _ in 0..3 {
        assert!(matches!(next(&mut session).await, Event::Unreadable(_)));
    }
    match next(&mut session).await {
        Event::Frame(Frame::History { messages, .. }) => {
            assert_eq!(messages.len(), 1);
            assert_eq!(messages[0].id, "m3");
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(next(&mut session).await, Event::Unreadable(_)));
    match next(&mut session).await {
        Event::Frame(Frame::Members { members }) => {
            assert_eq!(members.len(), 1);
            assert_eq!(members[0].id, "g");
        }
        other => panic!("{other:?}"),
    }
}

// ------------------------------------------------ fix-06: session, signing
//
// The findings of the review of December 2026 (`docs/review/`) about the
// session, what it verifies and the strings that are signed. R09-1 and
// R11-3 are the verifier's tests (`verify-03`), no longer ignored.

/// A server whose key is `key`, that logs in and then says `frames`.
async fn saying(key: Identity, frames: Vec<Value>) -> Options {
    server(move |mut ws| async move {
        let hello = hear(&mut ws).await;
        let nonce = "ab".repeat(32);
        let proof = schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
        say(
            &mut ws,
            json!({"t": "challenge", "v": 1, "server": info(key.id()), "nonce": nonce,
                   "sig": key.sign(&proof)}),
        )
        .await;
        let auth = hear(&mut ws).await;
        let user = auth["user"].as_str().unwrap().to_owned();
        let mut ready = ready(key.id(), &user);
        ready["channels"] = json!([{"id": "c", "name": "c", "kind": "text"}]);
        say(&mut ws, ready).await;
        for frame in frames {
            say(&mut ws, frame).await;
        }
        park(ws).await;
    })
    .await
}

const MSG: &str = "msg0000000000000001";

/// A message `author` signed in channel `c` on server `server`.
fn signed_message(server: &Identity, author: &Identity, ts: i64, content: &str) -> Value {
    signed_message_as(server, author, MSG, ts, content)
}

fn signed_message_as(
    server: &Identity,
    author: &Identity,
    id: &str,
    ts: i64,
    content: &str,
) -> Value {
    let sig = author.sign(&schatter_proto::message_payload(
        server.id(),
        "c",
        id,
        ts,
        content,
    ));
    json!({"seq": 1, "id": id, "channel": "c", "author": author.id(),
           "content": content, "ts": ts, "at": ts, "sig": sig})
}

/// R09-1: an entry the actor did not sign is not taken as theirs. A
/// moderator's deletion is checked by the signature it carries inside; an
/// entry with no signature at all is the server's word (`None`), which an
/// honest server of an older version still serves.
#[tokio::test]
async fn an_audit_entry_without_a_signature_is_not_taken_as_the_actors() {
    let key = me();
    let moderator = me();
    let victim = me();
    let forged_delete = key.sign(&schatter_proto::delete_payload(key.id(), "c", MSG, 5));
    let honest_delete = moderator.sign(&schatter_proto::delete_payload(key.id(), "c", MSG, 5));
    let delete_act = |sig: &str| {
        json!({"k": "message_delete", "channel": "c", "id": MSG,
               "author": victim.id(), "ts": 5, "sig": sig})
        .to_string()
    };
    let entry = |seq: i64, ts: i64, act: String| {
        json!({"seq": seq, "id": format!("act{seq:016}"), "actor": moderator.id(),
               "ts": ts, "at": 5, "act": act, "sig": null})
    };
    let entries = vec![
        // 1. A ban with no signature: only the server says so.
        entry(1, 5, json!({"k": "ban", "user": victim.id()}).to_string()),
        // 2. A role change, the same way.
        entry(
            2,
            5,
            json!({"k": "role", "user": victim.id(), "role": "admin"}).to_string(),
        ),
        // 3. A moderator's deletion as the honest server writes it, with a
        //    deletion signature by somebody else (the server) inside.
        entry(3, 5, delete_act(&forged_delete)),
        // 4. The same with the moderator's own signature: what an honest
        //    server sends.
        entry(4, 5, delete_act(&honest_delete)),
        // 5. The moderator's signature, shown at another time than signed.
        entry(5, 6, delete_act(&honest_delete)),
        // 6. A deletion whose signature inside is missing, or no text.
        entry(
            6,
            5,
            json!({"k": "message_delete", "channel": "c", "id": MSG, "ts": 5}).to_string(),
        ),
        entry(
            7,
            5,
            json!({"k": "message_delete", "channel": 1, "id": MSG, "ts": "5", "sig": 0})
                .to_string(),
        ),
        // 7. A deletion of a message whose id would end a line.
        entry(
            8,
            5,
            json!({"k": "message_delete", "channel": "c", "id": format!("{MSG}\n5"),
                   "ts": 5, "sig": honest_delete})
            .to_string(),
        ),
    ];
    let options = saying(
        key,
        vec![json!({"t": "audit", "more": false, "entries": entries})],
    )
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    let verified: Vec<Option<bool>> = match next(&mut session).await {
        Event::Frame(Frame::Audit { entries, .. }) => entries.iter().map(|e| e.verified).collect(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        verified,
        [
            None,
            None,
            Some(false),
            Some(true),
            Some(false),
            Some(false),
            Some(false),
            Some(false)
        ],
        "an unsigned entry passed as the moderator's"
    );
}

/// R11-3: a v1 message cut along other lines (the id takes the time, the
/// time takes the first line of the text) is not the author's, and nor is
/// anything else whose fields are not of the form signed.
#[tokio::test]
async fn a_message_cut_along_other_lines_is_not_verified() {
    let key = me();
    let author = me();
    // What the author signed: v1, text "3\nyes" at ts 1000.
    let genuine = signed_message(&key, &author, 1000, "3\nyes");
    // The same bytes cut elsewhere: the id takes the ts, the "3" becomes the
    // ts, and the text is only "yes".
    let mut recut = genuine.clone();
    recut["id"] = json!(format!("{MSG}\n1000"));
    recut["ts"] = json!(3);
    recut["content"] = json!("yes");
    // A time before 1970, and an id that is none, both signed as they are.
    let before = {
        let sig = author.sign(&schatter_proto::message_payload(
            key.id(),
            "c",
            MSG,
            -1,
            "x",
        ));
        json!({"seq": 1, "id": MSG, "channel": "c", "author": author.id(),
               "content": "x", "ts": -1, "at": 1, "sig": sig})
    };
    let short = signed_message_as(&key, &author, "m1", 5, "x");
    let options = saying(
        key,
        vec![
            json!({"t": "message", "m": genuine}),
            json!({"t": "message", "m": recut}),
            json!({"t": "message", "m": before}),
            json!({"t": "message", "m": short}),
        ],
    )
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    let mut seen = Vec::new();
    for _ in 0..4 {
        match next(&mut session).await {
            Event::Frame(Frame::Message { m }) => seen.push(m.verified),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(
        seen,
        [true, false, false, false],
        "a message not of the form signed passed as verified"
    );
}

/// The same holds for an edit, a reaction, a deletion and a poke: a field
/// that would end a line, or a time no sender may name, is not verified.
#[tokio::test]
async fn nothing_signed_is_read_along_other_lines() {
    let key = me();
    let author = me();
    let k = key.id().to_owned();
    // An edit whose meta holds a newline, which moves where the text
    // starts: signed with meta "{}" and text "\nhi", sent as meta "{}\n"
    // and text "hi".
    let sig = author.sign(&schatter_proto::edit_payload(&k, "c", MSG, 7, "{}", "\nhi"));
    let mut edited = signed_message(&key, &author, 5, "old");
    edited["meta"] = json!("{}\n");
    edited["content"] = json!("hi");
    edited["edit"] = json!({"ts": 7, "sig": sig});
    // A reaction and a deletion whose id takes the time.
    let react = author.sign(&schatter_proto::react_payload(&k, "c", MSG, 7, true, "x"));
    let delete = author.sign(&schatter_proto::delete_payload(&k, "c", MSG, 7));
    let options = saying(
        key,
        vec![
            json!({"t": "message", "m": edited}),
            json!({"t": "reaction", "channel": "c", "id": format!("{MSG}\n7"),
                   "user": author.id(), "emoji": "x", "on": true, "ts": 7, "sig": react}),
            json!({"t": "deleted", "channel": "c\n", "id": MSG, "by": author.id(), "ts": 7,
                   "sig": delete}),
        ],
    )
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    match next(&mut session).await {
        Event::Frame(Frame::Message { m }) => assert!(!m.verified, "{m:?}"),
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        next(&mut session).await,
        Event::Forged {
            what: "reaction",
            ..
        }
    ));
    match next(&mut session).await {
        Event::Frame(Frame::Deleted { verified, .. }) => assert!(!verified),
        other => panic!("{other:?}"),
    }
}

/// R09-6: a challenge whose nonce is not 64 hex digits, as the server
/// makes it, ends the handshake, and no login follows.
#[tokio::test]
async fn a_challenge_needs_a_nonce_of_its_own() {
    for nonce in ["", "ab", &"ab".repeat(64), &"AB".repeat(32)] {
        let nonce = nonce.to_owned();
        let digits = nonce.len();
        let (heard, told) = tokio::sync::oneshot::channel();
        let options = server(move |mut ws| async move {
            let hello = hear(&mut ws).await;
            let key = me();
            let proof =
                schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
            say(
                &mut ws,
                json!({"t": "challenge", "v": 1, "server": info(key.id()), "nonce": nonce,
                       "sig": key.sign(&proof)}),
            )
            .await;
            let _ = heard.send(hear(&mut ws).await);
        })
        .await;
        assert!(
            matches!(connect(&options).await, Err(Error::Protocol(_))),
            "a nonce of {digits} digits"
        );
        assert_eq!(told.await.unwrap(), Value::Null, "a login followed");
    }
}

/// R09-11: a server that proves another key than the one pinned is
/// refused before it is told who asks.
#[tokio::test]
async fn another_key_at_a_pinned_address_is_told_nothing() {
    let (heard, told) = tokio::sync::oneshot::channel();
    let impostor = me();
    let found = impostor.id().to_owned();
    let mut options = server(move |mut ws| async move {
        let hello = hear(&mut ws).await;
        let nonce = "ab".repeat(32);
        let proof = schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
        say(
            &mut ws,
            json!({"t": "challenge", "v": 1, "server": info(impostor.id()), "nonce": nonce,
                   "sig": impostor.sign(&proof)}),
        )
        .await;
        let _ = heard.send(hear(&mut ws).await);
    })
    .await;
    let pinned = me().id().to_owned();
    options.expect_server = Some(pinned.clone());
    assert_eq!(
        connect(&options).await.err(),
        Some(Error::ServerChanged {
            expected: pinned,
            found
        })
    );
    assert_eq!(told.await.unwrap(), Value::Null, "a login followed");
}

/// R09-3 and R09-4: after the login, an error is quoted in a few words, and
/// a `server` frame that names another server is not passed on.
#[tokio::test]
async fn after_the_login_an_error_is_short_and_a_server_is_itself() {
    let key = me();
    let k = key.id().to_owned();
    let other = me();
    let options = saying(
        key,
        vec![
            json!({"t": "error", "code": "x".repeat(1_000_000), "message": "é".repeat(2_000_000),
                   "ref": "r".repeat(100_000)}),
            json!({"t": "error", "code": "bad", "message": "no", "ref": MSG}),
            json!({"t": "error", "code": "busy", "message": "no", "ref": "voice_join"}),
            json!({"t": "error", "code": "bad", "message": "no", "ref": "a\nb"}),
            json!({"t": "server", "server": info(other.id())}),
            json!({"t": "server", "server": info(&k)}),
        ],
    )
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    match next(&mut session).await {
        Event::Frame(Frame::Error {
            code,
            message,
            reference,
        }) => {
            assert!(code.len() <= 64 + 3, "{}", code.len());
            assert!(message.len() <= 300 + 3, "{}", message.len());
            assert_eq!(reference, None);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        next(&mut session).await,
        Event::Frame(Frame::Error {
            code: "bad".into(),
            message: "no".into(),
            reference: Some(MSG.into())
        })
    );
    // A word the server refers to, as an honest one does.
    assert_eq!(
        next(&mut session).await,
        Event::Frame(Frame::Error {
            code: "busy".into(),
            message: "no".into(),
            reference: Some("voice_join".into())
        })
    );
    assert_eq!(
        next(&mut session).await,
        Event::Frame(Frame::Error {
            code: "bad".into(),
            message: "no".into(),
            reference: None
        })
    );
    assert_eq!(
        next(&mut session).await,
        Event::Forged {
            what: "server",
            user: other.id().to_owned()
        }
    );
    match next(&mut session).await {
        Event::Frame(Frame::Server { server }) => assert_eq!(server.id, k),
        other => panic!("{other:?}"),
    }
}

/// R09-11: `messages` is checked like `history`.
#[tokio::test]
async fn messages_asked_for_by_id_are_checked_too() {
    let key = me();
    let author = me();
    let genuine = signed_message(&key, &author, 5, "mine");
    let mut forged = genuine.clone();
    forged["content"] = json!("not mine");
    let options = saying(
        key,
        vec![
            json!({"t": "messages", "channel": "c", "messages": [genuine, forged],
                    "gone": []}),
        ],
    )
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    match next(&mut session).await {
        Event::Frame(Frame::Messages { messages, .. }) => assert_eq!(
            messages.iter().map(|m| m.verified).collect::<Vec<_>>(),
            [true, false]
        ),
        other => panic!("{other:?}"),
    }
}

/// R09-5: a ping period of zero is refused, not a panic in the session.
#[tokio::test]
async fn a_ping_period_of_zero_is_refused() {
    let options = server(|mut ws| async move {
        handshake(&mut ws, &me()).await;
        park(ws).await;
    })
    .await;
    let mut zero = options.clone();
    zero.timeouts.ping = Duration::ZERO;
    assert_eq!(
        connect(&zero).await.err(),
        Some(Error::Invalid("a ping period of zero"))
    );
}

/// R09-10: who reacted to a message is checked against the channel the
/// message was seen in; whoever did not sign is left out, and of a message
/// not seen here nothing is passed on.
#[tokio::test]
async fn who_reacted_is_who_signed() {
    let key = me();
    let author = me();
    let k = key.id().to_owned();
    let genuine = author.sign(&schatter_proto::react_payload(&k, "c", MSG, 7, true, "👍"));
    let elsewhere = author.sign(&schatter_proto::react_payload(&k, "d", MSG, 7, true, "👍"));
    let message = signed_message(&key, &author, 5, "hi");
    let item = |sig: &str| json!({"user": author.id(), "emoji": "👍", "ts": 7, "sig": sig});
    let options = saying(
        key,
        vec![
            // Before the message was seen.
            json!({"t": "reactions", "id": MSG, "items": [item(&genuine)]}),
            json!({"t": "history", "channel": "c", "more": false, "messages": [message]}),
            json!({"t": "reactions", "id": MSG,
                   "items": [item(&genuine), item(&elsewhere), item(&"00".repeat(64))]}),
        ],
    )
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    assert!(matches!(next(&mut session).await, Event::Unreadable(_)));
    assert!(matches!(
        next(&mut session).await,
        Event::Frame(Frame::History { .. })
    ));
    match next(&mut session).await {
        Event::Frame(Frame::Reactions { items, .. }) => {
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].sig, genuine);
        }
        other => panic!("{other:?}"),
    }
}

/// R22-6: one frame cannot ask for more than so many signature checks:
/// past them, messages are passed on as nobody's but the server's.
#[tokio::test]
async fn a_page_asks_for_so_many_checks_and_no_more() {
    let key = me();
    let author = me();
    let messages: Vec<Value> = (0..1005)
        .map(|n| signed_message_as(&key, &author, &format!("msg{n:016}"), 5, "x"))
        .collect();
    let options = saying(
        key,
        vec![json!({"t": "history", "channel": "c", "more": false, "messages": messages})],
    )
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    let event = tokio::time::timeout(Duration::from_secs(60), session.next())
        .await
        .unwrap()
        .unwrap();
    match event {
        Event::Frame(Frame::History { messages, .. }) => {
            assert_eq!(messages.len(), 1005);
            assert_eq!(messages.iter().filter(|m| m.verified).count(), 1000);
            assert!(messages[..1000].iter().all(|m| m.verified));
        }
        other => panic!("{other:?}"),
    }
}

/// R09-2: what waits to be taken is bounded in bytes, not only in frames.
/// A server sends frames of 4 MB that parse to nearly nothing; while none
/// is taken, reading stops after about 16 MB of them, and goes on once
/// they are taken.
#[tokio::test]
async fn what_waits_to_be_taken_has_an_end_in_bytes() {
    const FRAMES: usize = 20;
    let pad = "a".repeat(4 * 1024 * 1024);
    let frames = (0..FRAMES)
        .map(|n| json!({"t": "invite", "code": n.to_string(), "pad": pad}))
        .collect();
    let mut options = saying(me(), frames).await;
    options.timeouts.idle = Duration::from_secs(5);
    let (mut session, _) = connect(&options).await.unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    let waiting = session.waiting();
    assert!(
        waiting <= 16 * 1024 * 1024 + 4 * 1024 * 1024 + 4096,
        "{} MB wait to be taken",
        waiting / 1024 / 1024
    );
    for n in 0..FRAMES {
        match next(&mut session).await {
            Event::Frame(Frame::Invite { code }) => assert_eq!(code, n.to_string()),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(session.waiting(), 0);
}

/// R09-9: while events are not taken, requests still go out and pings
/// still keep the connection, and the time the server may be silent
/// starts again once reading does.
#[tokio::test]
async fn a_consumer_that_takes_nothing_for_a_while_still_speaks() {
    let (heard, told) = tokio::sync::oneshot::channel();
    let options = server(move |mut ws| async move {
        handshake(&mut ws, &me()).await;
        // More events than the queue holds.
        for n in 0..300 {
            say(&mut ws, json!({"t": "invite", "code": n.to_string()})).await;
        }
        // Then it waits for what the client asks, and answers it.
        let asked = loop {
            let frame = hear(&mut ws).await;
            if frame.is_null() || frame["t"] == "bans_get" {
                break frame;
            }
        };
        let _ = heard.send(asked);
        loop {
            say(&mut ws, json!({"t": "invite", "code": "still here"})).await;
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    // Longer than the server may be silent, taking nothing.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    tokio::time::timeout(Duration::from_secs(2), session.request(Request::BansGet))
        .await
        .expect("a request waited for events to be taken")
        .unwrap();
    let asked = tokio::time::timeout(Duration::from_secs(2), told)
        .await
        .expect("the request did not go out while events waited")
        .unwrap();
    assert_eq!(asked["t"], "bans_get");
    for _ in 0..300 {
        match next(&mut session).await {
            Event::Frame(Frame::Invite { .. }) => {}
            other => panic!("{other:?}"),
        }
    }
}

// ------------------------------------------------------ fix-07: core state
//
// What `State` keeps of a server has an end in bytes, not only in count
// (R10-1, R22-1); a message brings no more reactions than live ones make
// (R10-3, R22-2); a frame costs what it reads (R22-3); a `ready` lists each
// channel once (R22-4); removals say whether they were signed (R10-8);
// an older edit does not replace a newer one (R10-9).

mod fix07 {
    use super::*;
    use schatter_core::State;
    use schatter_core::state::{
        MAX_EMOJI, MAX_LOG_BYTES, MAX_LOGS_BYTES, MAX_MEMBERS_BYTES, MAX_REACTIONS,
        MAX_VOICE_BYTES, weigh,
    };
    use schatter_core::wire::{MAX_CONTENT, MAX_META};

    pub const SERVER: &str = "5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e";
    pub const USER: &str = "abababababababababababababababababababababababababababababababab";

    pub fn parse(v: Value) -> Frame {
        Frame::parse(&v.to_string()).expect("a frame")
    }

    /// A state of a server with these channels and conversations.
    pub fn state(channels: usize, dms: usize) -> State {
        let channels: Vec<Value> = (0..channels)
            .map(|i| json!({"id": format!("c{i}"), "name": "n", "kind": "text", "position": i}))
            .collect();
        let dms: Vec<Value> = (0..dms)
            .map(|i| json!({"channel": format!("d{i}"), "peer": USER}))
            .collect();
        let Frame::Ready(ready) = parse(json!({"t": "ready",
            "me": {"id": USER, "name": "me", "role": "member"},
            "server": {"id": SERVER, "name": "S"}, "channels": channels, "dms": dms}))
        else {
            unreachable!()
        };
        State::new(*ready)
    }

    pub fn message(channel: &str, seq: i64) -> Value {
        json!({"seq": seq, "id": format!("msg{seq:017}"), "channel": channel, "author": USER,
               "content": "x", "ts": seq, "at": seq, "sig": "ab"})
    }

    /// A message as large as a message may be.
    fn largest(channel: &str, seq: i64) -> Frame {
        let mut m = message(channel, seq);
        m["content"] = json!("x".repeat(MAX_CONTENT));
        m["meta"] = json!("y".repeat(MAX_META));
        parse(json!({"t": "message", "m": m}))
    }

    fn held(state: &State, channel: &str) -> usize {
        state
            .log(channel)
            .map_or(0, |log| log.messages.iter().map(weigh).sum())
    }

    #[test]
    fn a_message_larger_than_any_server_sends_is_not_kept() {
        // As it comes from a server: refused when read, or left out by the
        // session's checks and the state it is handed to (main's way, one
        // item at a time). Either way none of it is kept.
        let not_kept = |frame: Value| {
            let Ok(frame) = Frame::parse(&frame.to_string()) else {
                return;
            };
            let mut state = state(1, 0);
            state.apply(&frame);
            assert_eq!(held(&state, "c0"), 0, "a message larger than any is kept");
            assert!(
                state.members.values().all(|m| m.fits()),
                "a member too large"
            );
            assert!(
                state.channels.iter().all(|c| c.fits()),
                "a channel too large"
            );
        };
        let mut m = message("c0", 1);
        m["content"] = json!("x".repeat(4 * 1024 * 1024));
        not_kept(json!({"t": "message", "m": m.clone()}));
        not_kept(json!({"t": "history", "channel": "c0", "messages": [m]}));
        let mut long = message("c0", 3);
        long["meta"] = json!("y".repeat(MAX_META + 1));
        not_kept(json!({"t": "message", "m": long}));
        for frame in [
            json!({"t": "member", "member": {"id": USER, "name": "n".repeat(1 << 20), "role": "member"}}),
            json!({"t": "voice_state", "state": {"user": USER, "channel": "v",
                   "viewers": vec![USER; 5000]}}),
            json!({"t": "channel", "channel": {"id": "c0", "name": "n", "kind": "text",
                   "topic": "t".repeat(1 << 20)}}),
            json!({"t": "members", "members": [{"id": USER, "name": "n".repeat(1 << 20)}]}),
        ] {
            not_kept(frame);
        }

        // Handed to a state some other way: not kept either.
        let mut state = state(1, 0);
        let Frame::Message { m: mut big } = parse(json!({"t": "message", "m": message("c0", 1)}))
        else {
            unreachable!()
        };
        big.content = "x".repeat(1 << 20);
        assert!(!state.apply(&Frame::Message { m: big.clone() }).messages);
        state.apply(&Frame::History {
            channel: "c0".into(),
            messages: vec![big],
            more: false,
            more_after: false,
        });
        assert_eq!(held(&state, "c0"), 0);
    }

    /// `repro log-bytes` of review 22: messages that each fit, as many as
    /// the server likes, in one channel and in many.
    #[test]
    fn a_log_and_all_logs_have_an_end_in_bytes() {
        let mut state = state(12, 0);
        for seq in 0..400 {
            state.apply(&largest("c0", seq));
        }
        let log = state.log("c0").unwrap();
        assert!(
            held(&state, "c0") <= MAX_LOG_BYTES,
            "{} messages, {} bytes held in one log",
            log.messages.len(),
            held(&state, "c0")
        );
        assert!(log.more_before, "the log says it let the oldest go");
        assert_eq!(log.messages.last().unwrap().seq, 399, "the newest stay");

        for channel in 1..12 {
            for seq in 0..260 {
                state.apply(&largest(&format!("c{channel}"), seq));
            }
        }
        let total: usize = (0..12).map(|c| held(&state, &format!("c{c}"))).sum();
        assert!(total <= MAX_LOGS_BYTES, "{total} bytes held in all logs");
        // The one written to last keeps what was just written.
        assert_eq!(state.log("c11").unwrap().messages.last().unwrap().seq, 259);
    }

    /// Read backwards past the budget, a log lets the newest go, and says
    /// so, as it does past `MAX_LOG`.
    #[test]
    fn a_log_read_backwards_lets_the_newest_go_and_says_so() {
        let mut state = state(1, 0);
        let page = |from: i64, more: bool| {
            let messages: Vec<Value> = (from..from + 50)
                .map(|seq| {
                    let mut m = message("c0", seq);
                    m["content"] = json!("x".repeat(MAX_CONTENT));
                    m["meta"] = json!("y".repeat(MAX_META));
                    m
                })
                .collect();
            parse(
                json!({"t": "history", "channel": "c0", "messages": messages,
                         "more": more}),
            )
        };
        state.apply(&page(1000, true));
        let mut from = 1000;
        while from > 500 {
            from -= 50;
            state.apply(&page(from, true));
        }
        let log = state.log("c0").unwrap();
        assert!(held(&state, "c0") <= MAX_LOG_BYTES);
        assert_eq!(log.messages[0].seq, 500, "what was asked for is kept");
        assert!(log.messages.last().unwrap().seq < 1049);
        assert!(log.more_after, "the log does not say the newest went");
    }

    #[test]
    fn members_and_voice_have_an_end_in_bytes() {
        let mut state = state(0, 0);
        let groups: Vec<String> = (0..256).map(|g| format!("{g:0>200}")).collect();
        for n in 0..3000 {
            let id = format!("{n:064x}");
            state.apply(&parse(
                json!({"t": "member", "member": {"id": id, "name": "n",
                "role": "member", "groups": groups}}),
            ));
            let viewers = vec![USER; 1024];
            state.apply(&parse(json!({"t": "voice_state", "state": {"user": id,
                "channel": "v", "viewers": viewers}})));
        }
        let members: usize = state
            .members
            .values()
            .map(|m| m.groups.iter().map(String::len).sum::<usize>())
            .sum();
        assert!(members <= MAX_MEMBERS_BYTES, "{members} bytes of members");
        let voice: usize = state
            .voice
            .values()
            .map(|v| v.viewers.iter().map(String::len).sum::<usize>())
            .sum();
        assert!(voice <= MAX_VOICE_BYTES, "{voice} bytes of voice");
        // Who is known is still kept up, and who leaves makes room.
        let first = format!("{:064x}", 0);
        state.apply(&parse(
            json!({"t": "member", "member": {"id": first, "name": "renamed",
            "role": "member"}}),
        ));
        assert_eq!(state.members[&first].name, "renamed");
        state.apply(&parse(
            json!({"t": "voice_state", "state": {"user": first}}),
        ));
        assert!(!state.voice.contains_key(&first));
    }

    #[test]
    fn the_reactions_a_message_brings_have_an_end() {
        let mut reactions: Vec<Value> = (0..100)
            .map(|i| json!({"e": format!("e{i}"), "n": 1}))
            .collect();
        reactions.insert(0, json!({"e": "", "n": 1}));
        reactions.insert(1, json!({"e": "x".repeat(MAX_EMOJI + 1), "n": 1}));
        reactions.insert(2, json!({"e": "e0", "n": 7, "me": true}));
        reactions.insert(3, json!({"e": "zero", "n": 0, "me": true}));
        let mut m = message("c0", 1);
        m["reactions"] = json!(reactions);
        let check = |state: &State| {
            let r = &state.log("c0").unwrap().messages[0].reactions;
            assert_eq!(r.len(), MAX_REACTIONS);
            assert!(
                r.iter()
                    .all(|r| !r.e.is_empty() && r.e.len() <= MAX_EMOJI && r.n > 0)
            );
            let mut kinds: Vec<&str> = r.iter().map(|r| r.e.as_str()).collect();
            kinds.sort_unstable();
            kinds.dedup();
            assert_eq!(kinds.len(), r.len(), "an emoji twice");
            assert_eq!(
                (r[0].e.as_str(), r[0].n),
                ("e0", 7),
                "the first of each is kept"
            );
        };
        // As read from a server, before any state.
        let Frame::Message { m: read } = parse(json!({"t": "message", "m": m})) else {
            unreachable!()
        };
        assert_eq!(read.reactions.len(), MAX_REACTIONS, "as read");
        // Live, and in a page.
        let mut state = state(1, 0);
        state.apply(&parse(json!({"t": "message", "m": m})));
        check(&state);
        let mut state = super::fix07::state(1, 0);
        state.apply(&parse(
            json!({"t": "history", "channel": "c0", "messages": [m]}),
        ));
        check(&state);
        // And handed to a state without being read: the same.
        let Frame::Message { m: mut raw } = parse(json!({"t": "message", "m": message("c0", 1)}))
        else {
            unreachable!()
        };
        raw.reactions = (0..200)
            .map(|i| schatter_core::wire::ReactionCount {
                e: format!("{i}{}", "e".repeat(200)),
                n: 1,
                me: false,
            })
            .collect();
        let mut state = super::fix07::state(1, 0);
        state.apply(&Frame::Message { m: raw });
        assert!(state.log("c0").unwrap().messages[0].reactions.is_empty());
    }

    /// `repro purged` of review 22: a frame of 40 bytes against 12 000
    /// logs and 10 000 conversations, and a `ready` again.
    #[test]
    fn a_purge_and_a_ready_cost_no_more_than_the_logs_they_read() {
        let mut state = state(2000, 10_000);
        for i in 0..2000 {
            state.apply(&parse(
                json!({"t": "message", "m": message(&format!("c{i}"), 1)}),
            ));
        }
        for i in 0..10_000 {
            state.apply(&parse(
                json!({"t": "message", "m": message(&format!("d{i}"), 1)}),
            ));
        }
        let purged = parse(json!({"t": "purged", "user": "00", "since_seq": 0}));
        let start = std::time::Instant::now();
        for _ in 0..20 {
            state.apply(&purged);
        }
        let purges = start.elapsed();
        let channels: Vec<Value> = (0..2000)
            .map(|i| json!({"id": format!("c{i}"), "name": "n", "kind": "text"}))
            .collect();
        let dms: Vec<Value> = (0..10_000)
            .map(|i| json!({"channel": format!("d{i}"), "peer": USER}))
            .collect();
        let again = parse(
            json!({"t": "ready", "me": {"id": USER, "name": "me", "role": "member"},
            "server": {"id": SERVER, "name": "S"}, "channels": channels, "dms": dms}),
        );
        let start = std::time::Instant::now();
        for _ in 0..5 {
            state.apply(&again);
        }
        let readies = start.elapsed();
        assert!(state.log("d9999").is_some() && state.log("c1999").is_some());
        assert!(
            purges < Duration::from_secs(1) && readies < Duration::from_secs(1),
            "20 purges took {purges:?}, 5 readies {readies:?}"
        );
    }

    #[test]
    fn a_ready_cannot_list_a_channel_or_a_conversation_twice() {
        let Frame::Ready(ready) = parse(json!({"t": "ready",
            "me": {"id": USER, "name": "me", "role": "member"},
            "server": {"id": SERVER, "name": "S"},
            "channels": [{"id": "c0", "name": "one", "kind": "text"},
                         {"id": "c0", "name": "two", "kind": "voice"}],
            "dms": [{"channel": "d0", "peer": USER}, {"channel": "d0", "peer": SERVER}]}))
        else {
            unreachable!()
        };
        let mut state = State::new(*ready.clone());
        let check = |state: &State| {
            assert_eq!(state.channels.len(), 1);
            assert_eq!(state.channels[0].name, "one");
            assert_eq!(state.dms.len(), 1);
            assert_eq!(state.dms[0].peer, USER);
        };
        check(&state);
        state.apply(&Frame::Ready(ready));
        check(&state);
    }

    pub const MSG: &str = "msg0000000000000001";

    /// A message `author` signed in channel `c` on server `server`.
    pub fn signed(server: &Identity, author: &Identity, ts: i64, content: &str) -> Value {
        let sig = author.sign(&schatter_proto::message_payload(
            server.id(),
            "c",
            MSG,
            ts,
            content,
        ));
        json!({"seq": 1, "id": MSG, "channel": "c", "author": author.id(),
               "content": content, "ts": ts, "at": ts, "sig": sig})
    }

    /// A server whose key is `key`, with a channel `c`, that logs in and
    /// then says `frames`.
    pub async fn saying(key: Identity, frames: Vec<Value>) -> Options {
        server(move |mut ws| async move {
            let hello = hear(&mut ws).await;
            let nonce = "ab".repeat(32);
            let proof =
                schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
            say(
                &mut ws,
                json!({"t": "challenge", "v": 1, "server": info(key.id()), "nonce": nonce,
                       "sig": key.sign(&proof)}),
            )
            .await;
            let auth = hear(&mut ws).await;
            let user = auth["user"].as_str().unwrap().to_owned();
            let mut ready = ready(key.id(), &user);
            ready["channels"] = json!([{"id": "c", "name": "c", "kind": "text"}]);
            say(&mut ws, ready).await;
            for frame in frames {
                say(&mut ws, frame).await;
            }
            park(ws).await;
        })
        .await
    }

    /// Verify 03 showed an unsigned `deleted` and a `purged` take a signed
    /// message away. They still do (a server can withhold a message
    /// anyway), but the log says whether the removal was signed.
    #[tokio::test]
    async fn a_removal_says_whether_it_was_signed() {
        let key = me();
        let author = me();
        let message = signed(&key, &author, 5, "still here");
        let forged = key.sign(&schatter_proto::delete_payload(key.id(), "c", MSG, 6));
        let honest = author.sign(&schatter_proto::delete_payload(key.id(), "c", MSG, 7));
        let author_id = author.id().to_owned();
        let history = json!({"t": "history", "channel": "c", "more": false, "messages": [message]});
        let options = saying(
            key,
            vec![
                history.clone(),
                json!({"t": "deleted", "channel": "c", "id": MSG, "by": author_id, "ts": 6,
                       "sig": forged}),
                history.clone(),
                json!({"t": "purged", "user": author_id, "since_seq": 0}),
                history,
                json!({"t": "deleted", "channel": "c", "id": MSG, "by": author_id, "ts": 7,
                       "sig": honest}),
            ],
        )
        .await;
        let (mut session, ready) = connect(&options).await.unwrap();
        let mut state = State::new(ready);
        let mut removed = Vec::new();
        for _ in 0..6 {
            let Event::Frame(frame) = next(&mut session).await else {
                panic!("not a frame")
            };
            state.apply(&frame);
            let log = state.log("c").unwrap();
            removed.push((log.messages.len(), log.removed.last().map(|r| r.signed)));
        }
        assert_eq!(
            removed,
            [
                (1, None),
                (0, Some(false)),
                (1, Some(false)),
                (0, Some(false)),
                (1, Some(false)),
                (0, Some(true)),
            ]
        );
        let log = state.log("c").unwrap();
        assert!(
            log.removed
                .iter()
                .all(|r| r.id == MSG && r.author == author_id)
        );
        assert_eq!(log.removed[1].by, None, "a purge names nobody");
    }

    /// R10-6: the microphone has filled the call's queue when an offer
    /// comes. The offer is lost, so the call is over, and says so.
    #[tokio::test]
    async fn an_offer_lost_to_a_full_queue_ends_the_call() {
        let options = server(|mut ws| async move {
            handshake(&mut ws, &me()).await;
            assert_eq!(hear(&mut ws).await["t"], "voice_join");
            park(ws).await;
        })
        .await;
        let (session, _) = connect(&options).await.unwrap();
        let mut call = Call::join(&session.handle(), "v").await.unwrap();
        // The call's task has not run since it began (one thread, nothing
        // awaited): what is sent now waits in its queue.
        for _ in 0..600 {
            call.send_voice(b"frame", 960);
        }
        let offer = Frame::VoiceOffer {
            sdp: "v=0\r\n".into(),
            screen: None,
        };
        assert!(call.signal(&offer));
        let closed = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match call.next().await {
                    Some(VoiceEvent::Closed(why)) => break why,
                    Some(_) => {}
                    None => panic!("the call ended without saying so"),
                }
            }
        })
        .await
        .expect("the call went on without the offer");
        assert_eq!(closed, "overrun");
    }

    /// R10-5: the server stops reading, so the call's task waits to hand
    /// on its answer to an offer; meanwhile the microphone fills the call's
    /// queue. Leaving must not wait for a place in it.
    #[tokio::test]
    async fn leaving_a_call_that_is_stuck_ends() {
        use str0m::change::SdpOffer;
        use str0m::media::{Direction, MediaKind};
        use str0m::{Candidate, Rtc};
        str0m::crypto::from_feature_flags().install_process_default();
        let mut options = server(|mut ws| async move {
            handshake(&mut ws, &me()).await;
            let join = hear(&mut ws).await;
            assert_eq!(join["t"], "voice_join");
            let mut rtc = Rtc::builder()
                .set_ice_lite(true)
                .set_rtp_mode(true)
                .clear_codecs()
                .enable_opus(true, false)
                .build(std::time::Instant::now());
            rtc.add_local_candidate(
                Candidate::host("127.0.0.1:50000".parse().unwrap(), "udp").unwrap(),
            );
            let offer = SdpOffer::from_sdp_string(join["sdp"].as_str().unwrap()).unwrap();
            let answer = rtc.sdp_api().accept_offer(offer).unwrap();
            let mut change = rtc.sdp_api();
            change.add_media(
                MediaKind::Audio,
                Direction::SendOnly,
                Some("ab".repeat(32)),
                None,
                None,
            );
            let (offer, _pending) = change.apply().unwrap();
            say(
                &mut ws,
                json!({"t": "voice_answer", "sdp": answer.to_sdp_string()}),
            )
            .await;
            say(
                &mut ws,
                json!({"t": "voice_offer", "sdp": offer.to_sdp_string()}),
            )
            .await;
            // Reads nothing more, for longer than the test takes.
            tokio::time::sleep(Duration::from_secs(60)).await;
            drop(ws);
        })
        .await;
        options.timeouts.idle = Duration::from_secs(60);
        options.timeouts.ping = Duration::from_secs(60);
        let (mut session, _) = connect(&options).await.unwrap();
        let handle = session.handle();
        let call = Call::join(&handle, "v").await.unwrap();
        let mut signalling = Vec::new();
        for _ in 0..2 {
            match next(&mut session).await {
                Event::Frame(frame) => signalling.push(frame),
                other => panic!("{other:?}"),
            }
        }
        assert!(call.signal(&signalling[0]));
        // Fill the connection to a server that reads nothing.
        let filler = handle.clone();
        tokio::spawn(async move {
            for n in 0..2000 {
                let request = Request::Send {
                    channel: "c".into(),
                    id: format!("msg{n:017}"),
                    ts: 0,
                    content: "x".repeat(64 * 1024),
                    meta: None,
                    sig: String::new(),
                };
                if filler.request(request).await.is_err() {
                    break;
                }
            }
        });
        tokio::time::sleep(Duration::from_millis(500)).await;
        // The offer is taken, and its answer waits for the connection.
        assert!(call.signal(&signalling[1]));
        tokio::time::sleep(Duration::from_millis(300)).await;
        for _ in 0..600 {
            call.send_voice(b"frame", 960);
        }
        let start = std::time::Instant::now();
        tokio::time::timeout(Duration::from_secs(10), call.leave())
            .await
            .expect("leaving hung");
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "{:?}",
            start.elapsed()
        );
    }

    /// R10-7: a signed ephemeral message, passed on again 15 s later
    /// with 10 s to be shown, is still fresh; but its time is up, and it
    /// is not taken twice.
    #[tokio::test]
    async fn an_ephemeral_message_passed_on_again_is_not_shown_again() {
        use schatter_core::ephemeral::{self, Seen};
        let key = me();
        let author = me();
        let now_ms = || {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64
        };
        let ts = now_ms() - 15_000;
        let id = "eph0000000000000001";
        let sig = author.sign(&schatter_proto::ephemeral_payload(
            key.id(),
            "c",
            id,
            ts,
            10,
            "",
            "hi",
        ));
        let eph = json!({"t": "eph", "e": {"id": id, "channel": "c", "author": author.id(),
            "ts": ts, "ttl": 10, "content": "hi", "sig": sig, "at": ts}});
        let options = saying(key, vec![eph.clone(), eph]).await;
        let (mut session, _) = connect(&options).await.unwrap();
        // The session passes it on once (main: `session::Seen`); what a
        // program keeps across sessions is `ephemeral::Seen`, and how long
        // it shows is counted from the signed time, not from arrival.
        let Event::Frame(Frame::Eph { e }) = next(&mut session).await else {
            panic!("not passed on")
        };
        let now = now_ms();
        assert!(
            ephemeral::until(&e, now) <= now,
            "shown again past its time"
        );
        let mut seen = Seen::new();
        assert!(seen.first(&e, now));
        assert!(!seen.first(&e, now), "the same message shown twice");
    }

    /// Verify 03, R10-9: the author edits twice; the server sends the
    /// second edit, then the first again.
    #[tokio::test]
    async fn an_older_edit_does_not_replace_a_newer_one() {
        let key = me();
        let author = me();
        let message = signed(&key, &author, 5, "original");
        let edit = |ts: i64, content: &str| {
            let sig = author.sign(&schatter_proto::edit_payload(
                key.id(),
                "c",
                MSG,
                ts,
                "",
                content,
            ));
            json!({"t": "edited", "channel": "c", "id": MSG, "content": content,
                   "edit": {"ts": ts, "sig": sig}})
        };
        let frames = vec![
            json!({"t": "history", "channel": "c", "more": false, "messages": [message]}),
            edit(20, "second"),
            // The first edit again, after the second.
            edit(10, "first"),
        ];
        let options = saying(key, frames).await;
        let (mut session, ready) = connect(&options).await.unwrap();
        let mut state = State::new(ready);
        for _ in 0..3 {
            let Event::Frame(frame) = next(&mut session).await else {
                panic!("not a frame")
            };
            state.apply(&frame);
        }
        let m = &state.log("c").unwrap().messages[0];
        assert_eq!(
            (m.content.as_str(), m.verified),
            ("second", true),
            "an older edit, replayed, replaced the newer one and shows as verified"
        );
    }
}

/// That a member is a bot is said with a plain yes. A server that writes
/// anything else there has marked nobody, and what it sent is read all the
/// same: a word in the wrong place must not cost the list of members.
#[tokio::test]
async fn only_a_plain_yes_marks_a_bot() {
    let options = server(move |mut ws| async move {
        let key = me();
        let hello = hear(&mut ws).await;
        let nonce = "ab".repeat(32);
        let proof = schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
        say(
            &mut ws,
            json!({"t": "challenge", "v": 1, "server": info(key.id()), "nonce": nonce,
                   "sig": key.sign(&proof)}),
        )
        .await;
        let auth = hear(&mut ws).await;
        let user = auth["user"].as_str().unwrap().to_owned();
        let mut first = ready(key.id(), &user);
        let said = [
            json!(true),
            json!(false),
            json!("true"),
            json!(1),
            json!(null),
            json!([true]),
            json!({"bot": true, "deep": [[[["x"]]]]}),
            json!(1.5),
        ];
        first["members"] = said
            .iter()
            .enumerate()
            .map(|(i, bot)| {
                json!({"id": format!("{i:02x}").repeat(32), "name": "X", "role": "member",
                       "online": true, "bot": bot})
            })
            .collect();
        say(&mut ws, first).await;
        // Said of the owner too: it is the server's word, and is read as said.
        say(
            &mut ws,
            json!({"t": "member", "member":
                   {"id": "cc".repeat(32), "name": "X", "role": "owner", "bot": true}}),
        )
        .await;
        say(
            &mut ws,
            json!({"t": "member", "member":
                   {"id": "cc".repeat(32), "name": "X", "role": "member", "bot": "yes"}}),
        )
        .await;
        park(ws).await;
    })
    .await;
    let (mut session, ready) = connect(&options).await.unwrap();
    let marked: Vec<bool> = ready.members.iter().map(|m| m.bot).collect();
    assert_eq!(
        marked,
        [true, false, false, false, false, false, false, false]
    );
    match next(&mut session).await {
        Event::Frame(Frame::Member { member }) => assert!(member.bot),
        other => panic!("{other:?}"),
    }
    match next(&mut session).await {
        Event::Frame(Frame::Member { member }) => assert!(!member.bot),
        other => panic!("{other:?}"),
    }
}

/// A message `author` signed in channel `c` with `meta`.
fn signed_with_meta(
    server: &Identity,
    author: &Identity,
    id: &str,
    meta: &str,
    text: &str,
) -> Value {
    let sig = author.sign(&schatter_proto::message_payload_v2(
        server.id(),
        "c",
        id,
        5,
        meta,
        text,
    ));
    json!({"seq": 1, "id": id, "channel": "c", "author": author.id(),
           "content": text, "meta": meta, "ts": 5, "at": 5, "sig": sig})
}

/// A panel is drawn only from a message its author signed, by a member
/// marked a bot now, and only whole: a server that hands over a panel by
/// someone else, one past its bounds, one of the wrong shape or one nested
/// as deep as it likes has the text drawn alone, and costs nothing more.
#[tokio::test]
async fn a_panel_is_a_bots_and_whole_or_not_at_all() {
    use schatter_core::State;
    use schatter_core::panel::{Block, Status};

    let key = me();
    let bot = me();
    let person = me();
    let good = json!({"ui": {"v": 1, "blocks": [
        {"k": "fields", "rows": [["Branch", "main"]]},
        {"k": "status", "state": "busy", "text": "Building"},
        {"k": "buttons", "items": [{"id": "stop", "label": "Stop", "tone": "danger"}]},
        {"k": "choice", "id": "t", "label": "Target",
         "options": [{"id": "a", "label": "A"}, {"id": "b", "label": "B"}]},
    ]}})
    .to_string();
    let status = json!({"k": "status", "state": "done", "text": "ok"});
    let mut deep = String::new();
    // Far deeper than any reader of JSON goes, inside what a message holds.
    for _ in 0..30_000 {
        deep.push('[');
    }
    let broken: Vec<String> = vec![
        // Past a bound.
        json!({"ui": {"v": 1, "blocks": vec![status.clone(); 7]}}).to_string(),
        json!({"ui": {"v": 1, "blocks": [{"k": "fields", "rows": vec![json!(["a", "b"]); 9]}]}})
            .to_string(),
        json!({"ui": {"v": 1, "blocks": [{"k": "status", "state": "done", "text": "x".repeat(121)}]}})
            .to_string(),
        json!({"ui": {"v": 1, "blocks": [{"k": "buttons", "items":
            (0..6).map(|n| json!({"id": format!("b{n}"), "label": "B"})).collect::<Vec<_>>()}]}})
        .to_string(),
        json!({"ui": {"v": 1, "blocks": [{"k": "buttons", "items":
            [{"id": "a", "label": "A"}, {"id": "a", "label": "B"}]}]}})
        .to_string(),
        // Of the wrong shape.
        json!({"ui": {"v": 2, "blocks": [status]}}).to_string(),
        json!({"ui": {"v": 1, "blocks": [status], "color": "red"}}).to_string(),
        json!({"ui": {"v": 1, "blocks": [status, {"k": "status", "state": "done"}]}}).to_string(),
        json!({"ui": {"v": 1, "blocks": [{"k": "status", "state": "done", "text": "<b>x</b>",
                                           "html": true}]}})
        .to_string(),
        json!({"ui": {"v": 1, "blocks": [status, 1]}}).to_string(),
        json!({"ui": "panel"}).to_string(),
        json!({"ui": {"v": 1, "blocks": [{"k": "progress", "at": 1}]}}).to_string(),
        // Nested as deep as a server likes, in the panel and around it.
        format!(r#"{{"ui":{deep}"#),
        format!(r#"{{"ui":{{"v":1,"blocks":[{deep}]}}}}"#),
        format!(r#"{{"x":{deep}"#),
    ];
    let mut messages = vec![
        // 0: as it should be. 1: by someone who is no bot.
        signed_with_meta(&key, &bot, "msg0000000000000000", &good, "Build"),
        signed_with_meta(&key, &person, "msg0000000000000001", &good, "Build"),
    ];
    // 2: the server's own signature in the bot's name.
    let mut forged = signed_with_meta(&key, &bot, "msg0000000000000002", &good, "Build");
    forged["sig"] = json!(key.sign(&schatter_proto::message_payload_v2(
        key.id(),
        "c",
        "msg0000000000000002",
        5,
        &good,
        "Build",
    )));
    messages.push(forged);
    // 3: signed, but with nothing to stand for whoever draws no panel.
    messages.push(signed_with_meta(
        &key,
        &bot,
        "msg0000000000000003",
        &good,
        " ",
    ));
    for (n, meta) in broken.iter().enumerate() {
        messages.push(signed_with_meta(
            &key,
            &bot,
            &format!("msg1{n:015}"),
            meta,
            "Build",
        ));
    }
    // An unknown kind beside a known one: left out, the rest drawn.
    let later =
        json!({"ui": {"v": 1, "blocks": [{"k": "later", "at": 1, "of": 2}, status]}}).to_string();
    messages.push(signed_with_meta(
        &key,
        &bot,
        "msg2000000000000000",
        &later,
        "Build",
    ));
    for (n, m) in messages.iter_mut().enumerate() {
        m["seq"] = json!(n + 1);
    }
    let frames: Vec<Value> = messages
        .iter()
        .map(|m| json!({"t": "message", "m": m}))
        .chain([json!({"t": "member", "member":
                {"id": bot.id(), "name": "Harbour", "role": "member"}})])
        .collect();
    let (bot_id, person_id) = (bot.id().to_owned(), person.id().to_owned());
    let options = server(move |mut ws| async move {
        let hello = hear(&mut ws).await;
        let nonce = "ab".repeat(32);
        let proof = schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
        say(
            &mut ws,
            json!({"t": "challenge", "v": 1, "server": info(key.id()), "nonce": nonce,
                   "sig": key.sign(&proof)}),
        )
        .await;
        let auth = hear(&mut ws).await;
        let user = auth["user"].as_str().unwrap().to_owned();
        let mut ready = ready(key.id(), &user);
        ready["channels"] = json!([{"id": "c", "name": "c", "kind": "text"}]);
        ready["members"] = json!([
            {"id": bot_id, "name": "Harbour", "role": "member", "bot": true},
            {"id": person_id, "name": "Mia", "role": "member"},
        ]);
        say(&mut ws, ready).await;
        for frame in frames {
            say(&mut ws, frame).await;
        }
        park(ws).await;
    })
    .await;
    let (mut session, ready) = connect(&options).await.unwrap();
    let mut state = State::new(ready);
    let count = messages.len();
    for _ in 0..count {
        match next(&mut session).await {
            Event::Frame(frame @ Frame::Message { .. }) => {
                state.apply(&frame);
            }
            other => panic!("{other:?}"),
        }
    }
    let log = &state.log("c").unwrap().messages;
    assert_eq!(log.len(), count);
    let panels: Vec<_> = log.iter().map(|m| state.panel(m)).collect();
    let drawn = panels[0].as_ref().expect("the bot's panel");
    assert_eq!(drawn.blocks.len(), 4);
    assert!(matches!(
        drawn.blocks[1],
        Block::Status {
            state: Status::Busy,
            ..
        }
    ));
    for (n, panel) in panels.iter().enumerate().skip(1).take(count - 2) {
        assert!(panel.is_none(), "message {n}: {panel:?}");
    }
    let last = panels[count - 1].as_ref().expect("the known block");
    assert_eq!(last.blocks.len(), 1);
    // Every text stands, whatever its panel.
    assert!(log.iter().all(|m| !m.content.is_empty()));

    // The mark goes: so does the panel, and the text stands.
    match next(&mut session).await {
        Event::Frame(frame @ Frame::Member { .. }) => {
            state.apply(&frame);
        }
        other => panic!("{other:?}"),
    }
    let first = &state.log("c").unwrap().messages[0];
    assert!(first.verified);
    assert_eq!(state.panel(first), None);
}

/// Who added a bot is a key, said of a bot, at a time a message could
/// name. What else a server writes there is no one, and costs nothing
/// else of what it sent. What a bot reads is a list of ids no longer
/// than a client keeps channels, about a key; each channel counted once.
#[tokio::test]
async fn who_added_a_bot_and_what_it_reads_are_held_to_what_they_can_be() {
    let by = "dd".repeat(32);
    let by_server = by.clone();
    let options = server(move |mut ws| async move {
        let by = by_server;
        let key = me();
        let hello = hear(&mut ws).await;
        let nonce = "ab".repeat(32);
        let proof = schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
        say(
            &mut ws,
            json!({"t": "challenge", "v": 1, "server": info(key.id()), "nonce": nonce,
                   "sig": key.sign(&proof)}),
        )
        .await;
        let auth = hear(&mut ws).await;
        let user = auth["user"].as_str().unwrap().to_owned();
        let mut first = ready(key.id(), &user);
        let said = [
            (json!(true), json!(by), json!(1_700_000_000_000i64)),
            // Not a bot: nothing is said of who added it.
            (json!(false), json!(by), json!(1_700_000_000_000i64)),
            (json!(true), json!("someone"), json!(-1)),
            (json!(true), json!({"id": by}), json!(i64::MAX)),
            (
                json!(true),
                json!(by.to_uppercase()),
                json!("1700000000000"),
            ),
            (json!(true), json!(null), json!(1.5)),
        ];
        first["members"] = said
            .iter()
            .enumerate()
            .map(|(i, (bot, by, at))| {
                json!({"id": format!("{i:02x}").repeat(32), "name": "X", "role": "member",
                       "bot": bot, "bot_by": by, "bot_at": at})
            })
            .collect();
        say(&mut ws, first).await;
        // Answers about what a bot reads: too many, about no key, and one
        // that names a channel twice.
        let many: Vec<String> = (0..2001).map(|i| format!("c{i}")).collect();
        say(
            &mut ws,
            json!({"t": "bot_reads", "user": "aa".repeat(32), "channels": many}),
        )
        .await;
        say(
            &mut ws,
            json!({"t": "bot_reads", "user": "harbour", "channels": []}),
        )
        .await;
        say(
            &mut ws,
            json!({"t": "bot_reads", "user": "aa".repeat(32), "channels": ["c".repeat(300)]}),
        )
        .await;
        say(
            &mut ws,
            json!({"t": "bot_reads", "user": "aa".repeat(32), "channels": ["c1", "c2", "c1"]}),
        )
        .await;
        park(ws).await;
    })
    .await;
    let (mut session, ready) = connect(&options).await.unwrap();
    let told: Vec<(Option<String>, Option<i64>)> = ready
        .members
        .iter()
        .map(|m| (m.bot_by.clone(), m.bot_at))
        .collect();
    assert_eq!(
        told,
        [
            (Some(by.clone()), Some(1_700_000_000_000)),
            (None, None),
            (None, None),
            (None, None),
            (None, None),
            (None, None),
        ]
    );
    for _ in 0..3 {
        assert!(matches!(next(&mut session).await, Event::Unreadable(_)));
    }
    match next(&mut session).await {
        Event::Frame(Frame::BotReads { channels, .. }) => assert_eq!(channels, ["c1", "c2"]),
        other => panic!("{other:?}"),
    }
}

/// The clock as a press is signed by.
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

/// A press frame as a server hands it to a bot: `signer` signs what is
/// named in `signed` (channel, message, button, id, ts), and the frame
/// names `named`.
fn press_frame(
    server: &str,
    from: &str,
    signer: &Identity,
    signed: (&str, &str, &str, &str, i64),
    named: (&str, &str, &str, &str, i64),
) -> Value {
    let (c, m, b, i, ts) = signed;
    let sig = signer.sign(&schatter_proto::press_payload(server, c, m, b, i, ts));
    let (c, m, b, i, ts) = named;
    json!({"t": "press", "channel": c, "msg": m, "button": b, "id": i, "ts": ts,
           "from": from, "sig": sig})
}

/// The handshake, as `key`, for the known `user`, with a ready of the
/// channel `c` and these members.
async fn handshake_with(ws: &mut Ws, key: &Identity, members: Value) {
    let hello = hear(ws).await;
    let nonce = "ab".repeat(32);
    let proof = schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
    say(
        ws,
        json!({"t": "challenge", "v": 1, "server": info(key.id()), "nonce": nonce,
               "sig": key.sign(&proof)}),
    )
    .await;
    let auth = hear(ws).await;
    let user = auth["user"].as_str().unwrap().to_owned();
    let mut ready = ready(key.id(), &user);
    ready["me"]["bot"] = json!(true);
    ready["channels"] = json!([{"id": "c", "name": "c", "kind": "text"}]);
    ready["members"] = members;
    say(ws, ready).await;
}

/// A server cannot press in anyone's name, nor turn one press into
/// another, nor hand in an old one or the same one twice; and what the
/// session passes on is still asked whether it is for this bot's message
/// and a button its panel holds.
#[tokio::test]
async fn a_press_is_whoever_signed_it_for_what_they_signed_of_now_and_once() {
    use schatter_core::State;
    use schatter_core::press::Pressed;

    let key = me();
    let bot = Identity::generate("Harbour").unwrap();
    let other = Identity::generate("Lighthouse").unwrap();
    let mia = Identity::generate("Mia").unwrap();
    let panel = json!({"ui": {"v": 1, "blocks": [
        {"k": "buttons", "items": [{"id": "again", "label": "Again"},
                                   {"id": "stop", "label": "Stop", "tone": "danger"}]},
        {"k": "choice", "id": "size", "label": "Size",
         "options": [{"id": "small", "label": "Small"}, {"id": "large", "label": "Large"}]},
    ]}})
    .to_string();
    let mine = "msg0000000000000001";
    let theirs = "msg0000000000000002";
    let mut own = signed_with_meta(&key, &bot, mine, &panel, "Build");
    own["seq"] = json!(1);
    let mut others = signed_with_meta(&key, &other, theirs, &panel, "Build");
    others["seq"] = json!(2);
    let members = json!([
        {"id": bot.id(), "name": "Harbour", "role": "member", "bot": true},
        {"id": other.id(), "name": "Lighthouse", "role": "member", "bot": true},
        {"id": mia.id(), "name": "Mia", "role": "member"},
    ]);
    let (server_id, mia_id) = (key.id().to_owned(), mia.id().to_owned());
    let (asked_tx, asked_rx) = tokio::sync::oneshot::channel::<Value>();
    let options = server(move |mut ws| async move {
        handshake_with(&mut ws, &key, members).await;
        let sid = key.id().to_owned();
        let m = mia.id().to_owned();
        let now = now_ms();
        say(&mut ws, json!({"t": "message", "m": own})).await;
        say(&mut ws, json!({"t": "message", "m": others})).await;
        fn ok<'a>(b: &'a str, i: &'a str, ts: i64) -> (&'a str, &'a str, &'a str, &'a str, i64) {
            ("c", "msg0000000000000001", b, i, ts)
        }
        let frames = vec![
            // 1: signed by the server in Mia's name.
            press_frame(
                &sid,
                &m,
                &key,
                ok("stop", "prs0000000000000001", now),
                ok("stop", "prs0000000000000001", now),
            ),
            // 2: Mia's, for another button than the frame names.
            press_frame(
                &sid,
                &m,
                &mia,
                ok("stop", "prs0000000000000002", now),
                ok("again", "prs0000000000000002", now),
            ),
            // 3: Mia's, for another message.
            press_frame(
                &sid,
                &m,
                &mia,
                ok("stop", "prs0000000000000003", now),
                ("c", theirs, "stop", "prs0000000000000003", now),
            ),
            // 4: Mia's, for another server.
            press_frame(
                "other",
                &m,
                &mia,
                ok("stop", "prs0000000000000004", now),
                ok("stop", "prs0000000000000004", now),
            ),
            // 5: Mia's, with an id and a button no presser may name.
            press_frame(
                &sid,
                &m,
                &mia,
                ok("stop", "short", now),
                ok("stop", "short", now),
            ),
            press_frame(
                &sid,
                &m,
                &mia,
                ok("Stop", "prs0000000000000005", now),
                ok("Stop", "prs0000000000000005", now),
            ),
            // 6: Mia's, but of another time.
            press_frame(
                &sid,
                &m,
                &mia,
                ok("stop", "prs0000000000000006", now - 11 * 60_000),
                ok("stop", "prs0000000000000006", now - 11 * 60_000),
            ),
            press_frame(
                &sid,
                &m,
                &mia,
                ok("stop", "prs0000000000000007", now + 11 * 60_000),
                ok("stop", "prs0000000000000007", now + 11 * 60_000),
            ),
            // 7: as it should be, then the same again.
            press_frame(
                &sid,
                &m,
                &mia,
                ok("stop", "prs0000000000000008", now),
                ok("stop", "prs0000000000000008", now),
            ),
            press_frame(
                &sid,
                &m,
                &mia,
                ok("stop", "prs0000000000000008", now),
                ok("stop", "prs0000000000000008", now),
            ),
            // 8: signed and of now, but for another bot's message, for the
            // choice itself, for a message not here, and an option.
            press_frame(
                &sid,
                &m,
                &mia,
                ("c", theirs, "stop", "prs0000000000000009", now),
                ("c", theirs, "stop", "prs0000000000000009", now),
            ),
            press_frame(
                &sid,
                &m,
                &mia,
                ok("size", "prs0000000000000010", now),
                ok("size", "prs0000000000000010", now),
            ),
            press_frame(
                &sid,
                &m,
                &mia,
                (
                    "c",
                    "msg0000000000000099",
                    "stop",
                    "prs0000000000000011",
                    now,
                ),
                (
                    "c",
                    "msg0000000000000099",
                    "stop",
                    "prs0000000000000011",
                    now,
                ),
            ),
            press_frame(
                &sid,
                &m,
                &mia,
                ok("large", "prs0000000000000012", now),
                ok("large", "prs0000000000000012", now),
            ),
        ];
        for frame in frames {
            say(&mut ws, frame).await;
        }
        // What this side pressed, and answers to it that cannot be.
        let asked = hear(&mut ws).await;
        let id = asked["id"].as_str().unwrap_or_default().to_owned();
        let _ = asked_tx.send(asked);
        say(&mut ws, json!({"t": "press_sent", "id": id, "to": -1})).await;
        say(&mut ws, json!({"t": "press_sent", "id": id, "to": "all"})).await;
        say(&mut ws, json!({"t": "press_sent", "id": id, "to": 1})).await;
        park(ws).await;
    })
    .await;
    let (mut session, ready) = Session::connect(&bot, &options).await.unwrap();
    let mut state = State::new(ready);
    for _ in 0..2 {
        let event = next(&mut session).await;
        let Event::Frame(frame) = event else {
            panic!("{event:?}")
        };
        state.apply(&frame);
    }
    let forged = || Event::Forged {
        what: "press",
        user: mia_id.clone(),
    };
    for n in 0..6 {
        assert_eq!(next(&mut session).await, forged(), "{n}");
    }
    for n in 0..2 {
        match next(&mut session).await {
            Event::Unreadable(why) => assert!(why.contains("another time"), "{n}: {why}"),
            other => panic!("{n}: {other:?}"),
        }
    }
    let pressed = |event: Event, state: &State| match event {
        Event::Frame(Frame::Press {
            channel,
            msg,
            button,
            from,
            ..
        }) => {
            assert_eq!(from, mia_id);
            state.press(&channel, &msg, &button)
        }
        other => panic!("{other:?}"),
    };
    match pressed(next(&mut session).await, &state) {
        Some(Pressed::Button(b)) => assert_eq!(b.id, "stop"),
        other => panic!("{other:?}"),
    }
    match next(&mut session).await {
        Event::Unreadable(why) => assert!(why.contains("second time"), "{why}"),
        other => panic!("{other:?}"),
    }
    for n in 0..3 {
        assert_eq!(pressed(next(&mut session).await, &state), None, "{n}");
    }
    match pressed(next(&mut session).await, &state) {
        Some(Pressed::Option { choice, option }) => {
            assert_eq!((choice.as_str(), option.id.as_str()), ("size", "large"))
        }
        other => panic!("{other:?}"),
    }

    // Pressing: what no server takes is not sent, and what is sent is
    // signed for exactly what it names.
    assert!(session.press("c", "short", "stop").await.is_err());
    assert!(session.press("c", mine, "Stop").await.is_err());
    assert!(session.press("c\nx", mine, "stop").await.is_err());
    let id = session.press("c", theirs, "small").await.unwrap();
    let asked = asked_rx.await.unwrap();
    assert_eq!(asked["t"], "press");
    assert_eq!(asked["id"], id.as_str());
    let payload = schatter_proto::press_payload(
        &server_id,
        "c",
        theirs,
        "small",
        &id,
        asked["ts"].as_i64().unwrap(),
    );
    assert!(schatter_proto::verify(
        bot.id(),
        &payload,
        asked["sig"].as_str().unwrap()
    ));
    for _ in 0..2 {
        match next(&mut session).await {
            Event::Unreadable(_) => {}
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(
        next(&mut session).await,
        Event::Frame(Frame::PressSent { id, to: 1 })
    );
}

/// A flood of presses, the same one again and again or each signed by
/// nobody, is taken one by one and passed on once; nothing it leaves
/// behind grows past its bound.
#[tokio::test]
async fn a_flood_of_presses_is_passed_on_once_and_holds_nothing_back() {
    use schatter_core::press::Seen;
    let key = me();
    let bot = Identity::generate("Harbour").unwrap();
    let mia = Identity::generate("Mia").unwrap();
    let members = json!([{"id": bot.id(), "name": "Harbour", "role": "member", "bot": true}]);
    let mia_id = mia.id().to_owned();
    const AGAIN: usize = 500;
    const DISTINCT: usize = Seen::MOST + 100;
    let options = server(move |mut ws| async move {
        handshake_with(&mut ws, &key, members).await;
        let sid = key.id().to_owned();
        let now = now_ms();
        let one = |i: &str| {
            let at = ("c", "msg0000000000000001", "stop", i, now);
            press_frame(&sid, mia.id(), &mia, at, at)
        };
        let first = one("prs0000000000000000");
        for _ in 0..=AGAIN {
            say(&mut ws, first.clone()).await;
        }
        // More different presses than are remembered: what is remembered
        // stays within its bound, and the oldest go first.
        for n in 1..=DISTINCT {
            say(&mut ws, one(&format!("prs{n:016}"))).await;
        }
        park(ws).await;
    })
    .await;
    let (mut session, _) = Session::connect(&bot, &options).await.unwrap();
    assert!(matches!(
        next(&mut session).await,
        Event::Frame(Frame::Press { .. })
    ));
    for _ in 0..AGAIN {
        match next(&mut session).await {
            Event::Unreadable(why) => assert!(why.contains("second time")),
            other => panic!("{other:?}"),
        }
    }
    for n in 1..=DISTINCT {
        match next(&mut session).await {
            Event::Frame(Frame::Press { from, id, .. }) => {
                assert_eq!(from, mia_id);
                assert_eq!(id, format!("prs{n:016}"));
            }
            other => panic!("{n}: {other:?}"),
        }
    }
    // And the session is still there.
    assert!(
        session
            .press("c", "msg0000000000000001", "stop")
            .await
            .is_ok()
    );
}

/// A progress (§14.1) of absurd numbers is no panel; one that is sound but
/// starts in the future, or far in the past, is held between `at` and
/// `of` and never runs backwards, overflows or asks for ticks without end.
#[tokio::test]
async fn progress_with_absurd_numbers_draws_no_panel_and_never_runs_back() {
    use schatter_core::State;
    use schatter_core::panel::{Block, Progress};

    let key = me();
    let bot = me();
    let progress = |p: Value| {
        json!({"ui": {"v": 1, "blocks": [{"k": "status", "state": "busy", "text": "Playing"}, p]}})
            .to_string()
    };
    let absurd = [
        r#"{"k":"progress","at":2,"of":1}"#.to_owned(),
        r#"{"k":"progress","at":0,"of":0}"#.to_owned(),
        r#"{"k":"progress","at":0,"of":86401}"#.to_owned(),
        r#"{"k":"progress","at":0,"of":18446744073709551615}"#.to_owned(),
        r#"{"k":"progress","at":0,"of":184467440737095516150000}"#.to_owned(),
        r#"{"k":"progress","at":-5,"of":10}"#.to_owned(),
        r#"{"k":"progress","at":1e3,"of":2e3}"#.to_owned(),
        r#"{"k":"progress","at":0,"of":10,"since":-1}"#.to_owned(),
        r#"{"k":"progress","at":0,"of":10,"since":9223372036854775807}"#.to_owned(),
        r#"{"k":"progress","at":0,"of":10,"since":1e400}"#.to_owned(),
        r#"{"k":"progress","at":0,"of":10,"since":"soon"}"#.to_owned(),
        r#"{"k":"progress","at":0,"of":10,"rate":1000}"#.to_owned(),
    ];
    let mut messages: Vec<Value> = absurd
        .iter()
        .enumerate()
        .map(|(n, p)| {
            let meta = format!(
                r#"{{"ui":{{"v":1,"blocks":[{{"k":"status","state":"busy","text":"Playing"}},{p}]}}}}"#
            );
            signed_with_meta(&key, &bot, &format!("msg3{n:015}"), &meta, "Low Tide")
        })
        .collect();
    // Sound, but counted from a time far ahead, and from the beginning.
    let ahead = schatter_proto::MAX_TIME_MS;
    for (n, since) in [ahead, 0].into_iter().enumerate() {
        let meta = progress(json!({"k": "progress", "at": 7, "of": 10, "since": since}));
        messages.push(signed_with_meta(
            &key,
            &bot,
            &format!("msg4{n:015}"),
            &meta,
            "Low Tide",
        ));
    }
    for (n, m) in messages.iter_mut().enumerate() {
        m["seq"] = json!(n + 1);
    }
    let frames: Vec<Value> = messages
        .iter()
        .map(|m| json!({"t": "message", "m": m}))
        .collect();
    let bot_id = bot.id().to_owned();
    let options = server(move |mut ws| async move {
        let hello = hear(&mut ws).await;
        let nonce = "ab".repeat(32);
        let proof = schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
        say(
            &mut ws,
            json!({"t": "challenge", "v": 1, "server": info(key.id()), "nonce": nonce,
                   "sig": key.sign(&proof)}),
        )
        .await;
        let auth = hear(&mut ws).await;
        let user = auth["user"].as_str().unwrap().to_owned();
        let mut ready = ready(key.id(), &user);
        ready["channels"] = json!([{"id": "c", "name": "c", "kind": "text"}]);
        ready["members"] = json!([{"id": bot_id, "name": "Tuner", "role": "member", "bot": true}]);
        say(&mut ws, ready).await;
        for frame in frames {
            say(&mut ws, frame).await;
        }
        park(ws).await;
    })
    .await;
    let (mut session, ready) = connect(&options).await.unwrap();
    let mut state = State::new(ready);
    for _ in 0..messages.len() {
        match next(&mut session).await {
            Event::Frame(frame @ Frame::Message { .. }) => {
                state.apply(&frame);
            }
            other => panic!("{other:?}"),
        }
    }
    let log = &state.log("c").unwrap().messages;
    for m in log.iter().take(absurd.len()) {
        assert!(m.verified);
        assert_eq!(state.panel(m), None, "{:?}", m.meta);
    }
    let held = |m| -> Progress {
        let panel = state.panel(m).expect("a sound progress");
        match panel.blocks[1] {
            Block::Progress(p) => p,
            ref other => panic!("{other:?}"),
        }
    };
    let future = held(&log[absurd.len()]);
    let past = held(&log[absurd.len() + 1]);
    for now in [i64::MIN, -1, 0, 1_765_000_000_000, ahead - 1, ahead] {
        // From a time to come: it stands at `at`, never less.
        assert_eq!(future.at_time(now), 7);
        assert!(past.at_time(now) >= 7 && past.at_time(now) <= 10);
    }
    // Past every time there is, both are at their end, and nothing overflows.
    assert_eq!(future.at_time(i64::MAX), 10);
    assert_eq!(past.at_time(i64::MAX), 10);
    assert_eq!(past.at_time(1_765_000_000_000), 10);
    assert!(!past.moving(1_765_000_000_000));
    // From a date a server made up, far ahead: no clock waits for it.
    assert!(!future.moving(1_765_000_000_000));
    assert!(future.moving(ahead - 1_000));
}

/// What is kept (§14.2) is taken only as far as it can be: a list longer
/// than a channel keeps is not taken at all, and of one that fits, only the
/// messages of that channel, signed by a member marked a bot now, with a
/// panel, one per bot. A person's message named as kept is left out. A
/// conversation or a channel not known keeps nothing.
#[tokio::test]
async fn a_server_cannot_keep_a_persons_words_or_keep_without_end() {
    use schatter_core::State;

    let key = me();
    let bot = me();
    let other_bot = me();
    let person = me();
    let panel =
        json!({"ui": {"v": 1, "blocks": [{"k": "status", "state": "busy", "text": "Playing"}]}})
            .to_string();
    let good = signed_with_meta(&key, &bot, "keep00000000000000a", &panel, "Low Tide");
    let second = signed_with_meta(&key, &bot, "keep00000000000000b", &panel, "Paper Boats");
    let theirs = signed_with_meta(&key, &other_bot, "keep00000000000000c", &panel, "Film");
    let persons = signed_with_meta(&key, &person, "keep00000000000000d", &panel, "Mine");
    let plain = signed_with_meta(&key, &bot, "keep00000000000000e", "{}", "No panel");
    let mut forged = good.clone();
    forged["id"] = json!("keep00000000000000f");
    let mut elsewhere = good.clone();
    elsewhere["channel"] = json!("v");
    // As many as fit in a frame a session takes.
    let many: Vec<Value> = (0..20_000).map(|_| good.clone()).collect();
    let unpanelled = |id: &str, author: &Identity| {
        let edit = author.sign(&schatter_proto::edit_payload(
            key.id(),
            "c",
            id,
            6,
            "{}",
            "Over",
        ));
        json!({"t": "edited", "channel": "c", "id": id, "content": "Over", "meta": "{}",
               "edit": {"ts": 6, "sig": edit}})
    };
    let frames = vec![
        // 1: twenty thousand. 2: four, one more than a channel keeps.
        json!({"t": "kept", "channel": "c", "messages": many}),
        json!({"t": "kept", "channel": "c", "messages": [good, second, theirs, persons]}),
        // 3: a person's words, and a bot's the server signed itself.
        json!({"t": "kept", "channel": "c", "messages": [persons, forged, theirs]}),
        // 4: a message of another channel, and one without a panel.
        json!({"t": "kept", "channel": "c", "messages": [elsewhere, plain, good]}),
        // 5: two of one bot.
        json!({"t": "kept", "channel": "c", "messages": [good, second, theirs]}),
        // 6: a conversation, and a channel there is not.
        json!({"t": "kept", "channel": "d", "messages": [theirs]}),
        json!({"t": "kept", "channel": "nowhere", "messages": [theirs]}),
        // 7: an edit by its bot takes the panel away; 8: the other bot's
        // mark goes.
        unpanelled("keep00000000000000a", &bot),
        json!({"t": "member", "member": {"id": other_bot.id(), "name": "Projector",
                                         "role": "member"}}),
    ];
    let (bot_id, other_id, person_id) = (
        bot.id().to_owned(),
        other_bot.id().to_owned(),
        person.id().to_owned(),
    );
    let me_id = me().id().to_owned();
    let options = server(move |mut ws| async move {
        let hello = hear(&mut ws).await;
        let nonce = "ab".repeat(32);
        let proof = schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
        say(
            &mut ws,
            json!({"t": "challenge", "v": 1, "server": info(key.id()), "nonce": nonce,
                   "sig": key.sign(&proof)}),
        )
        .await;
        let auth = hear(&mut ws).await;
        let user = auth["user"].as_str().unwrap().to_owned();
        let mut ready = ready(key.id(), &user);
        ready["channels"] = json!([{"id": "c", "name": "c", "kind": "text"},
                                   {"id": "v", "name": "v", "kind": "voice"}]);
        ready["members"] = json!([
            {"id": bot_id, "name": "Tuner", "role": "member", "bot": true},
            {"id": other_id, "name": "Projector", "role": "member", "bot": true},
            {"id": person_id, "name": "Mia", "role": "member"},
        ]);
        ready["dms"] = json!([{"channel": "d", "peer": me_id}]);
        say(&mut ws, ready).await;
        for frame in frames {
            say(&mut ws, frame).await;
        }
        park(ws).await;
    })
    .await;
    let (mut session, ready) = connect(&options).await.unwrap();
    let mut state = State::new(ready);
    // Twenty thousand: not a list a channel keeps; not even looked at.
    match next(&mut session).await {
        Event::Unreadable(why) => assert!(why.contains("kept"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(matches!(next(&mut session).await, Event::Unreadable(_)));
    let mut apply = async |state: &mut State| match next(&mut session).await {
        Event::Frame(frame) => {
            state.apply(&frame);
        }
        other => panic!("{other:?}"),
    };
    let ids = |state: &State, channel: &str| -> Vec<String> {
        state
            .kept(channel)
            .iter()
            .map(|(m, _)| m.id.clone())
            .collect()
    };
    apply(&mut state).await;
    assert_eq!(ids(&state, "c"), ["keep00000000000000c"]);
    apply(&mut state).await;
    assert_eq!(ids(&state, "c"), ["keep00000000000000a"]);
    apply(&mut state).await;
    assert_eq!(
        ids(&state, "c"),
        ["keep00000000000000a", "keep00000000000000c"]
    );
    apply(&mut state).await;
    apply(&mut state).await;
    assert!(ids(&state, "d").is_empty(), "a conversation keeps nothing");
    assert!(ids(&state, "nowhere").is_empty());
    apply(&mut state).await;
    assert_eq!(ids(&state, "c"), ["keep00000000000000c"]);
    apply(&mut state).await;
    assert!(ids(&state, "c").is_empty());
}

/// A list of commands as `bot` signs it for `server` at `ts`.
fn declared(server: &str, bot: &Identity, ts: i64, commands: &str) -> Value {
    let sig = bot.sign(&schatter_proto::commands_payload(server, ts, commands));
    json!({"bot": bot.id(), "ts": ts, "commands": commands, "sig": sig})
}

/// Lists of commands are each bot's own and lists as §15 has them: a
/// server that forges one, signs one for another server, lists a bot
/// twice, hands over one past its bounds or nested without end, or lists
/// bots without end, has none of that passed on.
#[tokio::test]
async fn lists_of_commands_a_server_makes_up_are_not_offered() {
    use schatter_core::command::Kind;

    let key = me();
    let bot = me();
    let other = me();
    let list = json!({"v": 1, "list": [
        {"name": "deploy", "desc": "Deploy a branch", "args": [
            {"name": "target", "kind": "choice", "need": true, "options": [
                {"id": "staging", "label": "Staging"}, {"id": "live", "label": "Live"}]},
            {"name": "who", "kind": "member"}]},
    ]})
    .to_string();
    let too_many = json!({"v": 1, "list": (0..21)
        .map(|i| json!({"name": format!("c{i}"), "desc": "D"})).collect::<Vec<_>>()})
    .to_string();
    let deep = format!(r#"{{"v":1,"list":[{}]}}"#, "[".repeat(30_000));
    let huge = format!(
        r#"{{"v":1,"list":[{{"name":"a","desc":"D"}}]{}}}"#,
        " ".repeat(70_000)
    );
    let server = key.id().to_owned();
    let honest = declared(&server, &bot, 5, &list);
    let mut forged = honest.clone();
    forged["bot"] = json!(other.id());
    let elsewhere = declared(&"ef".repeat(32), &other, 5, &list);
    let frames = vec![
        json!({"t": "bot_commands", "channel": "c", "more": false, "bots": [
            honest,
            forged,
            elsewhere,
            declared(&server, &other, 5, &too_many),
            declared(&server, &other, 5, &deep),
            declared(&server, &other, 5, &huge),
            declared(&server, &other, 5, "{\"v\":1,\n\"list\":[]}"),
            declared(&server, &bot, 6, &list),
        ]}),
        // Bots without end.
        json!({"t": "bot_commands", "channel": "c", "more": true,
               "bots": vec![declared(&server, &bot, 5, &list); 65]}),
        json!({"t": "commands_ok", "ts": 5}),
    ];
    let (mut session, _) = connect(&saying(key, frames).await).await.unwrap();
    match next(&mut session).await {
        Event::Frame(Frame::BotCommands { channel, bots, .. }) => {
            assert_eq!(channel, "c");
            assert_eq!(bots.len(), 1, "{bots:?}");
            assert_eq!(bots[0].bot, bot.id());
            assert_eq!(bots[0].ts, 5);
            let deploy = &bots[0].list[0];
            assert_eq!(deploy.name, "deploy");
            assert!(matches!(&deploy.args[0].kind, Kind::Choice(o) if o.len() == 2));
            assert!(deploy.args[0].need);
            assert_eq!(deploy.args[1].kind, Kind::Member);
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(next(&mut session).await, Event::Unreadable(_)));
    assert_eq!(
        next(&mut session).await,
        Event::Frame(Frame::CommandsOk { ts: 5 })
    );
}

/// A command is drawn as one only from a message its runner signed, never
/// edited, of a `cmd` in its form that names a bot marked now; and a bot
/// takes it only when it is meant for it and fits what it declared.
#[tokio::test]
async fn command_messages_that_do_not_fit_are_their_text_alone() {
    use schatter_core::State;
    use schatter_core::command::{Command, Kind, Run};
    use schatter_core::panel::Choosable;

    let key = me();
    let bot = me();
    let person = me();
    let cmd = |bot: &str, name: &str, args: Value| {
        json!({"cmd": {"bot": bot, "name": name, "args": args}}).to_string()
    };
    let b = bot.id().to_owned();
    let p = person.id().to_owned();
    let metas: Vec<String> = vec![
        // 0: fits.
        cmd(&b, "deploy", json!({"target": "live", "who": p})),
        // 1: for a member who is no bot.
        cmd(&p, "deploy", json!({"target": "live"})),
        // 2: a command the bot did not declare.
        cmd(&b, "launch", json!({})),
        // 3: a needed one missing.
        cmd(&b, "deploy", json!({})),
        // 4: of the wrong kind, and an option that is none.
        cmd(&b, "deploy", json!({"target": 1})),
        // 5:
        cmd(&b, "deploy", json!({"target": "moon"})),
        // 6: more than the command, beside it.
        json!({"cmd": {"bot": b, "name": "deploy", "args": {"target": "live"}}, "at": [p]})
            .to_string(),
        // 7: nested, and of no form.
        cmd(&b, "deploy", json!({"target": [[[["live"]]]]})),
        // 8:
        json!({"cmd": "deploy"}).to_string(),
        // 9: a number no reader holds exactly.
        cmd(&b, "deploy", json!({"target": "live", "n": 1e300})),
    ];
    let mut messages: Vec<Value> = metas
        .iter()
        .enumerate()
        .map(|(n, meta)| {
            signed_with_meta(&key, &person, &format!("msg3{n:015}"), meta, "/deploy live")
        })
        .collect();
    // 10: not signed by whom it names.
    let mut forged = signed_with_meta(&key, &bot, "msg4000000000000000", &metas[0], "/x");
    forged["author"] = json!(p);
    messages.push(forged);
    // 11: edited, which a command cannot be.
    let mut edited = signed_with_meta(&key, &person, "msg4000000000000001", &metas[0], "/x");
    let edit = person.sign(&schatter_proto::edit_payload(
        key.id(),
        "c",
        "msg4000000000000001",
        6,
        &metas[0],
        "/x",
    ));
    edited["edit"] = json!({"ts": 6, "sig": edit});
    messages.push(edited);
    for (n, m) in messages.iter_mut().enumerate() {
        m["seq"] = json!(n + 1);
    }
    let count = messages.len();
    let frames: Vec<Value> = messages
        .iter()
        .map(|m| json!({"t": "message", "m": m}))
        .chain([json!({"t": "member", "member":
                {"id": b, "name": "Harbour", "role": "member"}})])
        .collect();
    let (bot_id, person_id) = (b.clone(), p.clone());
    let options = server(move |mut ws| async move {
        let hello = hear(&mut ws).await;
        let nonce = "ab".repeat(32);
        let proof = schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
        say(
            &mut ws,
            json!({"t": "challenge", "v": 1, "server": info(key.id()), "nonce": nonce,
                   "sig": key.sign(&proof)}),
        )
        .await;
        let auth = hear(&mut ws).await;
        let user = auth["user"].as_str().unwrap().to_owned();
        let mut ready = ready(key.id(), &user);
        ready["channels"] = json!([{"id": "c", "name": "c", "kind": "text"}]);
        ready["members"] = json!([
            {"id": bot_id, "name": "Harbour", "role": "member", "bot": true},
            {"id": person_id, "name": "Mia", "role": "member"},
        ]);
        say(&mut ws, ready).await;
        for frame in frames {
            say(&mut ws, frame).await;
        }
        park(ws).await;
    })
    .await;
    let (mut session, ready) = connect(&options).await.unwrap();
    let mut state = State::new(ready);
    for _ in 0..count {
        match next(&mut session).await {
            Event::Frame(frame @ Frame::Message { .. }) => {
                state.apply(&frame);
            }
            other => panic!("{other:?}"),
        }
    }
    let log = &state.log("c").unwrap().messages;
    assert_eq!(log.len(), count);
    let declared = vec![
        Command::new("deploy", "Deploy a branch")
            .arg(
                "target",
                Kind::Choice(vec![
                    Choosable {
                        id: "staging".into(),
                        label: "Staging".into(),
                    },
                    Choosable {
                        id: "live".into(),
                        label: "Live".into(),
                    },
                ]),
                true,
            )
            .arg("who", Kind::Member, false),
    ];
    // Drawn as a command: what is signed, in its form, for a bot marked
    // now (2 to 5 are in their form: whether they fit is the bot's to say).
    let drawn: Vec<bool> = log.iter().map(|m| state.command(m).is_some()).collect();
    assert_eq!(
        drawn,
        [
            true, false, true, true, true, true, false, false, false, false, false, false
        ]
    );
    // Taken by the bot: only what fits its list and is meant for it.
    let taken: Vec<bool> = log
        .iter()
        .map(|m| Run::of(m, &b, &declared).is_some())
        .collect();
    assert_eq!(
        taken,
        [
            true, false, false, false, false, false, false, false, false, false, false, false
        ]
    );
    let run = Run::of(&log[0], &b, &declared).unwrap();
    assert_eq!(run.choice("target"), Some("live"));
    assert_eq!(run.member("who"), Some(p.as_str()));
    // Not meant for another bot.
    assert!(Run::of(&log[0], &p, &declared).is_none());
    // The mark goes: no command is drawn any more, and the text stands.
    match next(&mut session).await {
        Event::Frame(frame @ Frame::Member { .. }) => {
            state.apply(&frame);
        }
        other => panic!("{other:?}"),
    }
    let log = &state.log("c").unwrap().messages;
    assert!(log.iter().all(|m| state.command(m).is_none()));
    assert!(log.iter().all(|m| !m.content.is_empty()));
}

/// A server asked for a piece of a file sends other bytes than asked for:
/// another piece, more, less, a whole file, a range it does not name, or
/// nothing that ends. None of it is taken as the piece.
#[tokio::test]
async fn a_server_that_sends_another_piece_is_not_believed() {
    use schatter_core::http::{self, Limits};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let answers: Vec<&'static [u8]> = vec![
        b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 4-7/100\r\nContent-Length: 4\r\n\r\nabcd",
        b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 10-14/100\r\nContent-Length: 5\r\n\r\nabcde",
        b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 10-13/100\r\nContent-Length: 3\r\n\r\nabc",
        b"HTTP/1.1 206 Partial Content\r\nContent-Length: 4\r\n\r\nabcd",
        b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 10-13/100\r\nContent-Range: bytes 10-13/100\r\nContent-Length: 4\r\n\r\nabcd",
        b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nabcd",
        b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 10-13/100\r\n\r\nabcdefghijkl",
        b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 10-13/100\r\nContent-Length: 4\r\n\r\nab",
    ];
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let count = answers.len();
    tokio::spawn(async move {
        for answer in answers {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).await.unwrap_or(0);
            let asked = String::from_utf8_lossy(&buf[..n]).to_string();
            assert!(asked.contains("\r\nRange: bytes=10-13\r\n"), "{asked}");
            let _ = stream.write_all(answer).await;
            let _ = stream.shutdown().await;
        }
    });
    let limits = Limits::new(1 << 20, Duration::from_secs(2));
    for n in 0..count {
        let got = http::get_range(&format!("http://{addr}"), "/f/x/y", 10, 4, &limits).await;
        assert!(got.is_err(), "answer {n} was taken: {got:?}");
    }
}
