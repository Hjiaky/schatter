//! The core against servers that lie, stall, flood and talk nonsense. A
//! server is not trusted: whatever it does ends in an error or a closed
//! session, never in a panic, a hang or words put in someone's mouth.

use std::future::Future;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use schatter_core::voice::{Call, VoiceEvent};
use schatter_core::wire::{Frame, Request};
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
