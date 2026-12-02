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

/// What a server says once, of itself, of a conversation, of the files of
/// a message and of an edit, is held to the size it can have like what is
/// kept by the thousand; and the reactions that come with a message have
/// the end of those that come one at a time.
#[tokio::test]
async fn what_a_server_says_once_has_an_end_too() {
    use schatter_core::wire::{MAX_ID_BYTES, MAX_NAME_BYTES};
    let options = server(move |mut ws| async move {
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
        // A name that would be cut in the middle of a character.
        let name = format!("a{}", "é".repeat(600));
        let peer = me().id().to_owned();
        let dm = |peer: &str| {
            json!({"channel": schatter_proto::dm_channel_id(key.id(), &user, peer), "peer": peer})
        };
        let mut first = ready(key.id(), &user);
        first["server"]["name"] = json!(name);
        first["server"]["version"] = json!(long);
        first["server"]["build"] = json!(long);
        first["server"]["icon"] = json!(long);
        first["server"]["features"] = json!([long, "act"]);
        first["channels"] = json!([{"id": "c", "name": "c", "kind": "text"}]);
        first["dms"] = json!([dm(&long), dm(&peer)]);
        say(&mut ws, first).await;

        let mut renamed = info(key.id());
        renamed["name"] = json!(long);
        say(&mut ws, json!({"t": "server", "server": renamed})).await;
        say(&mut ws, json!({"t": "dm", "dm": dm(&long)})).await;
        let file = |n: usize, name: &str| json!({"id": format!("f{n}"), "h": "h", "n": name});
        let many: Vec<Value> = (0..300).map(|n| file(n, "a.png")).collect();
        say(
            &mut ws,
            json!({"t": "file_changed", "channel": "c", "msg": "m1", "files": many}),
        )
        .await;
        say(
            &mut ws,
            json!({"t": "file_changed", "channel": "c", "msg": "m1", "files": [file(0, &long)]}),
        )
        .await;
        say(
            &mut ws,
            json!({"t": "edited", "channel": "c", "id": "m1", "content": "x",
                   "edit": {"ts": 7, "sig": long}}),
        )
        .await;
        let reacted = |id: &str, kinds: usize| {
            let reactions: Vec<Value> =
                (0..kinds).map(|n| json!({"e": format!("e{n}"), "n": 1})).collect();
            json!({"seq": 1, "id": id, "channel": "c", "author": "a", "content": "hi",
                   "ts": 5, "at": 5, "sig": "", "reactions": reactions})
        };
        say(
            &mut ws,
            json!({"t": "history", "channel": "c", "more": false,
                   "messages": [reacted("m1", 100), reacted("m2", 300)]}),
        )
        .await;
        park(ws).await;
    })
    .await;
    let mut options = options;
    // Megabytes at a time, as in the test before this one.
    options.timeouts.handshake = Duration::from_secs(4);
    options.timeouts.idle = Duration::from_secs(3);
    let (mut session, ready) = connect(&options).await.unwrap();
    let server = &ready.server;
    assert!(server.name.len() <= MAX_NAME_BYTES && server.name.starts_with("aé"));
    assert!(server.version.len() <= MAX_NAME_BYTES);
    assert_eq!((&server.build, &server.icon), (&None, &None));
    assert_eq!(server.features, ["act"]);
    assert_eq!(ready.dms.len(), 1);
    assert!(ready.dms[0].peer.len() <= MAX_ID_BYTES);
    let mut state = schatter_core::State::new(ready);

    match next(&mut session).await {
        Event::Frame(Frame::Server { server }) => assert_eq!(server.name.len(), MAX_NAME_BYTES),
        other => panic!("{other:?}"),
    }
    for what in ["dm", "files", "a file's name", "an edit's signature"] {
        assert!(
            matches!(next(&mut session).await, Event::Unreadable(_)),
            "{what}"
        );
    }
    match next(&mut session).await {
        Event::Frame(frame) => {
            state.apply(&frame);
        }
        other => panic!("{other:?}"),
    }
    let log = state.log("c").unwrap();
    assert_eq!(log.messages.len(), 1);
    assert_eq!(
        log.messages[0].reactions.len(),
        schatter_core::state::MAX_REACTIONS
    );
}

/// What an honest server answers to `offer`, and an offer it then makes
/// with one voice in it.
fn rtc_server(offer: &str) -> (String, String) {
    use str0m::change::SdpOffer;
    use str0m::media::{Direction, MediaKind};
    use str0m::{Candidate, Rtc};
    str0m::crypto::from_feature_flags().install_process_default();
    let mut server = Rtc::builder()
        .set_ice_lite(true)
        .set_rtp_mode(true)
        .clear_codecs()
        .enable_opus(true, false)
        .build(std::time::Instant::now());
    server.add_local_candidate(Candidate::host("127.0.0.1:50000".parse().unwrap(), "udp").unwrap());
    let answer = server
        .sdp_api()
        .accept_offer(SdpOffer::from_sdp_string(offer).unwrap())
        .unwrap();
    let mut change = server.sdp_api();
    change.add_media(
        MediaKind::Audio,
        Direction::SendOnly,
        Some("ab".repeat(32)),
        None,
        None,
    );
    let (next, _pending) = change.apply().unwrap();
    (answer.to_sdp_string(), next.to_sdp_string())
}

/// `sdp` with these addresses named for the server's end as well.
fn with_candidates(sdp: &str, ports: std::ops::Range<u32>) -> String {
    let lines: String = ports
        .map(|port| format!("a=candidate:{port} 1 udp 2130706431 203.0.113.7 {port} typ host\r\n"))
        .collect();
    let at = sdp.find("a=ice-ufrag").expect("no place for a candidate");
    format!("{}{lines}{}", &sdp[..at], &sdp[at..])
}

/// The engine keeps every address a server names for its end of a call
/// for as long as the call lasts, and compares each new one with all it
/// has. A server names its own, the same every time: one that goes on
/// naming new ones has its call ended, and an honest one can offer as
/// often as people come and go.
#[test]
fn the_addresses_a_server_names_for_a_call_have_an_end() {
    use schatter_core::voice::{Output, Voice};
    use std::time::Instant;
    let local = "127.0.0.1:40000".parse().unwrap();
    let closed = |voice: &mut Voice| loop {
        match voice.poll() {
            Output::Event(VoiceEvent::Closed(why)) => break Some(why),
            Output::Wait(_) => break None,
            _ => {}
        }
    };

    // The same offer, with the same few addresses, as often as one likes.
    let mut voice = Voice::new(local, Instant::now()).unwrap();
    let (answer, next) = rtc_server(&voice.join_offer().unwrap());
    voice.answer(&answer).unwrap();
    let few = with_candidates(&next, 1000..1004);
    let first = Instant::now();
    voice.offer(&few, None).unwrap();
    let first = first.elapsed();
    for _ in 0..200 {
        voice.offer(&few, None).unwrap();
    }
    let last = Instant::now();
    voice.offer(&few, None).unwrap();
    let last = last.elapsed();
    assert!(
        last < first * 20 + Duration::from_millis(50),
        "an offer took {first:?} at first and {last:?} after two hundred"
    );
    assert_eq!(closed(&mut voice), None);

    // New addresses with every offer: the call ends at the sixty-fifth.
    let mut voice = Voice::new(local, Instant::now()).unwrap();
    let (answer, next) = rtc_server(&voice.join_offer().unwrap());
    voice.answer(&answer).unwrap();
    let mut taken = 0;
    let refused = loop {
        let offer = with_candidates(&next, taken * 10 + 2000..taken * 10 + 2010);
        match voice.offer(&offer, None) {
            Ok(_) => taken += 1,
            Err(e) => break e,
        }
        assert!(taken < 10, "offers with new addresses are still taken");
    };
    assert!(
        format!("{refused:?}").contains("too many addresses"),
        "{refused:?}"
    );
    assert!(closed(&mut voice).is_some());
    assert!(voice.offer(&next, None).is_err());

    // And all at once, in the answer.
    let mut voice = Voice::new(local, Instant::now()).unwrap();
    let (answer, _) = rtc_server(&voice.join_offer().unwrap());
    assert!(voice.answer(&with_candidates(&answer, 3000..3100)).is_err());
    assert!(closed(&mut voice).is_some());
}
