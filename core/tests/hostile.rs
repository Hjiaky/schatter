//! The core against servers that lie, stall, flood and talk nonsense. A
//! server is not trusted: whatever it does ends in an error or a closed
//! session, never in a panic, a hang or words put in someone's mouth.

// Tests may end on what they did not expect; the code they test may not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::future::Future;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use schatter_core::lifeline::OwnCalls;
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
    handshake_with(ws, key, |_, _| {}).await
}

/// The same, with a `ready` that `change` has changed for the user.
async fn handshake_with(
    ws: &mut Ws,
    key: &Identity,
    change: impl FnOnce(&mut Value, &str) + Send,
) -> String {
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
    change(&mut ready, &user);
    say(ws, ready).await;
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

/// An offer where an answer is due is of the call before, on its way when
/// that was left: it is passed over. A server that says nothing else has the
/// call wait for its answer no longer than any other.
#[tokio::test]
async fn offers_where_an_answer_is_due_neither_end_a_call_nor_keep_it() {
    let options = server(|mut ws| async move {
        handshake(&mut ws, &me()).await;
        assert_eq!(hear(&mut ws).await["t"], "voice_join");
        for slots in ["screen", "camera"] {
            let mut offer = json!({"t": "voice_offer", "sdp": "v=0\r\n"});
            offer[slots] = json!({"video": "é".repeat(100)});
            say(&mut ws, offer).await;
        }
        say(&mut ws, json!({"t": "invite", "code": "abc"})).await;
        park(ws).await;
    })
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    let mut call = Call::join(&session.handle(), "voicechannel").await.unwrap();
    let began = std::time::Instant::now();
    for _ in 0..2 {
        match next(&mut session).await {
            Event::Frame(frame) => assert!(call.signal(&frame)),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(
        next(&mut session).await,
        Event::Frame(Frame::Invite { code: "abc".into() })
    );
    let closed = tokio::time::timeout(Duration::from_secs(40), async {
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
    assert_eq!(closed, "timeout");
    assert!(began.elapsed() > Duration::from_secs(10), "at the offers");
    assert_eq!(call.next().await, None);
}

/// The answer an honest server would give to the join that offered `sdp`.
fn answer_to(sdp: &str) -> (str0m::Rtc, String) {
    use str0m::{Candidate, Rtc, change::SdpOffer};
    let mut rtc = Rtc::builder()
        .set_ice_lite(true)
        .set_rtp_mode(true)
        .clear_codecs()
        .enable_opus(true, false)
        .build(std::time::Instant::now());
    rtc.add_local_candidate(Candidate::host("127.0.0.1:50000".parse().unwrap(), "udp").unwrap());
    let offer = SdpOffer::from_sdp_string(sdp).unwrap();
    let answer = rtc.sdp_api().accept_offer(offer).unwrap();
    (rtc, answer.to_sdp_string())
}

/// Someone goes from channel to channel faster than the server answers: what
/// it still has to say of the first call is not taken for the second, by the
/// name of the call or, from a server that gives none, by the lines of the
/// answer. The second is then answered and goes on.
#[tokio::test]
async fn what_is_said_of_the_call_before_does_not_reach_the_next() {
    for named in [true, false] {
        let (told, mut answered) = tokio::sync::mpsc::unbounded_channel();
        let options = server(move |mut ws| async move {
            handshake(&mut ws, &me()).await;
            let first = hear(&mut ws).await;
            let second = loop {
                let frame = hear(&mut ws).await;
                if frame["t"] == "voice_join" {
                    break frame;
                }
            };
            assert_ne!(first["call"], second["call"]);
            for join in [&first, &second] {
                let (mut rtc, answer) = answer_to(join["sdp"].as_str().unwrap());
                let mut change = rtc.sdp_api();
                change.add_media(
                    str0m::media::MediaKind::Audio,
                    str0m::media::Direction::SendOnly,
                    Some("ab".repeat(32)),
                    None,
                    None,
                );
                let (offer, _pending) = change.apply().unwrap();
                let mut frames = vec![
                    json!({"t": "voice_answer", "sdp": answer}),
                    json!({"t": "voice_offer", "sdp": offer.to_sdp_string()}),
                    json!({"t": "voice_closed", "reason": "moved"}),
                ];
                if !named || join["call"] == second["call"] {
                    frames.pop();
                }
                for mut frame in frames {
                    if named {
                        frame["call"] = join["call"].clone();
                    }
                    say(&mut ws, frame).await;
                }
            }
            say(&mut ws, json!({"t": "invite", "code": "abc"})).await;
            loop {
                let frame = hear(&mut ws).await;
                told.send(frame["t"].as_str().unwrap().to_owned()).unwrap();
            }
        })
        .await;
        let (mut session, _) = connect(&options).await.unwrap();
        let first = Call::join(&session.handle(), "one").await.unwrap();
        first.leave().await;
        let mut call = Call::join(&session.handle(), "two").await.unwrap();
        loop {
            match next(&mut session).await {
                Event::Frame(Frame::Invite { .. }) => break,
                Event::Frame(frame) => {
                    assert!(call.signal(&frame));
                }
                other => panic!("{other:?}"),
            }
        }
        let said = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                tokio::select! {
                    said = answered.recv() => break said.unwrap(),
                    event = call.next() => match event {
                        Some(VoiceEvent::Closed(why)) => panic!("named: {named}: ended: {why}"),
                        Some(_) => {}
                        None => panic!("ended"),
                    }
                }
            }
        })
        .await
        .expect("the offer to the second call was not answered");
        assert_eq!(said, "voice_sdp", "named: {named}");
    }
}

/// Answers for other connections are passed over, but not without end.
#[test]
fn answers_to_others_have_an_end() {
    use schatter_core::voice::{Output, Voice};
    let here = "127.0.0.1:9".parse().unwrap();
    let now = std::time::Instant::now();
    let mut other = Voice::new(here, now).unwrap();
    let (_, wrong) = answer_to(&other.join_offer().unwrap());
    let mut voice = Voice::new(here, now).unwrap();
    let (_, right) = answer_to(&voice.join_offer().unwrap());
    for _ in 0..64 {
        voice.answer(&wrong).unwrap();
    }
    voice.answer(&right).unwrap();
    let mut voice = Voice::new(here, now).unwrap();
    voice.join_offer().unwrap();
    assert!((0..70).any(|_| voice.answer(&wrong).is_err()));
    assert!(matches!(voice.poll(), Output::Event(VoiceEvent::Closed(_))));
}

/// Whether a member is in a call on another device: by the name the call was
/// given, whatever a server makes of it, or, from one that knows no such
/// names, by the channel. The calls of before a person last joined count.
#[tokio::test]
async fn a_call_elsewhere_is_told_from_what_is_left_of_ones_own() {
    let mine = ["a".repeat(32), "b".repeat(32)];
    let long = "x".repeat(100_000);
    for (call, there, features, elsewhere) in [
        (json!(null), None, json!(["call"]), false),
        (json!(mine[0]), Some("v"), json!(["call"]), false),
        (json!(mine[1]), Some("v"), json!(["call"]), false),
        (json!("c".repeat(32)), Some("v"), json!(["call"]), true),
        // In a channel this member no longer sees.
        (json!("c".repeat(32)), None, json!(["call"]), true),
        (json!(null), Some("v"), json!(["call"]), true),
        (json!(long), None, json!(["call"]), true),
        (json!(null), None, json!([]), false),
        (json!(null), Some("v"), json!([]), false),
        (json!(null), Some("w"), json!([]), true),
        // Left for `v` a moment ago, and the server may not know.
        (json!(null), Some("u"), json!([]), false),
    ] {
        let options = server(move |mut ws| async move {
            handshake_with(&mut ws, &me(), |ready, user| {
                if let Some(channel) = there {
                    ready["voice"] = json!([{"user": user, "channel": channel, "muted": false,
                                             "deafened": false, "screen": false}]);
                }
                ready["call"] = call;
                ready["server"]["features"] = features;
            })
            .await;
            park(ws).await;
        })
        .await;
        let (_session, ready) = connect(&options).await.unwrap();
        let mut own = OwnCalls::default();
        for (name, channel) in [("", "w"), (&mine[0], "u")] {
            own.by_hand();
            own.sent(name, channel);
            own.taken();
        }
        own.by_hand();
        // Asked for by hand, and nothing sent yet: taken over from anywhere.
        assert!(!own.elsewhere(&ready));
        own.sent(&mine[1], "v");
        assert_eq!(own.elsewhere(&ready), elsewhere, "{ready:?}");
        // The server took it: nothing is left in `u`.
        own.taken();
        let still = elsewhere || there == Some("u");
        assert_eq!(own.elsewhere(&ready), still, "{ready:?}");
        assert!(ready.call.is_none_or(|call| call.len() <= 40));
    }
}

#[tokio::test]
async fn a_voice_connection_a_server_breaks_ends_alone() {
    for answer in [
        json!({"t": "voice_answer", "sdp": "not sdp"}),
        json!({"t": "voice_answer", "sdp": "v=0\r\n"}),
        json!({"t": "voice_answer", "sdp": "x".repeat(600_000)}),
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
/// The list of the files of all channels: what does not say which channel
/// it is in, or is larger than a file can be, is not in it, and it ends.
#[tokio::test]
async fn a_list_of_all_files_is_held_to_its_form() {
    let file = |id: &str, channel: Value| {
        json!({"id": id, "channel": channel, "folder": "/", "name": "n", "hash": "h",
               "size": 5, "mime": "text/plain", "uploader": "u", "ts": 5, "msg": "m"})
    };
    // One that no server sends is not passed on: too long, or with a file
    // whose channel or name is.
    let all = |entries: Vec<Value>| json!({"t": "files", "channel": "", "entries": entries, "more": true});
    let mut long = file("long", json!("c1"));
    long["name"] = json!("x".repeat(5000));
    let refused = vec![
        all((0..5000)
            .map(|n| file(&n.to_string(), json!("c2")))
            .collect()),
        all(vec![file("wide", json!("c".repeat(5000)))]),
        all(vec![long]),
    ];
    let list = all(vec![
        file("good", json!("c1")),
        file("nowhere", Value::Null),
        file("empty", json!("")),
        file("other", json!("c2")),
    ]);
    let one = json!({"t": "files", "channel": "c1", "entries": [file("one", json!("c2"))]});
    let options = server(move |mut ws| async move {
        handshake(&mut ws, &me()).await;
        assert_eq!(asked(&mut ws, "files_list").await["channel"], "");
        for frame in refused {
            say(&mut ws, frame).await;
        }
        say(&mut ws, list).await;
        // One channel's own list says it once: another is not believed.
        say(&mut ws, one).await;
        park(ws).await;
    })
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    session
        .request(Request::FilesList {
            channel: String::new(),
        })
        .await
        .unwrap();
    for _ in 0..3 {
        let refused = next(&mut session).await;
        assert!(matches!(refused, Event::Unreadable(_)), "{refused:?}");
    }
    let Event::Frame(Frame::Files {
        channel,
        entries,
        more,
    }) = next(&mut session).await
    else {
        panic!("no list of all files")
    };
    assert!(channel.is_empty() && more);
    let ids: Vec<&str> = entries.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["good", "other"]);
    let Event::Frame(Frame::Files { entries, more, .. }) = next(&mut session).await else {
        panic!("no list")
    };
    assert_eq!((entries.len(), more), (1, false));
    assert_eq!(entries[0].channel, None);
}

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

/// A server that, after it was let in, names another id than the one it
/// proved: the frame is not passed on, and the connection ends there (what
/// follows it is not read), as one that is no longer the server that was
/// let in.
#[tokio::test]
async fn a_server_that_names_another_id_later_is_hung_up_on() {
    let other = me();
    let other_id = other.id().to_owned();
    let options = server(move |mut ws| async move {
        let key = me();
        handshake(&mut ws, &key).await;
        // The same server again says so, and is heard.
        say(&mut ws, json!({"t": "server", "server": info(key.id())})).await;
        say(&mut ws, json!({"t": "server", "server": info(&other_id)})).await;
        // Nothing after that is read.
        say(&mut ws, json!({"t": "invite", "code": "late"})).await;
        park(ws).await;
    })
    .await;
    let (mut session, _first) = connect(&options).await.unwrap();
    assert!(matches!(
        next(&mut session).await,
        Event::Frame(Frame::Server { .. })
    ));
    assert_eq!(
        next(&mut session).await,
        Event::Forged {
            what: "server",
            user: other.id().to_owned()
        }
    );
    assert!(matches!(
        next(&mut session).await,
        Event::Closed(Closed::Remote(_))
    ));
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
        // Nor is one that ten items nobody gave were fused into.
        for item in [item("dd", 5, 0), item("../dd", 1, 0), json!(["dd"]), json!(null)] {
            say(&mut ws, json!({"t": "case_crafted", "item": item})).await;
        }
        say(&mut ws, json!({"t": "case_crafted", "item": item("dd", 1, 500)})).await;
        // It is on no shelf for that: worn, it is not there.
        say(&mut ws, json!({"t": "cases", "cases": worn("dd")})).await;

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
    unreadable(&mut session, 4).await;
    match next(&mut session).await {
        Event::Frame(Frame::CaseCrafted { item }) => {
            assert_eq!((item.id.as_str(), item.tier, item.heat), ("dd", 1, 500));
        }
        other => panic!("{other:?}"),
    }
    unreadable(&mut session, 1).await;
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

/// What a screen share is called is shown beside its sharer's name, and it
/// is the server's word that the sharer said it. A title that cannot be
/// (longer than one is, more than a line, turned around, padded, empty,
/// megabytes, or of someone who shares nothing) is taken out, in `ready`
/// and in `voice_state`, and the rest of the state is passed on; one that
/// is no text makes the frame unreadable. Nothing of it ends the session.
#[tokio::test]
async fn a_share_s_title_a_server_makes_up_is_not_passed_on() {
    let ids: Vec<String> = (0..4u8).map(|n| hex::encode([n + 1; 32])).collect();
    let them = ids.clone();
    let bad = || {
        vec![
            json!("x".repeat(65)),
            json!("🦀".repeat(65)),
            json!("two\nlines"),
            json!("a\u{0}b"),
            json!("a\u{2028}b"),
            json!("exe.\u{202E}gpj"),
            json!("a\u{2066}b"),
            json!(" padded"),
            json!("padded\u{3000}"),
            json!("\u{200B}\u{200D}"),
            json!("\u{2800}\u{3164}"),
            json!(""),
            json!("t".repeat(4 * 1024 * 1024)),
        ]
    };
    let no_text = || {
        vec![
            json!(5),
            json!(["Factorio"]),
            json!({"title": "x"}),
            json!(true),
        ]
    };
    let (lies, nonsense) = (bad(), no_text());
    let options = server(move |mut ws| async move {
        let key = me();
        let hello = hear(&mut ws).await;
        let nonce = "ab".repeat(32);
        let proof =
            schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
        let challenge = json!({"t": "challenge", "v": 1, "server": info(key.id()),
                               "nonce": nonce, "sig": key.sign(&proof)});
        say(&mut ws, challenge).await;
        let user = hear(&mut ws).await["user"].as_str().unwrap().to_owned();
        let state = |user: &str, screen: bool, title: Value| {
            json!({"user": user, "channel": "v", "screen": screen, "title": title})
        };
        // The first `ready` already lies.
        let mut first = ready(key.id(), &user);
        first["voice"] = json!([
            state(&them[0], true, json!("Factorio")),
            state(&them[1], true, json!("y".repeat(1024 * 1024))),
            state(&them[2], false, json!("Shares nothing")),
            state(&them[3], true, json!("exe.\u{202E}gpj")),
        ]);
        say(&mut ws, first).await;
        for title in lies {
            say(&mut ws, json!({"t": "voice_state", "state": state(&them[0], true, title)})).await;
        }
        for title in nonsense {
            say(&mut ws, json!({"t": "voice_state", "state": state(&them[0], true, title)})).await;
        }
        // A title of someone who shares nothing, or who left.
        say(&mut ws, json!({"t": "voice_state", "state": state(&them[0], false, json!("Hidden"))})).await;
        say(&mut ws, json!({"t": "voice_state",
            "state": {"user": them[0], "channel": null, "screen": true, "title": "Gone"}})).await;
        // As it should be: a word, and the longest there is.
        for title in [json!("Satisfactory"), json!("🦀".repeat(64)), Value::Null] {
            say(&mut ws, json!({"t": "voice_state", "state": state(&them[0], true, title)})).await;
        }
        park(ws).await;
    })
    .await;
    let (mut session, first) = connect(&options).await.unwrap();
    let titles: Vec<Option<&str>> = first.voice.iter().map(|v| v.title.as_deref()).collect();
    assert_eq!(titles, [Some("Factorio"), None, None, None]);
    // The states themselves are all there: only the title went.
    assert_eq!(first.voice.len(), 4);
    assert!(first.voice[1].screen && !first.voice[2].screen);

    let mut state = schatter_core::State::new(first);
    let mut voice = async |session: &mut Session| match next(session).await {
        Event::Frame(frame @ Frame::VoiceState { .. }) => {
            state.apply(&frame);
            let Frame::VoiceState { state: v } = frame else {
                unreachable!()
            };
            // What a state keeps is what was passed on.
            assert_eq!(
                state.voice.get(&v.user).and_then(|k| k.title.clone()),
                v.title
            );
            v
        }
        other => panic!("{other:?}"),
    };
    for title in bad() {
        let v = voice(&mut session).await;
        assert_eq!(
            (v.user.as_str(), v.screen, v.title),
            (ids[0].as_str(), true, None),
            "{title}"
        );
    }
    for title in no_text() {
        match next(&mut session).await {
            Event::Unreadable(_) => {}
            other => panic!("{title}: {other:?}"),
        }
    }
    let v = voice(&mut session).await;
    assert_eq!((v.screen, v.title), (false, None));
    let v = voice(&mut session).await;
    assert_eq!((v.channel, v.title), (None, None));
    assert_eq!(
        voice(&mut session).await.title.as_deref(),
        Some("Satisfactory")
    );
    assert_eq!(voice(&mut session).await.title, Some("🦀".repeat(64)));
    assert_eq!(voice(&mut session).await.title, None);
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

/// A conversation put away stays away only until something newer comes
/// into it. A mark of the archive past the newest message, which no
/// server keeps, would hold it there whatever came; it is taken as the
/// newest, in `ready` and as it comes later.
#[tokio::test]
async fn an_archive_mark_is_no_later_than_the_newest_message() {
    let peer = Identity::generate("Peer").unwrap();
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
        let mut first = ready(key.id(), &user);
        first["dms"] = json!([
            {"channel": real, "peer": peer.id(), "last_seq": 3, "archived": i64::MAX},
        ]);
        say(&mut ws, first).await;
        say(
            &mut ws,
            json!({"t": "dm", "dm": {"channel": real, "peer": peer.id(), "last_seq": 5,
                   "archived": 9_000_000_000_i64}}),
        )
        .await;
        // Not a number: not a conversation.
        say(
            &mut ws,
            json!({"t": "dm", "dm": {"channel": real, "peer": peer.id(), "last_seq": 5,
                   "archived": "always"}}),
        )
        .await;
        park(ws).await;
    })
    .await;
    let (mut session, ready) = connect(&options).await.unwrap();
    let mut dm = ready.dms[0].clone();
    assert_eq!(dm.archived, Some(3));
    assert!(dm.archived());
    // A message comes in: it is back.
    dm.last_seq = 4;
    assert!(!dm.archived());
    match next(&mut session).await {
        Event::Frame(Frame::Dm { dm }) => {
            assert_eq!(dm.archived, Some(5));
            assert!(dm.archived());
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(next(&mut session).await, Event::Unreadable(_)));
}

/// A conversation's id is a hash of the other person's, so a server that
/// makes the id so can name anything as that person, megabytes of it. Such
/// a conversation is left out of `ready` and not passed on later; the one
/// that is as it should be still is.
#[tokio::test]
async fn a_conversation_larger_than_one_can_be_is_not_passed_on() {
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
        let huge = "ab".repeat(1_000_000);
        let huge_channel = schatter_proto::dm_channel_id(key.id(), &user, &huge);
        let real = schatter_proto::dm_channel_id(key.id(), &user, peer.id());
        let mut first = ready(key.id(), &user);
        first["dms"] = json!([
            {"channel": huge_channel, "peer": huge, "last_seq": 1},
            {"channel": real, "peer": peer.id(), "last_seq": 1},
        ]);
        say(&mut ws, first).await;
        say(
            &mut ws,
            json!({"t": "dm", "dm": {"channel": huge_channel, "peer": huge, "last_seq": 2}}),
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
    let mut options = options;
    options.timeouts.idle = Duration::from_secs(5);
    let (mut session, ready) = connect(&options).await.unwrap();
    assert_eq!(ready.dms.len(), 1);
    assert_eq!(ready.dms[0].peer, peer_id);
    assert!(matches!(next(&mut session).await, Event::Unreadable(_)));
    match next(&mut session).await {
        Event::Frame(Frame::Dm { dm }) => assert_eq!(dm.peer, peer_id),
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

#[tokio::test]
async fn where_an_audit_log_goes_on_is_a_place_in_it_or_nothing() {
    let key = me();
    let page = |next: Value| json!({"t": "audit", "more": true, "entries": [], "next": next});
    let options = saying(
        key,
        vec![
            page(json!(7)),
            // A server from before `next` says nothing of it.
            json!({"t": "audit", "more": true, "entries": []}),
            page(Value::Null),
            // Places no log has.
            page(json!(0)),
            page(json!(-5)),
            page(json!(i64::MIN)),
            // The last a log could have.
            page(json!(i64::MAX)),
            // Not a whole number at all: the frame is not read, and the
            // session goes on.
            page(json!("7")),
            page(json!(7.5)),
            page(json!(1e300)),
            page(json!([7])),
            page(json!(u64::MAX)),
            page(json!(3)),
        ],
    )
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    let mut heard = Vec::new();
    for _ in 0..13 {
        heard.push(match next(&mut session).await {
            Event::Frame(Frame::Audit { next, more, .. }) => {
                assert!(more);
                Ok(next)
            }
            Event::Unreadable(_) => Err(()),
            other => panic!("{other:?}"),
        });
    }
    assert_eq!(
        heard,
        [
            Ok(Some(7)),
            Ok(None),
            Ok(None),
            Ok(None),
            Ok(None),
            Ok(None),
            Ok(Some(i64::MAX)),
            Err(()),
            Err(()),
            Err(()),
            Err(()),
            Err(()),
            Ok(Some(3)),
        ]
    );
}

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
            json!({"t": "server", "server": info(&k)}),
            json!({"t": "server", "server": info(other.id())}),
        ],
    )
    .await;
    let (mut session, _) = connect(&options).await.unwrap();
    match next(&mut session).await {
        Event::Frame(Frame::Error {
            code,
            message,
            reference,
            ..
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
            reference: Some(MSG.into()),
            call: None,
        })
    );
    // A word the server refers to, as an honest one does.
    assert_eq!(
        next(&mut session).await,
        Event::Frame(Frame::Error {
            code: "busy".into(),
            message: "no".into(),
            reference: Some("voice_join".into()),
            call: None,
        })
    );
    assert_eq!(
        next(&mut session).await,
        Event::Frame(Frame::Error {
            code: "bad".into(),
            message: "no".into(),
            reference: None,
            call: None,
        })
    );
    // The server itself says so again: heard.
    match next(&mut session).await {
        Event::Frame(Frame::Server { server }) => assert_eq!(server.id, k),
        other => panic!("{other:?}"),
    }
    // Another: not passed on, and the connection ends there.
    assert_eq!(
        next(&mut session).await,
        Event::Forged {
            what: "server",
            user: other.id().to_owned()
        }
    );
    assert!(matches!(
        next(&mut session).await,
        Event::Closed(Closed::Remote(_))
    ));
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
    fn r2_13_who_took_a_message_out_is_kept_only_as_long_as_a_key() {
        // `by` of a `deleted` is kept with the removal, 64 a log. A server
        // that fills it with megabytes got them kept, log after log.
        let mut state = state(1, 0);
        let huge = "z".repeat(1_000_000);
        for seq in 1..=200 {
            state.apply(&parse(json!({"t": "message", "m": message("c0", seq)})));
            let frame = parse(json!({"t": "deleted", "channel": "c0",
                "id": format!("msg{seq:017}"), "by": huge, "ts": 1, "sig": "ab"}));
            assert!(!frame.fits());
            state.apply(&frame);
        }
        let log = state.log("c0").unwrap();
        // The messages are gone all the same: that is the server's to do.
        assert!(log.messages.is_empty());
        assert!(!log.removed.is_empty());
        assert!(log.removed.iter().all(|r| r.by.is_none() && !r.signed));
        // One that names a key is kept as before.
        state.apply(&parse(json!({"t": "message", "m": message("c0", 300)})));
        let frame = parse(json!({"t": "deleted", "channel": "c0",
            "id": format!("msg{:017}", 300), "by": USER, "ts": 1, "sig": "ab"}));
        assert!(frame.fits());
        state.apply(&frame);
        let last = state.log("c0").unwrap().removed.last().unwrap();
        assert_eq!(last.by.as_deref(), Some(USER));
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

    /// A state is handed frames by whoever has them, a session or not: a
    /// title that cannot be is not kept, and one that can is no more than
    /// a title weighs.
    #[test]
    fn a_title_that_cannot_be_is_not_kept() {
        let mut state = state(0, 0);
        let voice = |screen: bool, title: Value| {
            parse(
                json!({"t": "voice_state", "state": {"user": USER, "channel": "v",
                "screen": screen, "title": title}}),
            )
        };
        state.apply(&voice(true, json!("Factorio")));
        assert_eq!(state.voice[USER].title.as_deref(), Some("Factorio"));
        for title in [
            json!("x".repeat(65)),
            json!("t".repeat(1 << 20)),
            json!("two\nlines"),
            json!("exe.\u{202E}gpj"),
            json!(" padded "),
            json!(""),
        ] {
            state.apply(&voice(true, title.clone()));
            assert_eq!(state.voice[USER].title, None, "{title}");
            assert!(state.voice[USER].screen);
        }
        state.apply(&voice(false, json!("Shares nothing")));
        assert_eq!(state.voice[USER].title, None);
        let longest = "🦀".repeat(64);
        state.apply(&voice(true, json!(longest)));
        assert_eq!(state.voice[USER].title.as_deref(), Some(longest.as_str()));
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
    /// channels and conversations that messages came for, and a `ready`
    /// again. (Logs of only [`schatter_core::state::MAX_LOGS`] of them are
    /// kept now; the logs kept stay through both.)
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
        let kept = schatter_core::state::MAX_LOGS;
        assert!(state.log("c0").is_some() && state.log(&format!("c{}", kept - 1)).is_some());
        assert!(state.log(&format!("c{kept}")).is_none() && state.log("d9999").is_none());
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
            camera: None,
            call: None,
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

    /// A server that answers a join, offers once more, and then reads
    /// nothing, for longer than a test takes.
    async fn offers_and_stops_reading(mut ws: Ws) {
        use str0m::change::SdpOffer;
        use str0m::media::{Direction, MediaKind};
        use str0m::{Candidate, Rtc};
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
        tokio::time::sleep(Duration::from_secs(60)).await;
        drop(ws);
    }

    /// In a call with [`offers_and_stops_reading`], its connection full:
    /// the call has its answer to the offer to hand on, and no room for it.
    async fn a_call_whose_answer_waits() -> (Session, Call) {
        str0m::crypto::from_feature_flags().install_process_default();
        let mut options = server(offers_and_stops_reading).await;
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
        (session, call)
    }

    /// R10-5: the server stops reading, so the call's answer to an offer
    /// waits; meanwhile the microphone fills the call's queue. Leaving
    /// must not wait for a place in it.
    #[tokio::test]
    async fn leaving_a_call_that_is_stuck_ends() {
        let (_session, call) = a_call_whose_answer_waits().await;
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

    /// The server stops reading while the call's answer to its offer is
    /// to go out: the answer waits, the call does not. What else comes for
    /// it is still taken (here its end), as is what arrives on its socket.
    #[tokio::test]
    async fn a_call_goes_on_while_its_answer_waits_for_the_server() {
        let (_session, mut call) = a_call_whose_answer_waits().await;
        assert!(call.signal(&Frame::VoiceClosed {
            reason: "kicked".into(),
            call: None,
        }));
        let closed = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                match call.next().await {
                    Some(VoiceEvent::Closed(why)) => break why,
                    Some(_) => {}
                    None => panic!("the call ended without saying so"),
                }
            }
        })
        .await
        .expect("the call stood still while its answer waited");
        assert_eq!(closed, "kicked");
    }

    /// A server that offers again before it could have read the answer to
    /// its last offer: the call ends, rather than keep answers piling up.
    #[tokio::test]
    async fn offers_faster_than_answers_are_read_end_the_call() {
        let (_session, mut call) = a_call_whose_answer_waits().await;
        assert!(call.signal(&Frame::VoiceOffer {
            sdp: "v=0\r\n".into(),
            screen: None,
            camera: None,
            call: None,
        }));
        let closed = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                match call.next().await {
                    Some(VoiceEvent::Closed(why)) => break why,
                    Some(_) => {}
                    None => panic!("the call ended without saying so"),
                }
            }
        })
        .await
        .expect("the call went on with two answers to give");
        assert_eq!(closed, "overrun");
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

// The frames below were the ones without a case of their own: what a server
// says of files, of ephemeral files on their way, of who may see a channel,
// of what was read, and of whom. Nothing in them is signed, so what holds
// them is their shape, their size and when they come.

/// Every kind of frame that had no case here, as an honest server sends it.
fn honest_of_each() -> Vec<Value> {
    let u = "ab".repeat(32);
    vec![
        json!({"t": "file_ticket", "id": "f", "url": "/api/upload/x"}),
        json!({"t": "eph_sent", "id": "e", "to": 2, "relay": true}),
        json!({"t": "eph_piece", "id": "e", "file": 0, "at": 0, "data": "YWJj"}),
        json!({"t": "eph_ack", "id": "e"}),
        json!({"t": "eph_end", "id": "e", "reason": "stalled"}),
        json!({"t": "files", "channel": "c", "entries": [{"id": "f", "folder": "/",
               "name": "n", "hash": "h", "size": 5, "mime": "image/png",
               "uploader": u, "ts": 5, "msg": "m"}]}),
        json!({"t": "file_changed", "channel": "c", "msg": "m",
               "files": [{"id": "f", "h": "h", "n": "n"}]}),
        json!({"t": "dm_settings", "blocked": [u], "dm_open": false}),
        json!({"t": "poked", "id": "pok0000000000000001"}),
        json!({"t": "acl", "channel": "c", "lists": {"view": ["r:mod", "u:x"]}}),
        json!({"t": "read", "channel": "c", "seq": 4}),
        json!({"t": "notify", "scope": "server", "level": null}),
        json!({"t": "channel_deleted", "id": "c"}),
        json!({"t": "invites", "invites": [{"code": "c", "created_by": u,
               "created_at": 1, "max_uses": 2, "uses": 1, "expires_at": null}]}),
        json!({"t": "bans", "bans": [{"user": u, "name": "n", "by": u, "at": 1,
               "until": null, "reason": "r"}]}),
        json!({"t": "member_info", "info": {"user": u, "name": "n", "status": "member",
               "joined_at": 1, "invite": "c", "invited_by": null}}),
        json!({"t": "presence", "presence": {"user": u, "joined_at": 1, "online_since": 2,
               "active_at": 3, "devices": 2}}),
        json!({"t": "screen_codecs", "accepts": ["VP8", "H264 42e01f 1"]}),
        json!({"t": "camera_codecs", "accepts": ["VP8", "H264 42e01f 1"]}),
        json!({"t": "camera_snap", "user": u, "data": "/9j/4AAEAAD/wAALCAC0AUABAREA"}),
        json!({"t": "layers_wanted", "kind": "screen", "layers": ["l", "h"]}),
        json!({"t": "layer_shown", "user": u, "kind": "camera", "layer": "m",
               "layers": ["l", "m", "h"]}),
        json!({"t": "line", "lost": 12}),
    ]
}

/// The server sends `bad`, one frame after the other, each followed by a
/// frame that is fine. Every bad one is said to be unreadable, none is
/// passed on, and the session goes on.
async fn all_refused(bad: Vec<Value>) {
    assert!(
        bad.len() < 60,
        "{} are too many to follow one another",
        bad.len()
    );
    let mut frames = Vec::new();
    for b in &bad {
        frames.push(b.clone());
        frames.push(json!({"t": "invite", "code": "ok"}));
    }
    let mut options = saying(me(), frames).await;
    options.timeouts.idle = Duration::from_secs(5);
    let (mut session, _) = connect(&options).await.unwrap();
    for b in bad {
        match next(&mut session).await {
            Event::Unreadable(why) => assert!(why.len() < 300, "{why}"),
            other => panic!("{} was passed on as {other:?}", brief_of(&b)),
        }
        assert_eq!(
            next(&mut session).await,
            Event::Frame(Frame::Invite { code: "ok".into() })
        );
    }
}

fn brief_of(frame: &Value) -> String {
    frame.to_string().chars().take(120).collect()
}

/// `frame` with `field` of it set to `value` (a dotted way into it).
fn with(frame: &Value, way: &str, value: Value) -> Value {
    let mut out = frame.clone();
    let mut at = &mut out;
    let parts: Vec<&str> = way.split('.').collect();
    for (i, p) in parts.iter().enumerate() {
        let key: Option<usize> = p.parse().ok();
        let next = match key {
            Some(n) => &mut at[n],
            None => &mut at[*p],
        };
        if i + 1 == parts.len() {
            *next = value;
            return out;
        }
        at = next;
    }
    out
}

fn without(frame: &Value, way: &str) -> Value {
    let mut out = frame.clone();
    let (parent, last) = way.rsplit_once('.').map_or(("", way), |(a, b)| (a, b));
    let mut at = &mut out;
    for p in parent.split('.').filter(|p| !p.is_empty()) {
        at = match p.parse::<usize>() {
            Ok(n) => &mut at[n],
            Err(_) => &mut at[p],
        };
    }
    at.as_object_mut().unwrap().remove(last);
    out
}

fn honest(kind: &str) -> Value {
    honest_of_each()
        .into_iter()
        .find(|f| f["t"] == kind)
        .unwrap()
}

#[tokio::test]
async fn every_frame_of_these_kinds_is_passed_on_when_it_is_honest() {
    let kinds = honest_of_each();
    let mut frames = kinds.clone();
    frames.push(json!({"t": "invite", "code": "end"}));
    let mut options = saying(me(), frames).await;
    options.timeouts.idle = Duration::from_secs(5);
    let (mut session, _) = connect(&options).await.unwrap();
    for sent in kinds {
        match next(&mut session).await {
            Event::Frame(f) => assert_ne!(f, Frame::Unknown, "{}", brief_of(&sent)),
            other => panic!("{} came as {other:?}", brief_of(&sent)),
        }
    }
}

#[tokio::test]
async fn these_frames_with_the_wrong_types_or_without_what_they_need_are_refused() {
    let mut bad = Vec::new();
    for (kind, ways) in [
        // (field, wrong value) pairs; `None` drops the field.
        (
            "file_ticket",
            vec![
                ("id", Some(json!(5))),
                ("url", None),
                ("url", Some(json!(null))),
                ("id", None),
            ],
        ),
        (
            "eph_sent",
            vec![
                ("to", Some(json!(-1))),
                ("to", Some(json!("2"))),
                ("relay", None),
                ("id", None),
                ("to", Some(json!(1e30))),
            ],
        ),
        (
            "eph_piece",
            vec![
                ("file", Some(json!(-1))),
                ("file", Some(json!(4_294_967_296u64))),
                ("at", Some(json!(-1))),
                ("at", Some(json!(1.5))),
                ("data", Some(json!(null))),
                ("id", None),
                ("data", None),
            ],
        ),
        ("eph_ack", vec![("id", Some(json!(5))), ("id", None)]),
        (
            "eph_end",
            vec![
                ("id", None),
                ("reason", Some(json!(5))),
                ("id", Some(json!([]))),
            ],
        ),
        (
            "files",
            vec![
                ("entries", Some(json!("x"))),
                ("entries", Some(json!([{}]))),
                ("entries.0.size", Some(json!("big"))),
                ("entries.0.size", Some(json!(1e30))),
                ("channel", Some(json!(1))),
                ("entries.0.msg", None),
                ("entries", None),
            ],
        ),
        (
            "file_changed",
            vec![
                ("files", Some(json!([{"id": 1}]))),
                ("msg", Some(json!(null))),
                ("files", Some(json!("x"))),
                ("files.0.h", None),
                ("channel", None),
            ],
        ),
        (
            "dm_settings",
            vec![
                ("blocked", Some(json!([1]))),
                ("dm_open", Some(json!("yes"))),
                ("dm_open", None),
                ("blocked", Some(json!({}))),
            ],
        ),
        (
            "poked",
            vec![
                ("id", None),
                ("id", Some(json!([]))),
                ("id", Some(json!(null))),
            ],
        ),
        (
            "acl",
            vec![
                ("lists", Some(json!({"view": "x"}))),
                ("lists", Some(json!(["view"]))),
                ("lists", Some(json!({"view": [1]}))),
                ("lists", None),
                ("channel", Some(json!({}))),
            ],
        ),
        (
            "read",
            vec![
                ("seq", Some(json!("4"))),
                ("seq", Some(json!(1e30))),
                ("channel", None),
                ("seq", Some(json!(null))),
                ("seq", Some(json!(1.5))),
            ],
        ),
        (
            "notify",
            vec![
                ("scope", None),
                ("scope", Some(json!(5))),
                ("level", Some(json!(5))),
                ("level", Some(json!([]))),
            ],
        ),
        (
            "channel_deleted",
            vec![
                ("id", Some(json!(null))),
                ("id", None),
                ("id", Some(json!({}))),
            ],
        ),
        (
            "invites",
            vec![
                ("invites", Some(json!([{"code": "c"}]))),
                ("invites", Some(json!({}))),
                ("invites.0.created_at", Some(json!("x"))),
                ("invites.0.uses", Some(json!(-1))),
                ("invites.0.max_uses", Some(json!(-1))),
                ("invites.0.code", Some(json!(7))),
            ],
        ),
        (
            "bans",
            vec![
                ("bans", Some(json!([{"user": "u"}]))),
                ("bans.0.at", Some(json!("x"))),
                ("bans.0.by", None),
                ("bans", Some(json!(5))),
            ],
        ),
        (
            "member_info",
            vec![
                ("info", Some(json!(null))),
                ("info", Some(json!({}))),
                ("info.joined_at", Some(json!(1e30))),
                ("info.status", None),
                ("info.name", Some(json!(1))),
            ],
        ),
        (
            "presence",
            vec![
                ("presence.user", Some(json!(1))),
                ("presence.devices", Some(json!(-1))),
                ("presence.voice", Some(json!({"since": "x"}))),
                ("presence.joined_at", None),
                ("presence", Some(json!([]))),
            ],
        ),
        (
            "screen_codecs",
            vec![
                ("accepts", Some(json!("VP8"))),
                ("accepts", Some(json!([1]))),
                ("accepts", None),
                ("accepts", Some(json!(null))),
            ],
        ),
        (
            "camera_codecs",
            vec![("accepts", Some(json!([1]))), ("accepts", None)],
        ),
        (
            // Every client in the call decodes it: only a small JPEG.
            "camera_snap",
            vec![
                ("user", None),
                ("data", None),
                ("data", Some(json!(5))),
                ("data", Some(json!(""))),
                ("data", Some(json!("%%%"))),
                ("data", Some(json!(b64(b"\x89PNG\r\n\x1a\n")))),
                ("data", Some(json!(b64(&jpeg(321, 180, 0))))),
                ("data", Some(json!(b64(&jpeg(65535, 65535, 0))))),
                ("data", Some(json!(b64(&jpeg(320, 180, 32 * 1024 + 1))))),
                ("data", Some(json!(b64(&jpeg(320, 180, 0)[..12])))),
            ],
        ),
        (
            "layers_wanted",
            vec![
                ("kind", None),
                ("kind", Some(json!("thoughts"))),
                ("layers", None),
                ("layers", Some(json!([]))),
                ("layers", Some(json!(["xl"]))),
                ("layers", Some(json!(["l", "l", "l", "l"]))),
                ("layers", Some(json!("h"))),
            ],
        ),
        (
            "layer_shown",
            vec![
                ("user", None),
                ("kind", Some(json!(1))),
                ("layer", None),
                ("layer", Some(json!("auto"))),
                ("layers", Some(json!([]))),
                // One the video does not come in.
                ("layers", Some(json!(["l", "h"]))),
            ],
        ),
        (
            "line",
            vec![
                ("lost", None),
                ("lost", Some(json!(-1))),
                ("lost", Some(json!(101))),
                ("lost", Some(json!(0.5))),
                ("lost", Some(json!(1e30))),
                ("lost", Some(json!("12"))),
            ],
        ),
    ] {
        let good = honest(kind);
        for (way, value) in ways {
            bad.push(match value {
                Some(v) => with(&good, way, v),
                None => without(&good, way),
            });
        }
    }
    // Each is followed by a good frame, which ends the count of nonsense,
    // so the many of them do not end the session.
    for chunk in bad.chunks(50) {
        all_refused(chunk.to_vec()).await;
    }
}

/// The head of a JPEG that states this size, and `len` bytes in all.
fn jpeg(width: u16, height: u16, len: usize) -> Vec<u8> {
    let mut out = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 11, 8];
    out.extend(height.to_be_bytes());
    out.extend(width.to_be_bytes());
    out.extend([1, 1, 0x11, 0]);
    out.resize(len.max(out.len()), 0);
    out
}

/// Whose camera is on is the server's word; that someone who is in no
/// channel has one on, or that a camera that is off is watched, is not
/// passed on.
#[test]
fn a_camera_of_nobody_there_is_not_on() {
    let state = |more: Value| {
        let mut state = json!({"user": "ab".repeat(32), "channel": "v", "camera": true,
                               "camera_viewers": ["cd".repeat(32)]});
        for (key, value) in more.as_object().unwrap() {
            state[key] = value.clone();
        }
        let mut state: schatter_core::wire::VoiceState = serde_json::from_value(state).unwrap();
        assert!(state.sound() && state.fits());
        state.mend();
        (state.camera, state.camera_viewers.len())
    };
    assert_eq!(state(json!({})), (true, 1));
    assert_eq!(state(json!({"channel": null})), (false, 0));
    assert_eq!(state(json!({"camera": false})), (false, 0));
    // More of them than anyone could be watched by.
    let many: Vec<String> = vec!["cd".repeat(32); 5000];
    let crowd: schatter_core::wire::VoiceState = serde_json::from_value(
        json!({"user": "ab".repeat(32), "channel": "v", "camera": true, "camera_viewers": many}),
    )
    .unwrap();
    assert!(!crowd.fits());
}

/// A text of `n` bytes.
fn long(n: usize) -> Value {
    json!("x".repeat(n))
}

#[tokio::test]
async fn these_frames_larger_than_any_server_sends_are_not_passed_on() {
    let big = 100_000;
    let many = |n: usize, one: Value| Value::Array(vec![one; n]);
    let entry = honest("files")["entries"][0].clone();
    let invite = honest("invites")["invites"][0].clone();
    let ban = honest("bans")["bans"][0].clone();
    let bad = vec![
        with(&honest("file_ticket"), "id", long(big)),
        with(&honest("file_ticket"), "url", long(big)),
        with(&honest("eph_sent"), "id", long(big)),
        with(&honest("eph_piece"), "id", long(big)),
        // More than a piece can be (192 kB of bytes, a third more as text).
        with(&honest("eph_piece"), "data", long(300_000)),
        with(&honest("eph_ack"), "id", long(big)),
        with(&honest("eph_end"), "id", long(big)),
        with(&honest("eph_end"), "reason", long(big)),
        with(&honest("files"), "channel", long(big)),
        with(&honest("files"), "entries", many(5000, entry.clone())),
        with(&honest("files"), "entries.0.name", long(big)),
        with(&honest("files"), "entries.0.hash", long(big)),
        with(&honest("files"), "entries.0.folder", long(big)),
        with(&honest("file_changed"), "msg", long(big)),
        with(
            &honest("file_changed"),
            "files",
            many(100, json!({"id": "f", "h": "h", "n": "n"})),
        ),
        with(&honest("dm_settings"), "blocked", many(5000, json!("u"))),
        with(&honest("dm_settings"), "blocked", many(1, long(big))),
        with(&honest("poked"), "id", long(big)),
        with(&honest("acl"), "channel", long(big)),
        with(
            &honest("acl"),
            "lists",
            json!({"view": many(5000, json!("u:x"))}),
        ),
        with(&honest("acl"), "lists", json!({"view": [long(big)]})),
        with(
            &honest("acl"),
            "lists",
            Value::Object((0..5000).map(|n| (format!("k{n}"), json!([]))).collect()),
        ),
        with(&honest("read"), "channel", long(big)),
        with(&honest("notify"), "scope", long(big)),
        with(&honest("notify"), "level", long(big)),
        with(&honest("channel_deleted"), "id", long(big)),
        with(&honest("invites"), "invites", many(5000, invite.clone())),
        with(&honest("invites"), "invites.0.code", long(big)),
        with(&honest("bans"), "bans", many(5000, ban.clone())),
        with(&honest("bans"), "bans.0.reason", long(big)),
        with(&honest("bans"), "bans.0.name", long(big)),
        with(&honest("member_info"), "info.name", long(big)),
        with(&honest("member_info"), "info.invite", long(big)),
        with(&honest("presence"), "presence.user", long(big)),
        with(
            &honest("screen_codecs"),
            "accepts",
            many(5000, json!("VP8")),
        ),
        with(&honest("screen_codecs"), "accepts", many(1, long(big))),
        with(&honest("camera_codecs"), "accepts", many(1, long(big))),
        with(&honest("camera_snap"), "user", long(big)),
        with(&honest("camera_snap"), "data", long(big)),
        with(&honest("layers_wanted"), "layers", many(5000, json!("h"))),
        with(&honest("layer_shown"), "layers", many(5000, json!("m"))),
        with(&honest("layer_shown"), "user", long(big)),
    ];
    all_refused(bad).await;
}

#[tokio::test]
async fn these_frames_for_what_is_not_there_change_nothing_held() {
    use schatter_core::state::State;
    let user = me();
    let Ok(Frame::Ready(ready)) = Frame::parse(&ready(user.id(), user.id()).to_string()) else {
        panic!("the ready")
    };
    let mut state = State::new(*ready);
    let before = format!("{:?}", state.channels);
    for kind in [
        "read",
        "channel_deleted",
        "file_changed",
        "files",
        "acl",
        "notify",
        "dm_settings",
        "eph_sent",
        "eph_piece",
        "eph_ack",
        "eph_end",
        "poked",
        "file_ticket",
        "invites",
        "bans",
        "member_info",
        "presence",
        "screen_codecs",
        "camera_codecs",
        "camera_snap",
        "layers_wanted",
        "layer_shown",
        "line",
    ] {
        // Again and again, for a channel and a message nobody has.
        let frame = Frame::parse(&honest(kind).to_string()).unwrap();
        for _ in 0..10_000 {
            assert!(!state.apply(&frame).any(), "{kind} changed what is held");
        }
    }
    assert_eq!(format!("{:?}", state.channels), before);
    assert!(state.members.is_empty() && state.dms.is_empty());
}

#[tokio::test]
async fn pieces_of_files_a_server_makes_up_are_not_put_together() {
    use schatter_core::ephemeral::{Broken, File, Incoming, MAX_PIECE, Piece, encode, hash};
    let data = b"hello world".to_vec();
    let file = File {
        name: "a.txt".into(),
        size: data.len() as u64,
        hash: hash(&data),
        mime: "text/plain".into(),
        spoiler: false,
    };
    let piece = |file: u64, at: u64, data: &str| {
        let f = Frame::parse(
            &json!({"t": "eph_piece", "id": "e", "file": file, "at": at, "data": data}).to_string(),
        )
        .unwrap();
        let Frame::EphPiece { file, at, data, .. } = f else {
            panic!("a piece")
        };
        (file, at, data)
    };
    let give = |incoming: &mut Incoming, file: u64, at: u64, data: &str| {
        let (file, at, data) = piece(file, at, data);
        incoming.take(file, at, &data)
    };
    // A file that was never announced, one far out of range.
    let mut i = Incoming::new(std::slice::from_ref(&file));
    assert_eq!(give(&mut i, 1, 0, "YWJj"), Err((1, Broken::OutOfOrder)));
    assert_eq!(
        give(&mut i, 4_000_000_000, 0, "YWJj"),
        Err((4_000_000_000, Broken::OutOfOrder))
    );
    // Not base64, empty, and out of place: each ends the file, which then
    // takes nothing more.
    for (at, data) in [(0, "***"), (0, ""), (3, "YWJj"), (0, &*encode(&[1; 100]))] {
        let mut i = Incoming::new(std::slice::from_ref(&file));
        assert_eq!(
            give(&mut i, 0, at, data),
            Err((0, Broken::OutOfOrder)),
            "{at} {data}"
        );
        assert!(i.over());
        assert_eq!(
            give(&mut i, 0, 0, &encode(&data_bytes())),
            Err((0, Broken::OutOfOrder))
        );
        assert_eq!(i.got(0), 0);
    }
    // More than a piece can be.
    let mut i = Incoming::new(std::slice::from_ref(&file));
    let huge = "A".repeat(MAX_PIECE * 2);
    assert_eq!(give(&mut i, 0, 0, &huge), Err((0, Broken::OutOfOrder)));
    // The same piece twice: the second is out of place.
    let mut i = Incoming::new(std::slice::from_ref(&file));
    assert_eq!(give(&mut i, 0, 0, &encode(&data[..4])), Ok(Piece::More));
    assert_eq!(
        give(&mut i, 0, 0, &encode(&data[..4])),
        Err((0, Broken::OutOfOrder))
    );
    // Whole, but not what was signed.
    let mut i = Incoming::new(std::slice::from_ref(&file));
    assert_eq!(
        give(&mut i, 0, 0, &encode(b"HELLO WORLD")),
        Err((0, Broken::NotSigned))
    );
    // Pieces for a file that is over, repeated without end: nothing is kept.
    for _ in 0..10_000 {
        assert!(give(&mut i, 0, 0, &encode(&data)).is_err());
    }
    assert_eq!(i.got(0), 0);
    // The honest ones still make the file.
    let mut i = Incoming::new(&[file]);
    assert_eq!(give(&mut i, 0, 0, &encode(&data[..4])), Ok(Piece::More));
    assert_eq!(
        give(&mut i, 0, 4, &encode(&data[4..])),
        Ok(Piece::Whole { file: 0, data })
    );
}

fn data_bytes() -> Vec<u8> {
    b"hello world".to_vec()
}

#[tokio::test]
async fn a_flood_of_these_frames_is_taken_in_order_and_ends_at_the_bytes_waiting() {
    // Every kind, again and again, much more than the queue holds, to a
    // consumer that takes nothing at first.
    let kinds = honest_of_each();
    let mut frames = Vec::new();
    for round in 0..40 {
        for k in &kinds {
            // Only the piece carries something large.
            let mut f = k.clone();
            if f["t"] == "eph_piece" {
                f["data"] = json!("A".repeat(256 * 1024));
            }
            frames.push(with(&f, "x", json!(round)));
        }
    }
    let n = frames.len();
    let mut options = saying(me(), frames).await;
    options.timeouts.idle = Duration::from_secs(5);
    let (mut session, _) = connect(&options).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(
        session.waiting() <= 16 * 1024 * 1024 + 512 * 1024,
        "{}",
        session.waiting()
    );
    let mut got = 0;
    while got < n {
        match next(&mut session).await {
            Event::Frame(_) | Event::Unreadable(_) => got += 1,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(session.waiting(), 0);
}

// ------------------------------------------- a body handed on as it comes
//
// `http::get_to`, for what is too large to hold (the native client's
// updates): a server that sends without end, names a chunk larger than
// allowed, goes silent or answers with a failure is held to the limits,
// and nothing of it waits in memory for the whole.

mod streamed {
    use super::*;
    use schatter_core::http::{self, Limits};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A server that reads one request and then writes `head` and calls
    /// `then` with the connection.
    async fn http_server<F, Fut>(head: &'static [u8], then: F) -> String
    where
        F: FnOnce(TcpStream) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request).await;
            let _ = stream.write_all(head).await;
            then(stream).await;
        });
        format!("http://{addr}")
    }

    async fn fetch(address: &str, max: usize, idle_ms: u64) -> (Result<u16, Error>, usize, usize) {
        let mut got = 0usize;
        let mut largest = 0usize;
        let mut sink = |data: &[u8]| {
            got += data.len();
            largest = largest.max(data.len());
            Ok(())
        };
        let limits = Limits::new(max, Duration::from_secs(5));
        let r = tokio::time::timeout(
            Duration::from_secs(8),
            http::get_to(
                address,
                "/desktop/x",
                &limits,
                Duration::from_millis(idle_ms),
                &mut sink,
            ),
        )
        .await
        .expect("a download that did not end");
        (r, got, largest)
    }

    #[tokio::test]
    async fn a_body_without_end_is_cut_at_the_limit() {
        let address = http_server(b"HTTP/1.1 200 OK\r\n\r\n", |mut s| async move {
            let block = vec![b'x'; 64 * 1024];
            while s.write_all(&block).await.is_ok() {}
        })
        .await;
        let (r, got, _) = fetch(&address, 1 << 20, 2000).await;
        assert!(r.is_err(), "{r:?}");
        assert!(got <= 1 << 20, "{got}");
    }

    #[tokio::test]
    async fn a_chunk_larger_than_allowed_is_refused_before_it_is_read() {
        let address = http_server(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n7fffffff\r\n",
            |mut s| async move {
                let block = vec![b'x'; 64 * 1024];
                while s.write_all(&block).await.is_ok() {}
            },
        )
        .await;
        let (r, got, _) = fetch(&address, 1 << 20, 2000).await;
        assert!(r.is_err() && got == 0, "{r:?} {got}");
        // A chunk within the limit is handed on in pieces, not held whole.
        let address = http_server(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n80000\r\n",
            |mut s| async move {
                let _ = s.write_all(&vec![b'y'; 0x80000]).await;
                let _ = s.write_all(b"\r\n0\r\n\r\n").await;
            },
        )
        .await;
        let (r, got, largest) = fetch(&address, 1 << 20, 2000).await;
        assert_eq!(r.unwrap(), 200);
        assert_eq!(got, 0x80000);
        assert!(largest <= 64 * 1024, "{largest}");
    }

    #[tokio::test]
    async fn a_server_that_goes_silent_is_left() {
        let address = http_server(
            b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nabc",
            |s| async move {
                tokio::time::sleep(Duration::from_secs(30)).await;
                drop(s);
            },
        )
        .await;
        let started = std::time::Instant::now();
        let (r, got, _) = fetch(&address, 1 << 20, 300).await;
        assert!(matches!(r, Err(Error::Timeout(_))), "{r:?}");
        assert_eq!(got, 3);
        assert!(started.elapsed() < Duration::from_secs(3));
        // Silent before it says anything at all.
        let address = http_server(b"", |s| async move {
            tokio::time::sleep(Duration::from_secs(30)).await;
            drop(s);
        })
        .await;
        let (r, _, _) = fetch(&address, 1 << 20, 300).await;
        assert!(matches!(r, Err(Error::Timeout(_))), "{r:?}");
    }

    #[tokio::test]
    async fn a_failure_and_a_lie_about_the_length_are_not_taken() {
        let address = http_server(
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 5\r\n\r\nnope!",
            |_| async {},
        )
        .await;
        let (r, got, _) = fetch(&address, 1 << 20, 2000).await;
        assert_eq!((r.unwrap(), got), (404, 0));
        let address = http_server(
            b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nshort",
            |_| async {},
        )
        .await;
        let (r, _, _) = fetch(&address, 1 << 20, 2000).await;
        assert!(r.is_err());
        let address = http_server(
            b"HTTP/1.1 200 OK\r\nContent-Length: 2000000\r\n\r\n",
            |_| async {},
        )
        .await;
        let (r, got, _) = fetch(&address, 1 << 20, 2000).await;
        assert!(r.is_err() && got == 0);
        // What the sink refuses ends it.
        let address = http_server(b"HTTP/1.1 200 OK\r\n\r\nabcdef", |_| async {}).await;
        let mut sink = |_: &[u8]| Err(Error::Invalid("not wanted"));
        let limits = Limits::new(100, Duration::from_secs(5));
        let r = http::get_to(&address, "/x", &limits, Duration::from_secs(1), &mut sink).await;
        assert!(matches!(r, Err(Error::Invalid(_))), "{r:?}");
    }
}

/// A server from before signed actions is told as the web client tells it,
/// by the older unsigned frames, and only for what it has one for; what is
/// sent has its ends, and nothing is signed and sent for what has none.
#[tokio::test]
async fn a_server_from_before_signed_actions_is_told_by_the_older_frames() {
    use schatter_core::wire::{Action, ChannelKind, Role};
    let (told, heard) = tokio::sync::mpsc::unbounded_channel::<Value>();
    let options = server(move |mut ws| async move {
        let key = me();
        handshake(&mut ws, &key).await;
        loop {
            let frame = hear(&mut ws).await;
            if frame.is_null() {
                break;
            }
            let _ = told.send(frame);
        }
    })
    .await;
    let mut heard = heard;
    let (session, _) = connect(&options).await.unwrap();
    let handle = session.handle();
    let user = "ab".repeat(32);
    let id = "c".repeat(26);
    for action in [
        Action::ChannelCreate {
            name: "news".into(),
            kind: ChannelKind::Voice,
            view: None,
        },
        Action::ChannelDelete { id: id.clone() },
        Action::ServerUpdate {
            name: Some("Lounge".into()),
            invites_by: None,
        },
        Action::InviteCreate {
            max_uses: Some(3),
            expires_in: Some(3600),
        },
        Action::InviteCreate {
            max_uses: None,
            expires_in: None,
        },
        Action::Role {
            user: user.clone(),
            role: Role::Mod,
        },
    ] {
        handle.act_unsigned(&action).await.unwrap();
    }
    let mut frames = Vec::new();
    for _ in 0..6 {
        let frame = tokio::time::timeout(Duration::from_secs(2), heard.recv())
            .await
            .expect("the frame came")
            .unwrap();
        frames.push(frame);
    }
    assert_eq!(
        frames,
        [
            json!({"t": "channel_create", "name": "news", "kind": "voice"}),
            json!({"t": "channel_delete", "id": id}),
            json!({"t": "server_rename", "name": "Lounge"}),
            json!({"t": "invite_create", "max_uses": 3, "expires_in": 3600}),
            json!({"t": "invite_create"}),
            json!({"t": "set_role", "user": user, "role": "mod"}),
        ]
    );
    // What there is no older frame for is not said, and is not signed and
    // sent as something else; what would break a line, or is no id, is not
    // sent either.
    let refused = [
        Action::Leave,
        Action::Kick {
            user: user.clone(),
            reason: None,
        },
        Action::ServerUpdate {
            name: None,
            invites_by: Some("member".into()),
        },
        Action::ServerUpdate {
            name: Some("both".into()),
            invites_by: Some("member".into()),
        },
        Action::ChannelCreate {
            name: "a\nb".into(),
            kind: ChannelKind::Text,
            view: None,
        },
        Action::ChannelCreate {
            name: "private".into(),
            kind: ChannelKind::Text,
            view: Some(vec![user.clone()]),
        },
        Action::ChannelDelete { id: "no".into() },
        Action::Role {
            user: "x".into(),
            role: Role::Admin,
        },
    ];
    for action in &refused {
        assert!(
            matches!(handle.act_unsigned(action).await, Err(Error::Invalid(_))),
            "{action:?}"
        );
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(300), heard.recv())
            .await
            .is_err(),
        "nothing more was sent"
    );
}

/// The engine makes a stream for every layer an offer asks for, whether or
/// not anything is ever sent on it: an offer that names thousands ends the
/// call instead. A size that was not asked for is not sent, and one that is
/// asked for under a name of its own is nothing this client has.
#[test]
fn an_offer_names_only_so_many_layers() {
    use schatter_core::voice::{Output, VideoCodec, Voice};
    use schatter_core::wire::{CameraSlots, Layer, Video};
    use std::time::Instant;
    use str0m::change::SdpOffer;
    use str0m::media::{Direction, MediaKind, Simulcast, SimulcastLayer};
    use str0m::{Candidate, Rtc};
    str0m::crypto::from_feature_flags().install_process_default();
    let offered = |names: &[&str]| {
        let now = Instant::now();
        let mut voice = Voice::new("127.0.0.1:40000".parse().unwrap(), now).unwrap();
        let offer = voice.join_offer().unwrap();
        let mut server = Rtc::builder()
            .set_ice_lite(true)
            .set_rtp_mode(true)
            .clear_codecs()
            .enable_opus(true, false)
            .enable_vp8(true)
            .build(now);
        let host = Candidate::host("127.0.0.1:50000".parse().unwrap(), "udp").unwrap();
        server.add_local_candidate(host);
        let offer = SdpOffer::from_sdp_string(&offer).unwrap();
        let answer = server.sdp_api().accept_offer(offer).unwrap();
        voice.answer(&answer.to_sdp_string()).unwrap();
        let mut change = server.sdp_api();
        let layers = (!names.is_empty()).then(|| Simulcast {
            send: Vec::new(),
            recv: names.iter().map(|n| SimulcastLayer::new(n)).collect(),
        });
        let mid = change.add_media(MediaKind::Video, Direction::RecvOnly, None, None, layers);
        let (next, _pending) = change.apply().unwrap();
        let slot = CameraSlots {
            video: mid.to_string(),
        };
        let taken = voice.offer(&next.to_sdp_string(), None, Some(&slot));
        (voice, taken)
    };
    let sends = |voice: &mut Voice, layer| {
        let frame = [0x10, 2, 0, 1, 2, 3];
        let sent = voice.send_layer(
            Instant::now(),
            Video::Camera,
            layer,
            VideoCodec::Vp8,
            &frame,
        );
        sent.is_ok()
    };
    let (mut voice, taken) = offered(&["l", "m", "h"]);
    assert!(taken.unwrap().contains("a=simulcast:send l;m;h"));
    assert!(sends(&mut voice, Layer::Low) && sends(&mut voice, Layer::High));

    // As a server without layers offers: the picture as it is.
    let (mut voice, taken) = offered(&[]);
    assert!(!taken.unwrap().contains("simulcast"));
    assert!(sends(&mut voice, Layer::High) && !sends(&mut voice, Layer::Low));

    let (mut voice, taken) = offered(&["x", "h"]);
    assert!(taken.is_ok());
    assert!(!sends(&mut voice, Layer::Low) && !sends(&mut voice, Layer::Mid));
    assert!(sends(&mut voice, Layer::High));

    let many: Vec<String> = (0..3000).map(|n| format!("{n}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    for names in [&many[..], &many[..5]] {
        let (mut voice, taken) = offered(names);
        assert!(taken.is_err(), "{} layers", names.len());
        let ended = std::iter::from_fn(|| Some(voice.poll())).take(50);
        let ended = ended.filter(|o| matches!(o, Output::Event(VoiceEvent::Closed(_))));
        assert_eq!(ended.count(), 1);
    }
}

/// A server that orders, renames or leaves out the codecs of the line a
/// screen goes on. What the core tells as the codec it lists first is one
/// the connection can send in, or none; never a codec the server would
/// refuse, and never a panic.
#[test]
fn the_first_codec_of_a_screen_line_is_one_that_can_be_sent() {
    use schatter_core::voice::{Output, VideoCodec, Voice};
    use schatter_core::wire::ScreenSlots;
    use std::time::Instant;
    use str0m::change::SdpOffer;
    use str0m::media::{Direction, MediaKind};
    use str0m::{Candidate, Rtc};
    str0m::crypto::from_feature_flags().install_process_default();
    let mangles: [fn(&str) -> String; 5] = [
        |sdp| sdp.to_owned(),
        // The m-line's payload types the other way round.
        |sdp| {
            sdp.lines()
                .map(|line| match line.strip_prefix("m=video ") {
                    Some(rest) => {
                        let mut f: Vec<&str> = rest.split(' ').collect();
                        f[2..].reverse();
                        format!("m=video {}", f.join(" "))
                    }
                    None => line.to_owned(),
                })
                .collect::<Vec<_>>()
                .join("\r\n")
                + "\r\n"
        },
        |sdp| sdp.replace("VP8/90000", "VP9/90000"),
        |sdp| sdp.replace("profile-level-id=42e01f", "profile-level-id=zz"),
        // Another line is named as the screen's.
        |sdp| sdp.to_owned(),
    ];
    for (n, mangle) in mangles.iter().enumerate() {
        let now = Instant::now();
        let mut voice = Voice::new("127.0.0.1:40000".parse().unwrap(), now).unwrap();
        let offer = voice.join_offer().unwrap();
        let mut server = Rtc::builder()
            .set_ice_lite(true)
            .set_rtp_mode(true)
            .clear_codecs()
            .enable_opus(true, false)
            .enable_vp8(true)
            .enable_h264(true)
            .build(now);
        server.add_local_candidate(
            Candidate::host("127.0.0.1:50000".parse().unwrap(), "udp").unwrap(),
        );
        let answer = server
            .sdp_api()
            .accept_offer(SdpOffer::from_sdp_string(&offer).unwrap())
            .unwrap();
        voice.answer(&answer.to_sdp_string()).unwrap();
        let mut change = server.sdp_api();
        change.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
        let (next, _pending) = change.apply().unwrap();
        let next = next.to_sdp_string();
        // The line just added is the last.
        let mid = next
            .lines()
            .filter_map(|l| l.strip_prefix("a=mid:"))
            .next_back();
        let video = if n == 4 { "audio?" } else { mid.unwrap() };
        let slots = ScreenSlots {
            video: video.trim().into(),
            audio: None,
        };
        let next = mangle(&next);
        if voice.offer(&next, Some(&slots), None).is_err() {
            continue;
        }
        let mut first = None;
        for _ in 0..10_000 {
            match voice.poll() {
                Output::Wait(_) => break,
                Output::Event(VoiceEvent::ScreenReady { first: f, .. }) => first = Some(f),
                _ => {}
            }
        }
        let first = first.expect("the slots were told");
        let expected = match n {
            // The server lists VP8 first, as a browser would send it there.
            0 | 3 => Some(VideoCodec::Vp8),
            // H.264 first, or VP8 gone.
            1 | 2 => Some(VideoCodec::H264),
            _ => None,
        };
        assert_eq!(first, expected, "mangle {n}");
        if let Some(codec) = first {
            let sent = voice.send_screen_video(now, codec, &[0, 0, 0, 1, 0x65, 0x88]);
            assert!(
                !matches!(&sent, Err(Error::Invalid(why)) if why.contains("does not take")),
                "mangle {n}: {codec:?} cannot be sent: {sent:?}"
            );
        }
    }
}

/// A server that sends messages and pages of history, asked for or not,
/// for every one of many channels: the state keeps the logs of no more
/// than [`schatter_core::state::MAX_LOGS`] channels, as the web client.
#[test]
fn a_server_cannot_make_a_log_for_every_channel() {
    use schatter_core::state::{MAX_LOGS, State};
    let channels: Vec<Value> = (0..200)
        .map(|n| json!({"id": format!("c{n}"), "name": format!("c{n}"), "kind": "text", "position": n, "can": ["view", "send"]}))
        .collect();
    let ready = json!({
        "t": "ready",
        "me": {"id": "ab".repeat(32), "name": "Olivia", "role": "member"},
        "server": {"id": "s", "name": "S"},
        "channels": channels,
    });
    let Ok(Frame::Ready(ready)) = Frame::parse(&ready.to_string()) else {
        panic!("the ready")
    };
    let mut state = State::new(*ready);
    for n in 0..200 {
        let m = json!({"seq": 1, "id": format!("msg{n:017}"), "channel": format!("c{n}"),
            "author": "cd".repeat(32), "content": "x".repeat(1000), "ts": 1, "at": 1, "sig": ""});
        let history = json!({"t": "history", "channel": format!("c{n}"), "messages": [m.clone()],
            "more": true, "more_after": false});
        let message = json!({"t": "message", "m": m});
        for frame in [history, message] {
            if let Ok(frame) = Frame::parse(&frame.to_string()) {
                state.apply(&frame);
            }
        }
    }
    let kept = (0..200)
        .filter(|n| state.log(&format!("c{n}")).is_some())
        .count();
    assert!(kept > 0 && kept <= MAX_LOGS, "{kept} logs");
    assert!(state.log("c199").is_some(), "the newest page is kept");
}

/// A page of the audit log, the answer to an action and an invite are
/// only passed on, so they are held to what a server sends like the
/// other such frames: a page of a hundred entries of at most 4 kB each,
/// an id, a code. An honest page is passed on; one larger than any server
/// sends is unreadable, and the session goes on.
#[tokio::test]
async fn audit_pages_answers_and_invites_larger_than_any_server_sends_are_not_passed_on() {
    let big = 100_000;
    let u = "ab".repeat(32);
    let entry = |seq: i64, act: Value| {
        json!({"seq": seq, "id": format!("act{seq:016}"), "actor": u, "ts": 5, "at": 6,
               "act": act, "sig": null})
    };
    let page =
        |entries: Vec<Value>| json!({"t": "audit", "more": true, "entries": entries, "next": 1});
    // As large as an honest server makes one.
    let honest = page(
        (1..=100)
            .map(|n| {
                entry(
                    n,
                    json!(format!(
                        "{{\"k\":\"leave\",\"x\":\"{}\"}}",
                        "y".repeat(4000)
                    )),
                )
            })
            .collect(),
    );
    let mut options = saying(me(), vec![honest]).await;
    options.timeouts.idle = Duration::from_secs(5);
    let (mut session, _) = connect(&options).await.unwrap();
    match next(&mut session).await {
        Event::Frame(Frame::Audit { entries, .. }) => assert_eq!(entries.len(), 100),
        other => panic!("{other:?}"),
    }

    let one = entry(1, json!("{}"));
    let bad = vec![
        page(vec![one.clone(); 5000]),
        page(vec![with(&one, "act", long(big))]),
        page(vec![with(&one, "id", long(big))]),
        page(vec![with(&one, "actor", long(big))]),
        page(vec![with(&one, "sig", long(big))]),
        json!({"t": "acted", "id": long(big)}),
        json!({"t": "invite", "code": long(big)}),
    ];
    all_refused(bad).await;
}

/// A challenge belongs to the handshake. After it, one that names another
/// id is the same as a `server` that does: reported as forged, and the
/// connection ends. One that names this server is not what any server
/// sends, and is not passed on.
#[tokio::test]
async fn a_challenge_after_the_login_is_not_believed() {
    let other = me();
    let other_id = other.id().to_owned();
    let options = server(move |mut ws| async move {
        let key = me();
        handshake(&mut ws, &key).await;
        let nonce = "ab".repeat(32);
        let challenge = |id: &str| {
            json!({"t": "challenge", "v": 1, "server": info(id), "nonce": nonce,
                   "sig": "00".repeat(64)})
        };
        say(&mut ws, challenge(key.id())).await;
        say(&mut ws, json!({"t": "invite", "code": "here"})).await;
        say(&mut ws, challenge(&other_id)).await;
        // Nothing after that is read.
        say(&mut ws, json!({"t": "invite", "code": "late"})).await;
        park(ws).await;
    })
    .await;
    let (mut session, _first) = connect(&options).await.unwrap();
    assert!(matches!(next(&mut session).await, Event::Unreadable(_)));
    assert_eq!(
        next(&mut session).await,
        Event::Frame(Frame::Invite {
            code: "here".into()
        })
    );
    assert_eq!(
        next(&mut session).await,
        Event::Forged {
            what: "server",
            user: other.id().to_owned()
        }
    );
    assert!(matches!(
        next(&mut session).await,
        Event::Closed(Closed::Remote(_))
    ));
}

#[tokio::test]
async fn r2_29_a_first_frame_that_nests_without_end_ends_the_connection_only() {
    // `desktop` and `native` are read as whatever JSON a server sends, in
    // the first frame, before the server has proved its key. JSON that asks
    // to be read again from a string inside it, round after round, ran
    // serde_json out of stack before 1.0.157: an abort, not an error.
    for field in ["desktop", "native"] {
        let options = server(move |mut ws| async move {
            hear(&mut ws).await;
            let mut nested = "1".to_owned();
            for _ in 0..14 {
                let inner = serde_json::to_string(&nested).unwrap();
                nested = format!(
                    r#"{}{{"$serde_json::private::RawValue":{inner}}}{}"#,
                    "[".repeat(120),
                    "]".repeat(120)
                );
            }
            let id = me().id().to_owned();
            let text = format!(
                r##"{{"t":"challenge","v":1,"server":{{"id":"{id}","name":"Trap","open":true,"{field}":{nested}}},"nonce":"ab","sig":"00"}}"##
            );
            let _ = ws.send(Message::Text(text.into())).await;
            park(ws).await;
        })
        .await;
        assert!(connect(&options).await.is_err(), "{field}");
    }
}

/// A server that says of someone that they are a guest, then that they are
/// none, over and over, in the wrong types too, and that names groups and
/// lists nobody has heard of: what is held goes and comes, and stays small.
#[tokio::test]
async fn a_server_that_cannot_decide_who_is_a_guest_costs_nothing() {
    use schatter_core::State;
    use schatter_core::wire::Role;
    let options = server(move |mut ws| async move {
        let key = me();
        let user = handshake(&mut ws, &key).await;
        let member = |role: &str| {
            json!({"t": "member", "member": {"id": user, "name": "x", "role": role,
                   "online": true, "groups": ["nobody told you of this one"]}})
        };
        let mode = |on: Value| {
            let mut info = info(key.id());
            info["features"] = json!(["guests"]);
            info["guests"] = on;
            json!({"t": "server", "server": info})
        };
        // No answer to a yes or no: the frame goes, not the session.
        for odd in [json!("yes"), json!(1), json!([true]), Value::Null] {
            say(&mut ws, mode(odd)).await;
        }
        say(
            &mut ws,
            json!({"t": "channel", "channel":
                   {"id": "c", "name": "Lobby", "kind": "voice", "guests": true}}),
        )
        .await;
        let history = json!({"t": "history", "channel": "c", "messages": [], "more": false,
                             "more_after": false});
        for _ in 0..200 {
            say(&mut ws, mode(json!(true))).await;
            say(&mut ws, member("member")).await;
            say(&mut ws, history.clone()).await;
            say(&mut ws, member("regular")).await;
            say(&mut ws, history.clone()).await;
        }
        say(&mut ws, json!({"t": "acted", "id": "done"})).await;
        park(ws).await;
    })
    .await;
    let (mut session, first) = connect(&options).await.unwrap();
    let mut state = State::new(first);
    let (mut unread, mut guest) = (0, 0);
    loop {
        match next(&mut session).await {
            Event::Frame(Frame::Acted { .. }) => break,
            Event::Frame(frame) => {
                let was = state.is_guest();
                state.apply(&frame);
                guest += usize::from(state.is_guest() && !was);
                if state.is_guest() != was {
                    assert!(state.log("c").is_none(), "held across the change");
                }
            }
            Event::Unreadable(_) => unread += 1,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!((unread, guest), (4, 200));
    assert_eq!(state.me.role, Role::Regular);
    assert!(state.channel("c").unwrap().guests && state.groups.is_empty());
}

#[tokio::test]
async fn commands_are_offered_only_where_a_bot_signed_them() {
    use schatter_core::State;
    let author = me();
    let id = author.id().to_owned();
    let options = server(move |mut ws| async move {
        let key = me();
        handshake(&mut ws, &key).await;
        let message = |n: u32, meta: &Value, honest: bool| {
            let (id, meta) = (format!("msg{n:016}"), meta.to_string());
            let signed = if honest { &*meta } else { "{}" };
            let sig = author.sign(&schatter_proto::message_payload_v2(
                key.id(),
                "c",
                &id,
                5,
                signed,
                "x",
            ));
            json!({"t": "message", "m": {"seq": n, "id": id, "channel": "c",
                   "author": author.id(), "content": "x", "meta": meta,
                   "ts": 5, "at": 5, "sig": sig}})
        };
        let member = |more: Value| {
            let mut m = json!({"id": author.id(), "name": "Robo", "role": "member"});
            m.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            json!({"t": "member", "member": m})
        };
        let fine = json!({"cmds": ["/status", "/mute 1h"]});
        // A person's, a bot's, a bot's that the server made up, and lists
        // no honest server passes on.
        say(&mut ws, member(json!({}))).await;
        say(&mut ws, message(1, &fine, true)).await;
        say(&mut ws, member(json!({"bot": true}))).await;
        say(&mut ws, message(2, &fine, true)).await;
        say(&mut ws, message(3, &fine, false)).await;
        let nine: Vec<String> = (0..9).map(|n| format!("/c{n}")).collect();
        for (n, cmds) in (4..).zip([
            json!(nine),
            json!("/status"),
            json!(null),
            json!([7]),
            json!(["/a", "/a"]),
            json!(["/a", "I resign"]),
            json!(["/a\u{202e}b"]),
            json!(["/a\nb"]),
            json!(vec!["/a"; 100_000]),
        ]) {
            say(&mut ws, message(n, &json!({ "cmds": cmds }), true)).await;
        }
        // One who left stays a bot by name, and offers nothing.
        say(&mut ws, member(json!({"bot": true, "gone": true}))).await;
        park(ws).await;
    })
    .await;
    let (mut session, first) = connect(&options).await.unwrap();
    let mut state = State::new(first);
    state.use_log("c");
    let mut offered = Vec::new();
    loop {
        // One too large to be a message is reported and not passed on.
        let Event::Frame(frame) = next(&mut session).await else {
            continue;
        };
        state.apply(&frame);
        match frame {
            Frame::Message { m } => {
                let commands = state.commands_of(&m);
                if !commands.is_empty() {
                    offered.push((m.seq, commands));
                }
            }
            Frame::Member { member } if member.gone => break,
            _ => {}
        }
    }
    let commands = vec!["/status".to_owned(), "/mute 1h".to_owned()];
    assert_eq!(offered, [(2, commands)]);
    assert!(state.is_bot(&id));
    assert!(
        state
            .log("c")
            .is_none_or(|l| { l.messages.iter().all(|m| state.commands_of(m).is_empty()) })
    );
}

// ------------------------------------------- sealed conversations (dm_enc)

mod sealed {
    use super::*;
    use schatter_core::dm::{Conversation, Purpose};
    use schatter_core::{Pins, Seal, State};

    const CAN: i64 = 1_700_000_000_000;

    fn now_ms() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
    }

    #[derive(Clone)]
    struct Two {
        /// Who is connected, and whom they talk to.
        ada: Identity,
        mo: Identity,
        server: Identity,
        channel: String,
    }

    impl Two {
        fn new() -> Self {
            let [ada, mo, server] = [me(), me(), me()];
            let channel = schatter_proto::dm_channel_id(server.id(), ada.id(), mo.id());
            Self {
                ada,
                mo,
                server,
                channel,
            }
        }

        fn talk(&self) -> Conversation {
            Conversation::new(&self.mo, self.server.id(), self.ada.id()).unwrap()
        }

        /// Mo as the server tells of him, with a statement signed by `by`.
        fn mo_who_can(&self, by: &Identity, server: &str) -> Value {
            let sig = by.sign(&schatter_proto::dm_key_payload(server, 1, CAN));
            json!({"id": self.mo.id(), "name": "Mo", "role": "member",
                   "dm_key": {"enc": 1, "ts": CAN, "sig": sig}})
        }

        fn ready(&self, mo: Value) -> Value {
            let mut ready = ready(self.server.id(), self.ada.id());
            ready["members"] = json!([mo]);
            ready["channels"] = json!([{"id": "c", "name": "c", "kind": "text"}]);
            ready["dms"] = json!([self.dm()]);
            ready
        }

        fn dm(&self) -> Value {
            json!({"channel": self.channel, "peer": self.mo.id(), "last_seq": 1})
        }

        /// A message in the conversation, `content` and `meta` as given,
        /// under `author`'s name and signature.
        fn message(
            &self,
            seq: i64,
            author: &Identity,
            id: &str,
            content: &str,
            meta: &str,
        ) -> Value {
            self.message_in(&self.channel, seq, author, id, content, meta)
        }

        fn message_in(
            &self,
            channel: &str,
            seq: i64,
            author: &Identity,
            id: &str,
            content: &str,
            meta: &str,
        ) -> Value {
            let sig = author.sign(&schatter_proto::message_payload_v2(
                self.server.id(),
                channel,
                id,
                CAN,
                meta,
                content,
            ));
            json!({"t": "message", "m": {"seq": seq, "id": id, "channel": channel,
                "author": author.id(), "content": content, "meta": meta, "ts": CAN,
                "at": CAN, "sig": sig}})
        }
    }

    async fn login(ws: &mut Ws, two: &Two, first: Value) {
        let hello = hear(ws).await;
        let nonce = "ab".repeat(32);
        let hers = hello["nonce"].as_str().unwrap().to_owned();
        let proof = schatter_proto::server_proof_payload(&hers, &nonce);
        let server = info(two.server.id());
        let sig = two.server.sign(&proof);
        let challenge =
            json!({"t": "challenge", "v": 1, "server": server, "nonce": nonce, "sig": sig});
        say(ws, challenge).await;
        hear(ws).await;
        say(ws, first).await;
    }

    async fn text(session: &mut Session) -> schatter_core::wire::Message {
        loop {
            match next(session).await {
                Event::Frame(Frame::Message { m }) => return m,
                Event::Closed(why) => panic!("{why:?}"),
                _ => {}
            }
        }
    }

    /// Once it was seen that he can, nothing a server says leads back into
    /// the clear: not a member without the statement, not a `ready` without
    /// him, his conversation or the feature, not the next session, which
    /// is told of the conversation. For one that is not, or is told that it
    /// is a channel, see the two tests at the end.
    #[tokio::test]
    async fn a_server_cannot_talk_anyone_back_into_the_clear() {
        let two = Two::new();
        let (ada, channel) = (two.ada.clone(), two.channel.clone());
        let pins = Pins::new();
        for round in 0..2 {
            let two = Two {
                ada: two.ada.clone(),
                mo: two.mo.clone(),
                server: two.server.clone(),
                channel: two.channel.clone(),
            };
            let bare = json!({"id": two.mo.id(), "name": "Mo", "role": "member"});
            let mut options = server(move |mut ws| async move {
                // In the second round he never says a thing.
                let first = match round {
                    0 => two.ready(two.mo_who_can(&two.mo, two.server.id())),
                    _ => two.ready(bare.clone()),
                };
                login(&mut ws, &two, first).await;
                say(&mut ws, json!({"t": "member", "member": bare})).await;
                let mut none = two.ready(bare);
                none["dms"] = json!([]);
                none["members"] = json!([]);
                say(&mut ws, none).await;
                let gone = json!({"id": two.mo.id(), "name": "Mo", "role": "member", "gone": true});
                say(&mut ws, json!({"t": "member", "member": gone})).await;
                say(
                    &mut ws,
                    json!({"t": "read", "channel": two.channel, "seq": 1}),
                )
                .await;
                let talk = Conversation::new(&two.mo, two.server.id(), two.ada.id()).unwrap();
                for what in [Purpose::Message, Purpose::Edit, Purpose::Ephemeral] {
                    let sent = hear(&mut ws).await;
                    assert!(!sent.to_string().contains("secret"), "{sent}");
                    let (id, content) = (sent["id"].as_str(), sent["content"].as_str());
                    let opened = talk.open(what, two.ada.id(), id.unwrap(), content.unwrap());
                    assert_eq!(opened.unwrap().1, "a secret", "{what:?}");
                    assert_eq!(sent["meta"], r#"{"enc":1}"#);
                }
                say(&mut ws, json!({"t": "poked", "id": "x"})).await;
                park(ws).await;
            })
            .await;
            options.pins = pins.clone();
            let (mut session, _) = Session::connect(&ada, &options).await.unwrap();
            // All that the server had to say about him has been heard.
            loop {
                if let Event::Frame(Frame::Read { .. }) = next(&mut session).await {
                    break;
                }
            }
            session.say(&channel, "a secret", None).await.unwrap();
            session.edit(&channel, MSG, "a secret", None).await.unwrap();
            session.ephemeral(&channel, "a secret", 60).await.unwrap();
            loop {
                match next(&mut session).await {
                    Event::Frame(Frame::Poked { .. }) => break,
                    Event::Closed(why) => panic!("{why:?}"),
                    _ => {}
                }
            }
        }
    }

    /// A statement somebody else signed, or one for another server, is
    /// none, and is not remembered.
    #[tokio::test]
    async fn a_statement_he_did_not_make_is_none() {
        let two = Two::new();
        let other = me();
        let forged = [
            two.mo_who_can(&other, two.server.id()),
            two.mo_who_can(&two.server, two.server.id()),
            two.mo_who_can(&two.mo, other.id()),
            json!({"id": two.mo.id(), "name": "Mo", "role": "member",
                   "dm_key": {"enc": 0, "ts": -5, "sig": "x"}}),
        ];
        for mo in forged {
            let pins = Pins::new();
            let first = two.ready(mo.clone());
            let (ada, peer) = (two.ada.clone(), two.mo.id().to_owned());
            let (key, channel) = (two.server.clone(), two.channel.clone());
            let of = Two {
                ada: ada.clone(),
                mo: two.mo.clone(),
                server: key.clone(),
                channel: channel.clone(),
            };
            let mut options = server(move |mut ws| async move {
                login(&mut ws, &of, first).await;
                say(&mut ws, json!({"t": "member", "member": mo})).await;
                let sent = hear(&mut ws).await;
                assert_eq!(sent["content"], "hello");
                say(&mut ws, json!({"t": "poked", "id": "x"})).await;
                park(ws).await;
            })
            .await;
            options.pins = pins.clone();
            let (mut session, ready) = Session::connect(&ada, &options).await.unwrap();
            let state = State::new(ready);
            assert_eq!(state.seals(&channel), Some(false));
            assert!(matches!(
                next(&mut session).await,
                Event::Frame(Frame::Member { .. })
            ));
            session.say(&channel, "hello", None).await.unwrap();
            next(&mut session).await;
            assert!(!pins.has(key.id(), &peer));
        }
    }

    /// Whatever a server or the other person makes of a sealed text, it is
    /// opened as what its author sealed or not at all, and what is not
    /// opened is never shown as a text.
    #[tokio::test]
    async fn what_does_not_open_is_not_shown_as_a_text() {
        let two = Two::new();
        let talk = two.talk();
        let id = |n: usize| format!("msg{n:017}");
        let seal = |what, author: &Identity, id: &str, text: &str| {
            talk.seal(what, author.id(), id, "", text).unwrap()
        };
        let enc = r#"{"enc":1}"#;
        let (ada, mo) = (&two.ada, &two.mo);
        let hi = |n: usize| seal(Purpose::Message, mo, &id(n), "hi");
        assert!(
            talk.seal(Purpose::Message, mo.id(), &id(12), "", "a\0b")
                .is_err()
        );
        let outsider = me();
        let mut stolen = two.message(9, mo, &id(9), &hi(9), enc);
        stolen["m"]["author"] = json!(outsider.id());
        let big = "A".repeat(60_000);
        let bad = vec![
            // Sealed under another id, as another's, as another thing.
            two.message(1, mo, &id(1), &hi(2), enc),
            two.message(
                2,
                mo,
                &id(2),
                &seal(Purpose::Message, ada, &id(2), "hi"),
                enc,
            ),
            two.message(3, mo, &id(3), &seal(Purpose::Edit, mo, &id(3), "hi"), enc),
            two.message(
                4,
                mo,
                &id(4),
                &seal(Purpose::Ephemeral, mo, &id(4), "hi"),
                enc,
            ),
            // Not sealed at all, or as nobody seals.
            two.message(5, mo, &id(5), "just a text", enc),
            two.message(6, mo, &id(6), "", enc),
            two.message(7, mo, &id(7), &big, enc),
            two.message(8, mo, &id(8), &hi(8), r#"{"enc":2}"#),
            stolen,
            two.message(
                10,
                mo,
                &id(10),
                &hi(10),
                r#"{"enc":"1","re":"msg00000000000000001"}"#,
            ),
            // Nothing but white space inside, or a NUL.
            two.message(
                11,
                mo,
                &id(11),
                &seal(Purpose::Message, mo, &id(11), " \n"),
                enc,
            ),
            two.message(
                12,
                mo,
                &id(12),
                // No honest client seals this one.
                &talk
                    .seal_with(Purpose::Message, mo.id(), &id(12), "", "a\0b", [7; 24])
                    .unwrap(),
                enc,
            ),
            // In a channel, where nobody has a key, and with the name of
            // the field written another way.
            two.message_in("c", 13, mo, &id(13), &hi(13), enc),
            two.message(14, mo, &id(14), "just a text", r#"{"\u0065nc":1}"#),
            // Beside something that does not read, and that written so too.
            two.message(15, mo, &id(15), "just a text", r#"{"enc":1,"x":"\ud800"}"#),
            two.message(16, mo, &id(16), "just a text", r#"{"\u0065nc":1,"#),
        ];
        let count = bad.len();
        let good = two.message(20, mo, &id(20), &hi(20), enc);
        // Signed by nobody: it opens, and is not a word of his.
        let mut unsigned = two.message(21, mo, &id(21), &hi(21), enc);
        unsigned["m"]["sig"] = json!("00".repeat(64));
        let first = two.ready(json!({"id": mo.id(), "name": "Mo", "role": "member"}));
        let of = Two {
            ada: two.ada.clone(),
            mo: two.mo.clone(),
            server: two.server.clone(),
            channel: two.channel.clone(),
        };
        let pins = Pins::new();
        let mut options = server(move |mut ws| async move {
            login(&mut ws, &of, first).await;
            for frame in bad {
                say(&mut ws, frame).await;
            }
            say(&mut ws, unsigned).await;
            hear(&mut ws).await;
            say(&mut ws, good).await;
            park(ws).await;
        })
        .await;
        options.pins = pins.clone();
        let (mut session, ready) = Session::connect(&two.ada, &options).await.unwrap();
        let mut state = State::new(ready);
        for n in 0..count {
            let m = text(&mut session).await;
            assert_eq!((m.seal, m.content.as_str()), (Seal::Shut, ""), "{n}");
            let answered = (n == 9).then(|| r#"{"re":"msg00000000000000001"}"#.to_owned());
            assert_eq!(m.meta, answered, "{n}");
            state.apply(&Frame::Message { m });
        }
        let m = text(&mut session).await;
        assert!(!m.verified && m.seal == Seal::Open);
        assert!(!pins.has(two.server.id(), two.mo.id()), "nobody signed one");
        session.request(Request::Active).await.unwrap();
        let m = text(&mut session).await;
        assert!(m.verified && m.seal == Seal::Open);
        assert_eq!(m.content, "hi");
        assert!(pins.has(two.server.id(), two.mo.id()));
        for m in &state.log(&two.channel).unwrap().messages {
            assert!(m.content.is_empty());
        }
    }

    /// An edit does not say whose message it is. One that opens as the
    /// other's is not taken for this one's, and a frame that never came
    /// through a session is not kept as a text.
    #[tokio::test]
    async fn an_edit_opens_for_the_message_it_is_of() {
        let two = Two::new();
        let talk = two.talk();
        let enc = r#"{"enc":1}"#;
        let (mo, ada) = (&two.mo, &two.ada);
        let sealed =
            |by: &Identity, text: &str| talk.seal(Purpose::Edit, by.id(), MSG, "", text).unwrap();
        let edited = |by: &Identity, content: &str, ts: i64| {
            let sig = by.sign(&schatter_proto::edit_payload(
                two.server.id(),
                &two.channel,
                MSG,
                ts,
                enc,
                content,
            ));
            json!({"t": "edited", "channel": two.channel, "id": MSG, "content": content,
                   "meta": enc, "edit": {"ts": ts, "sig": sig}})
        };
        let first = talk
            .seal(Purpose::Message, mo.id(), MSG, "", "one")
            .unwrap();
        let frames = vec![
            two.message(1, mo, MSG, &first, enc),
            edited(mo, &sealed(mo, "two"), CAN + 1),
            // Hers, of his message; his, sealed as hers; and what it was
            // sealed as the first time.
            edited(ada, &sealed(ada, "not mine"), CAN + 2),
            edited(mo, &sealed(ada, "not mine"), CAN + 3),
            edited(mo, &first, CAN + 4),
            edited(mo, &sealed(mo, "three"), CAN + 5),
        ];
        let ready_frame = two.ready(two.mo_who_can(mo, two.server.id()));
        let of = Two {
            ada: two.ada.clone(),
            mo: two.mo.clone(),
            server: two.server.clone(),
            channel: two.channel.clone(),
        };
        let raw = frames[1].to_string();
        let options = server(move |mut ws| async move {
            login(&mut ws, &of, ready_frame).await;
            for frame in frames {
                say(&mut ws, frame).await;
            }
            park(ws).await;
        })
        .await;
        let (mut session, ready) = Session::connect(&two.ada, &options).await.unwrap();
        let mut state = State::new(ready);
        let mut seen = Vec::new();
        for _ in 0..6 {
            let Event::Frame(frame) = next(&mut session).await else {
                panic!()
            };
            state.apply(&frame);
            let m = &state.log(&two.channel).unwrap().messages[0];
            seen.push((m.content.clone(), m.seal, m.verified));
        }
        let of = |text: &str, seal, verified| (text.to_owned(), seal, verified);
        assert_eq!(
            seen,
            [
                of("one", Seal::Open, true),
                of("two", Seal::Open, true),
                of("", Seal::Shut, false),
                of("", Seal::Shut, true),
                of("", Seal::Shut, true),
                of("three", Seal::Open, true),
            ]
        );
        state.apply(&Frame::parse(&raw).unwrap());
        let m = &state.log(&two.channel).unwrap().messages[0];
        assert_eq!(m.content, "three", "older than what is there");
    }

    /// The same for an ephemeral message: a list of files that is not that
    /// of what was sealed, or is no list.
    #[tokio::test]
    async fn an_ephemeral_message_that_does_not_open_says_nothing() {
        use schatter_core::ephemeral;
        let two = Two::new();
        let talk = two.talk();
        let mo = two.mo.clone();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let h = "ab".repeat(32);
        let inner = json!({"files": [{"n": "a", "s": 3, "h": h, "m": "x"}]}).to_string();
        let eph = |n: usize, inner: &str, outer: Value| {
            let id = format!("eph{n:017}");
            let content = talk
                .seal(Purpose::Ephemeral, mo.id(), &id, inner, "psst")
                .unwrap();
            let meta = outer.to_string();
            let sig = mo.sign(&schatter_proto::ephemeral_payload(
                two.server.id(),
                &two.channel,
                &id,
                now,
                60,
                &meta,
                &content,
            ));
            json!({"t": "eph", "e": {"id": id, "channel": two.channel, "author": mo.id(),
                "ts": now, "ttl": 60, "content": content, "meta": meta, "sig": sig, "at": now}})
        };
        let one = |s: u64| json!({"s": s, "h": h});
        let bad = vec![
            // Files outside that are not inside, and the other way round;
            // of another size; more than can be; and no list at all.
            eph(1, "", json!({"enc": 1, "files": [one(16_424)]})),
            eph(2, &inner, json!({"enc": 1})),
            eph(3, &inner, json!({"enc": 1, "files": [one(3)]})),
            eph(
                4,
                &inner,
                json!({"enc": 1, "files": [one(16_424), one(16_424)]}),
            ),
            eph(5, &inner, json!({"enc": 1, "files": [one(u64::MAX)]})),
            eph(6, "x", json!({"enc": 1, "files": [one(16_424)]})),
            eph(
                7,
                &inner,
                json!({"enc": 1, "files": [one(16_424)], "n": "a"}),
            ),
            eph(8, "", json!({"enc": 9})),
        ];
        let count = bad.len();
        let good = eph(9, &inner, json!({"enc": 1, "files": [one(16_424)]}));
        let first = two.ready(json!({"id": mo.id(), "name": "Mo", "role": "member"}));
        let of = Two {
            ada: two.ada.clone(),
            mo: two.mo.clone(),
            server: two.server.clone(),
            channel: two.channel.clone(),
        };
        let options = server(move |mut ws| async move {
            login(&mut ws, &of, first).await;
            for frame in bad {
                say(&mut ws, frame).await;
            }
            say(&mut ws, good).await;
            park(ws).await;
        })
        .await;
        let (mut session, _) = Session::connect(&two.ada, &options).await.unwrap();
        for n in 0..count {
            let Event::Frame(Frame::Eph { e }) = next(&mut session).await else {
                panic!("{n}")
            };
            assert_eq!((e.seal, e.content.as_str()), (Seal::Shut, ""), "{n}");
            assert!(e.meta.is_none() && e.parts.is_none());
        }
        let Event::Frame(Frame::Eph { e }) = next(&mut session).await else {
            panic!()
        };
        assert_eq!((e.seal, e.content.as_str()), (Seal::Open, "psst"));
        let listed = ephemeral::files(e.meta.as_deref()).unwrap();
        // Bytes that are not those sealed break the file and nothing else:
        // too many, too few for its size, and the right number of others.
        let zeros = vec![0u8; 16_424];
        let mut incoming = ephemeral::Incoming::of(&e, &listed);
        let broken = incoming.take(0, 0, &ephemeral::encode(&zeros));
        assert_eq!(broken, Err((0, ephemeral::Broken::NotSigned)));
        let mut incoming = ephemeral::Incoming::of(&e, &listed);
        let long = vec![0u8; 16_425];
        let broken = incoming.take(0, 0, &ephemeral::encode(&long));
        assert_eq!(broken, Err((0, ephemeral::Broken::OutOfOrder)));
    }

    /// Someone writes ephemerally before there is a conversation: a program
    /// then has one that no server told of. What is answered there is no
    /// more in the clear than anywhere else.
    #[tokio::test]
    async fn an_answer_to_someone_new_is_sealed_too() {
        let two = Two::new();
        let mut first = two.ready(two.mo_who_can(&two.mo, two.server.id()));
        first["dms"] = json!([]);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let of = Two {
            ada: two.ada.clone(),
            mo: two.mo.clone(),
            server: two.server.clone(),
            channel: two.channel.clone(),
        };
        let options = server(move |mut ws| async move {
            login(&mut ws, &of, first).await;
            // In the clear, as an older client of his would.
            let payload = schatter_proto::ephemeral_payload(
                of.server.id(),
                &of.channel,
                MSG,
                now,
                60,
                "",
                "are you there?",
            );
            let e = json!({"id": MSG, "channel": of.channel, "author": of.mo.id(), "ts": now,
                "ttl": 60, "content": "are you there?", "sig": of.mo.sign(&payload), "at": now});
            say(&mut ws, json!({"t": "eph", "e": e})).await;
            let sent = hear(&mut ws).await;
            assert!(!sent.to_string().contains("a secret"), "{sent}");
            assert_eq!(sent["meta"], r#"{"enc":1}"#);
            say(&mut ws, json!({"t": "poked", "id": "x"})).await;
            park(ws).await;
        })
        .await;
        let (mut session, _) = Session::connect(&two.ada, &options).await.unwrap();
        let Event::Frame(Frame::Eph { e }) = next(&mut session).await else {
            panic!()
        };
        assert_eq!(
            (e.seal, e.content.as_str()),
            (Seal::Plain, "are you there?")
        );
        session.say(&two.channel, "a secret", None).await.unwrap();
        assert!(matches!(
            next(&mut session).await,
            Event::Frame(Frame::Poked { .. })
        ));
    }

    /// Reads what is sent until `poked` is due: nothing in the clear, and
    /// everything opens for him.
    async fn only_sealed(ws: &mut Ws, two: &Two) {
        for what in [Purpose::Message, Purpose::Edit, Purpose::Ephemeral] {
            let sent = hear(ws).await;
            assert!(!sent.to_string().contains("secret"), "{sent}");
            let (id, content) = (sent["id"].as_str(), sent["content"].as_str());
            let opened = two
                .talk()
                .open(what, two.ada.id(), id.unwrap(), content.unwrap());
            assert_eq!(opened.expect("it opens").1, "a secret", "{what:?}");
        }
        say(ws, json!({"t": "poked", "id": "x"})).await;
    }

    /// Writes a secret in every way there is.
    async fn write(session: &Session, channel: &str) -> [schatter_core::Result<()>; 4] {
        let list = [schatter_core::ephemeral::File {
            name: "a secret".into(),
            size: 3,
            hash: schatter_core::ephemeral::hash(b"abc"),
            mime: "x".into(),
            spoiler: false,
        }];
        let data = vec![std::sync::Arc::new(b"abc".to_vec())];
        [
            session.say(channel, "a secret", None).await.map(|_| ()),
            session.edit(channel, MSG, "a secret", None).await,
            session.ephemeral(channel, "a secret", 60).await.map(|_| ()),
            // What is packed as it is would go out as it is.
            session
                .pack(channel, "msg00000000000000001", &list, data)
                .map(|p| assert_ne!(p.data()[0].len(), 3)),
        ]
    }

    /// The request as anyone can make it past [`Session::say`]: it does not
    /// go out.
    async fn past_the_seal(session: &Session, channel: &str) {
        let (channel, id) = (channel.to_owned(), MSG.to_owned());
        let (content, sig) = ("a secret".to_owned(), String::new());
        let requests = [
            Request::Send {
                channel: channel.clone(),
                id: id.clone(),
                ts: 1,
                content: content.clone(),
                meta: None,
                sig: sig.clone(),
            },
            Request::Edit {
                channel: channel.clone(),
                id: id.clone(),
                ts: 1,
                content: content.clone(),
                meta: Some(r#"{"re":"enc"}"#.into()),
                sig: sig.clone(),
            },
            Request::Eph {
                channel,
                id,
                ts: 1,
                ttl: 60,
                content,
                meta: Some(r#"{"enc":1,"x":"\ud800"}"#.into()),
                sig,
            },
        ];
        for request in requests {
            assert!(session.request(request).await.is_err());
        }
    }

    /// A program keeps its [`State`] over a lost connection, and with it a
    /// conversation nobody has written in yet, or in which all that was said
    /// is not kept. An honest server does not list those. What is written
    /// there afterwards is as sealed as before, and what is shown says so.
    #[tokio::test]
    async fn a_conversation_the_server_does_not_list_stays_sealed() {
        for ephemeral in [false, true] {
            let two = Two::new();
            let pins = Pins::new();
            let mut state: Option<State> = None;
            for round in 0..3 {
                let of = two.clone();
                let mut first = two.ready(two.mo_who_can(&two.mo, two.server.id()));
                first["dms"] = json!([]);
                let mut options = server(move |mut ws| async move {
                    login(&mut ws, &of, first).await;
                    if round == 0 && ephemeral {
                        let now = now_ms();
                        let (server, channel) = (of.server.id(), &of.channel);
                        let payload = schatter_proto::ephemeral_payload(
                            server, channel, MSG, now, 60, "", "hello?",
                        );
                        let e = json!({"id": MSG, "channel": channel, "author": of.mo.id(),
                            "ts": now, "ttl": 60, "content": "hello?",
                            "sig": of.mo.sign(&payload), "at": now});
                        say(&mut ws, json!({"t": "eph", "e": e})).await;
                    } else if round == 0 {
                        let dm = json!({"channel": of.channel, "peer": of.mo.id(), "last_seq": 0});
                        say(&mut ws, json!({"t": "dm", "dm": dm})).await;
                    }
                    only_sealed(&mut ws, &of).await;
                    park(ws).await;
                })
                .await;
                options.pins = pins.clone();
                let (mut session, ready) = Session::connect(&two.ada, &options).await.unwrap();
                match &mut state {
                    None => state = Some(State::new(ready)),
                    Some(state) => drop(state.apply(&Frame::Ready(Box::new(ready)))),
                }
                let state = state.as_mut().unwrap();
                if round == 0 {
                    match next(&mut session).await {
                        Event::Frame(Frame::Eph { e }) => state.dms.push(schatter_core::wire::Dm {
                            channel: e.channel,
                            peer: e.author,
                            last_seq: 0,
                            read_seq: None,
                            archived: None,
                        }),
                        Event::Frame(frame) => drop(state.apply(&frame)),
                        other => panic!("{other:?}"),
                    }
                }
                assert_eq!(state.dms.len(), 1);
                assert_eq!(state.seals(&two.channel), Some(true), "round {round}");
                for done in write(&session, &two.channel).await {
                    done.unwrap();
                }
                past_the_seal(&session, &two.channel).await;
                assert!(matches!(
                    next(&mut session).await,
                    Event::Frame(Frame::Poked { .. })
                ));
            }
        }
    }

    /// A server calls the conversation a channel, with or without the other
    /// person, after a lost connection and after the program was started
    /// again, and to a program that kept its list as an older one wrote it.
    /// It is taken for no channel, and nothing is written there.
    #[tokio::test]
    async fn a_conversation_is_never_a_channel() {
        for (again, listed, older) in [
            (false, true, false),
            (false, false, false),
            (true, true, false),
            (true, false, false),
            (true, true, true),
        ] {
            let two = Two::new();
            let mut pins = Pins::new();
            for round in 0..2 {
                let of = two.clone();
                let mo = two.mo_who_can(&two.mo, two.server.id());
                let mut first = two.ready(mo.clone());
                if round == 1 {
                    let bare = json!({"id": two.mo.id(), "name": "Mo", "role": "member"});
                    first["members"] = if listed { json!([bare]) } else { json!([]) };
                    first["dms"] = json!([]);
                    first["channels"] = json!([
                        {"id": "c", "name": "c", "kind": "text"},
                        {"id": two.channel, "name": "general", "kind": "text"}]);
                }
                let mut options = server(move |mut ws| async move {
                    login(&mut ws, &of, first).await;
                    let named = json!({"id": of.channel, "name": "general", "kind": "text"});
                    say(&mut ws, json!({"t": "channel", "channel": named})).await;
                    // Whatever comes: nothing of it can be read.
                    while let sent = hear(&mut ws).await
                        && !sent.is_null()
                    {
                        assert!(!sent.to_string().contains("secret"), "{sent}");
                        if sent["t"] == "active" {
                            say(&mut ws, json!({"t": "poked", "id": "x"})).await;
                        }
                    }
                })
                .await;
                if round == 1 && again {
                    let kept = pins.text();
                    let line = kept.lines().next().unwrap();
                    pins = Pins::read(if older { line } else { &kept });
                }
                options.pins = pins.clone();
                let (mut session, ready) = Session::connect(&two.ada, &options).await.unwrap();
                let mut state = State::new(ready);
                assert!(matches!(next(&mut session).await, Event::Unreadable(_)));
                let what = format!("{again} {listed} {older} {round}");
                assert!(state.channel(&two.channel).is_none(), "{what}");
                assert!(state.channel("c").is_some());
                past_the_seal(&session, &two.channel).await;
                for done in write(&session, &two.channel).await {
                    // In the same run it is known whose it is.
                    assert_eq!(done.is_ok(), round == 0 || !again, "{what}: {done:?}");
                }
                session.say("c", "for all", None).await.unwrap();
                session.request(Request::Active).await.unwrap();
                assert!(matches!(
                    next(&mut session).await,
                    Event::Frame(Frame::Poked { .. })
                ));
                // Told of it as what it is, it is one again.
                state.apply(&Frame::Dm {
                    dm: serde_json::from_value(two.dm()).unwrap(),
                });
                assert_eq!(state.seals(&two.channel), Some(true), "{what}");
            }
        }
    }

    /// With a clock that is far ahead the statement is one from the future,
    /// which a server refuses. It is made once more, under a time no server
    /// can call that, and then left.
    #[tokio::test]
    async fn a_statement_from_the_future_is_made_again_once() {
        let two = Two::new();
        for (there, least) in [
            (Value::Null, 1),
            (json!({"enc": 1, "ts": 7, "sig": "00".repeat(64)}), 8),
        ] {
            let mut first = two.ready(json!({"id": two.mo.id(), "name": "Mo", "role": "member"}));
            first["server"]["features"] = json!(["dm_enc"]);
            first["me"]["dm_key"] = there;
            let of = two.clone();
            let options = server(move |mut ws| async move {
                login(&mut ws, &of, first).await;
                for round in 0..2 {
                    let said = hear(&mut ws).await;
                    assert_eq!(said["t"], "dm_key");
                    let ts = said["ts"].as_i64().unwrap();
                    assert_eq!(ts == least, round == 1, "{said}");
                    let payload = schatter_proto::dm_key_payload(of.server.id(), 1, ts);
                    let sig = said["sig"].as_str().unwrap();
                    assert!(schatter_proto::verify(of.ada.id(), &payload, sig));
                    let no = json!({"t": "error", "code": "bad_request", "message": "x", "ref": "dm_key"});
                    say(&mut ws, no).await;
                }
                say(&mut ws, json!({"t": "poked", "id": "x"})).await;
                assert_eq!(hear(&mut ws).await["t"], "active");
                park(ws).await;
            })
            .await;
            let (mut session, _) = Session::connect(&two.ada, &options).await.unwrap();
            assert!(matches!(
                next(&mut session).await,
                Event::Frame(Frame::Poked { .. })
            ));
            session.request(Request::Active).await.unwrap();
        }
    }

    /// It is said once that this identity can, to a server that lists the
    /// feature and has no statement of it that holds. A refusal is nobody's
    /// news.
    #[tokio::test]
    async fn a_statement_is_made_once_and_its_refusal_is_not_passed_on() {
        let two = Two::new();
        let theirs = {
            let payload = schatter_proto::dm_key_payload(two.server.id(), 1, CAN);
            json!({"enc": 1, "ts": CAN, "sig": two.ada.sign(&payload)})
        };
        let forged = json!({"enc": 1, "ts": CAN, "sig": "00".repeat(64)});
        for (features, there, says) in [
            (json!(["dm_enc"]), Value::Null, true),
            (json!(["dm_enc"]), forged, true),
            (json!(["dm_enc"]), theirs, false),
            (json!([]), Value::Null, false),
        ] {
            let mut first = two.ready(json!({"id": two.mo.id(), "name": "Mo", "role": "member"}));
            first["server"]["features"] = features;
            first["me"]["dm_key"] = there;
            let of = Two {
                ada: two.ada.clone(),
                mo: two.mo.clone(),
                server: two.server.clone(),
                channel: two.channel.clone(),
            };
            let (ada, key) = (two.ada.id().to_owned(), two.server.id().to_owned());
            let options = server(move |mut ws| async move {
                login(&mut ws, &of, first.clone()).await;
                if says {
                    let said = hear(&mut ws).await;
                    assert_eq!((&said["t"], &said["enc"]), (&json!("dm_key"), &json!(1)));
                    let ts = said["ts"].as_i64().unwrap();
                    let payload = schatter_proto::dm_key_payload(&key, 1, ts);
                    assert!(schatter_proto::verify(
                        &ada,
                        &payload,
                        said["sig"].as_str().unwrap()
                    ));
                }
                let no =
                    json!({"t": "error", "code": "rate_limited", "message": "x", "ref": "dm_key"});
                say(&mut ws, no).await;
                // Still none, or so it says: it is not said again.
                say(&mut ws, first).await;
                say(&mut ws, json!({"t": "poked", "id": "x"})).await;
                assert_eq!(hear(&mut ws).await["t"], "active");
                park(ws).await;
            })
            .await;
            let (mut session, _) = Session::connect(&two.ada, &options).await.unwrap();
            assert!(matches!(
                next(&mut session).await,
                Event::Frame(Frame::Ready(_))
            ));
            assert!(matches!(
                next(&mut session).await,
                Event::Frame(Frame::Poked { .. })
            ));
            session.request(Request::Active).await.unwrap();
        }
    }
}

/// Encrypted channels, with a server that lies about them. The honest ones
/// are in `channels.rs`.
#[path = "common/hub.rs"]
mod hub;

mod channels {
    use std::time::Duration;

    use super::hub::{Person, Shared, now, two};
    use schatter_core::wire::{Access, Broken, Frame, Request, Shut};
    use schatter_core::{Event, Seal};
    use serde_json::{Value, json};

    /// What `user` is sent, and then something that is heard after it.
    async fn lied(server: &Shared, p: &mut Person, frames: &[Value]) {
        for frame in frames {
            server.lock().send_to(&p.id(), frame);
        }
        let mark = schatter_core::new_id().unwrap();
        let poked = json!({"t": "poked", "id": mark});
        server.lock().send_to(&p.id(), &poked);
        let what = frames.first().map(Value::to_string).unwrap_or_default();
        let heard = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                match p.session.as_mut().unwrap().next().await.unwrap() {
                    Event::Frame(Frame::Poked { id }) if id == mark => return,
                    Event::Frame(frame) => {
                        p.state.apply(&frame);
                        p.frames.push(frame);
                    }
                    Event::Closed(why) => panic!("{why:?}"),
                    _ => {}
                }
            }
        });
        heard.await.unwrap_or_else(|_| panic!("it hung on {what}"));
    }

    /// Whatever a server calls it, an id of 32 digits is an encrypted
    /// channel, and what comes there in the clear is not shown.
    #[tokio::test]
    async fn words_in_the_clear_are_not_shown() {
        let server = Shared::start().await;
        let (mut olivia, mut mo, c) = two(&server).await;
        let real = olivia.session().say(&c, "real", None).await.unwrap();
        mo.reads(&c, &real, "real").await;
        let id = "msg00000000000000009";
        let (ts, key) = (now(), server.key.id());
        let sig = |of: &str| olivia.me.sign(of);
        // She signed each of these. Only that they were sealed is missing.
        let m = json!({"t": "message", "m": {"seq": 90, "id": id, "channel": c,
            "author": olivia.id(), "content": "clear", "ts": ts, "at": ts,
            "sig": sig(&schatter_proto::message_payload(key, &c, id, ts, "clear"))}});
        let edit = json!({"t": "edited", "channel": c, "id": real, "content": "clear",
            "edit": {"ts": ts + 1000, "sig":
                sig(&schatter_proto::edit_payload(key, &c, &real, ts + 1000, "", "clear"))}});
        let eph = json!({"t": "eph", "e": {"id": id, "channel": c, "author": olivia.id(),
            "content": "clear", "ts": ts, "at": ts, "ttl": 60,
            "sig": sig(&schatter_proto::ephemeral_payload(key, &c, id, ts, 60, "", "clear"))}});
        let mut page = m.clone();
        page["m"]["id"] = json!("msg00000000000000008");
        let page = json!({"t": "history", "channel": c, "messages": [page["m"]]});
        let row = json!({"t": "channel", "channel": {"id": c, "name": "open to all",
            "kind": "text", "last_seq": 1, "can": ["send"]}});
        lied(&server, &mut mo, &[row, m, edit, eph, page]).await;
        assert!(!format!("{:?}", mo.state).contains("clear"));
        let m = mo
            .message(&c, id)
            .unwrap_or_else(|| panic!("{:#?}", mo.frames));
        assert_eq!((m.seal, m.shut), (Seal::Shut, Some(Shut::Form)));
        assert!(mo.frames.iter().any(|f| matches!(f, Frame::Eph { e }
            if e.seal == Seal::Shut && e.content.is_empty())));
        // Nor is anything written there in the clear after all that.
        mo.session().say(&c, "a secret", None).await.unwrap();
        lied(&server, &mut mo, &[]).await;
        olivia
            .until("it", |p| {
                p.state.log(&c).is_some_and(|l| l.messages.len() == 2)
            })
            .await;
        assert!(!format!("{:?}", server.lock().heard).contains("a secret"));
    }

    /// A message that waits to be sent again does not go under because the
    /// server makes believe that it has it.
    #[tokio::test]
    async fn what_was_written_is_not_taken_for_sent_without_ones_own_signature() {
        let server = Shared::start().await;
        let (mut olivia, mut mo, c) = two(&server).await;
        server.lock().hold(&mo.id());
        let both = [olivia.id(), mo.id()];
        let act = olivia.session().name_keepers(&c, &both).await.unwrap();
        olivia.acted(&act).await;
        let id = mo.session().say(&c, "late", None).await.unwrap();
        while !server.lock().heard.iter().any(|f| f["id"] == *id) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let m = json!({"t": "message", "m": {"seq": 90, "id": id, "channel": c,
            "author": mo.id(), "content": "", "ts": 1, "at": 1, "sig": ""}});
        server.lock().push(&mo.id(), &m);
        mo.until("the lie", |p| p.message(&c, &id).is_some()).await;
        assert!(!mo.message(&c, &id).unwrap().verified);
        server.lock().release(&mo.id());
        olivia.reads(&c, &id, "late").await;
    }

    /// Words put between others later, under a key that was over: closed
    /// where a message before them is of a later stretch, whichever page came
    /// first. And a new one under an old key is not new.
    #[tokio::test]
    async fn a_message_put_in_later_is_closed() {
        let server = Shared::start().await;
        let (mut olivia, mut mo, c) = two(&server).await;
        let old = olivia.session().say(&c, "old", None).await.unwrap();
        mo.reads(&c, &old, "old").await;
        let both = [olivia.id(), mo.id()];
        let act = olivia.session().name_keepers(&c, &both).await.unwrap();
        olivia.acted(&act).await;
        mo.until("the keeper", |p| p.of(&c).keeper).await;
        let new = olivia.session().say(&c, "new", None).await.unwrap();
        mo.reads(&c, &new, "new").await;
        let (mut first, second) = {
            let hub = server.lock();
            (hub.messages[0].clone(), hub.messages[1].clone())
        };
        mo.state.clear_log(&c);
        // The old one, as if it had been written after the new one.
        first["seq"] = json!(50);
        let page = |m: &Value| json!({"t": "history", "channel": c, "messages": [m], "more": true});
        lied(&server, &mut mo, &[page(&first)]).await;
        assert_eq!(mo.message(&c, &old).unwrap().seal, Seal::Open);
        lied(&server, &mut mo, &[page(&second)]).await;
        let m = mo.message(&c, &old).unwrap();
        assert_eq!((m.shut, m.content.as_str()), (Some(Shut::Old), ""));
        assert_eq!(mo.message(&c, &new).unwrap().content, "new");
        // Handed out again as a new one.
        mo.state.clear_log(&c);
        lied(&server, &mut mo, &[json!({"t": "message", "m": first})]).await;
        assert_eq!(mo.message(&c, &old).unwrap().shut, Some(Shut::Old));
        // Under another name, or in another channel, it does not open.
        for (key, value) in [("author", mo.id()), ("id", "msg00000000000000007".into())] {
            let mut m = second.clone();
            m[key] = json!(value);
            lied(&server, &mut mo, &[page(&m)]).await;
            let m = mo.message(&c, m["id"].as_str().unwrap()).unwrap();
            assert_eq!(m.shut, Some(Shut::Damaged), "{key}");
        }
    }

    /// Whoever a server smuggles in while this device is away is named as
    /// often as it says that commits were lost, and over an end of the
    /// program between the joining and its answer. Nothing is written until
    /// a yes.
    #[tokio::test]
    async fn a_stranger_stays_one() {
        let server = Shared::start().await;
        let (mut olivia, mut mo, c) = two(&server).await;
        mo.open(&c).await;
        drop(mo.session.take());
        let mut eve = Person::new(&server, "Eve").await;
        eve.until("her device", |p| !p.state.devices.is_empty())
            .await;
        olivia.let_in(&c, &[eve.id()]).await;
        let named = || Access::Unproven {
            strangers: vec![eve.id()],
        };
        for round in 0..3 {
            server.lock().mls.forget_log(&c);
            // The program ends before he is told that his joining counts.
            server.lock().unsaid = Some("mls_commit");
            let epoch = server.lock().mls.rooms[&c].at().epoch;
            mo.again(&server, true).await;
            let until = tokio::time::Instant::now() + Duration::from_secs(5);
            while server.lock().mls.rooms[&c].at().epoch == epoch {
                assert!(tokio::time::Instant::now() < until, "he never joins");
                let _ = tokio::time::timeout(Duration::from_millis(20), mo.next()).await;
            }
            drop(mo.session.take());
            server.lock().unsaid = None;
            mo.again(&server, true).await;
            mo.access(&c, named()).await;
            let said = mo.session().say(&c, "a secret", None).await.unwrap();
            assert_eq!(mo.refused(&said).await, "enc_closed", "{round}");
            // The group goes on without him.
            drop(mo.session.take());
            let keepers = match round % 2 {
                0 => vec![olivia.id(), eve.id()],
                _ => vec![olivia.id()],
            };
            let act = olivia.session().name_keepers(&c, &keepers).await.unwrap();
            olivia.acted(&act).await;
        }
        mo.again(&server, false).await;
        mo.access(&c, named()).await;
        mo.session().accept(&c, &[eve.id()]).await.unwrap();
        mo.open(&c).await;
        let said = mo.session().say(&c, "fine", None).await.unwrap();
        eve.reads(&c, &said, "fine").await;
    }

    /// A channel that is gone without a signed word of who ended it is
    /// missing, and its keys stay; an older word of somebody's is none.
    #[tokio::test]
    async fn a_channel_that_goes_missing_is_said_to() {
        let server = Shared::start().await;
        let (olivia, mut mo, c) = two(&server).await;
        let said = olivia.session().say(&c, "kept", None).await.unwrap();
        mo.reads(&c, &said, "kept").await;
        let (key, id) = (server.key.id(), "act0000000000000001");
        let act = |ts: i64, text: Value| {
            let text = text.to_string();
            let sig = olivia
                .me
                .sign(&schatter_proto::act_payload(key, id, ts, &text));
            json!({"user": olivia.id(), "id": id, "ts": ts, "act": text, "sig": sig})
        };
        let list = |people: &[String]| {
            let people: Vec<String> = people.iter().map(|u| format!("u:{u}")).collect();
            json!({"k": "acl_set", "channel": c, "perm": "view", "subjects": people})
        };
        let hour = 60 * 60 * 1000;
        let mut forged = act(now(), json!({"k": "channel_delete", "id": c}));
        forged["sig"] = json!("00".repeat(64));
        let listed = server.lock().heard.len();
        assert!(listed > 0);
        for lie in [
            Value::Null,
            forged,
            // From before he came: every list of then lacks him.
            act(now() - hour, list(&[olivia.id()])),
            act(now(), list(&[olivia.id(), mo.id()])),
            act(now(), json!({"k": "channel_delete", "id": "c5".repeat(16)})),
            act(now(), json!({"k": "channel_update", "id": c, "name": "x"})),
            act(now(), json!({"k": "leave"})),
            act(now(), json!({"k": "kick", "user": olivia.id()})),
        ] {
            let gone = json!({"t": "mls_gone", "channel": c, "act": lie});
            lied(&server, &mut mo, &[gone]).await;
            let missing: Vec<_> = mo.state.missing().cloned().collect();
            assert_eq!(missing.len(), 1, "{lie}");
            assert_eq!(missing[0].name, "plans");
            assert!(mo.state.channel(&c).is_none());
            // What is written there now goes nowhere.
            let said = mo.session().say(&c, "x", None).await.unwrap();
            assert_eq!(mo.refused(&said).await, "enc_closed");
            // It is there again after all.
            mo.again(&server, false).await;
            mo.open(&c).await;
            assert_eq!(mo.state.missing().count(), 0);
        }
        // A `ready` without it, and a server that lists no such thing any
        // more, also after the program was started again.
        let me = mo.id();
        let ready = json!({"t": "ready", "me": {"id": me, "name": "x", "role": "member"},
            "server": {"id": key, "name": "Hub", "features": ["mls"]}, "channels": []});
        lied(&server, &mut mo, &[ready]).await;
        assert_eq!(mo.state.missing().count(), 1);
        server.lock().serves = false;
        mo.again(&server, true).await;
        mo.until("missing", |p| p.state.missing().count() == 1)
            .await;
        server.lock().serves = true;
        mo.again(&server, true).await;
        mo.open(&c).await;
        mo.page(&c).await;
        mo.reads(&c, &said, "kept").await;
        // Let go of by its person, it is no longer said.
        lied(
            &server,
            &mut mo,
            &[json!({"t": "channel_deleted", "id": c})],
        )
        .await;
        mo.session().forget_channel(&c).await.unwrap();
        mo.until("let go", |p| p.state.missing().count() == 0).await;
        assert!(matches!(mo.of(&c).access, Access::Closed { why: Some(_) }));
    }

    /// Whoever leaves signs the list without themselves. One the server made
    /// shorter would take others out in their name.
    #[tokio::test]
    async fn a_list_that_lacks_somebody_is_not_signed() {
        let server = Shared::start().await;
        let (_olivia, mut mo, c) = two(&server).await;
        server.lock().hold(&mo.id());
        let act = mo.session().leave_channel(&c).await.unwrap();
        while !server.lock().heard.iter().any(|f| f["t"] == "acl_get") {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let short = json!({"t": "acl", "channel": c,
            "lists": {"view": [format!("u:{}", mo.id())]}});
        server.lock().push(&mo.id(), &short);
        assert_eq!(mo.refused(&act).await, "enc_not_now");
        assert!(!server.lock().heard.iter().any(|f| f["id"] == *act));
        server.lock().release(&mo.id());
        let act = mo.session().leave_channel(&c).await.unwrap();
        mo.acted(&act).await;
    }

    /// "A new device uses your identity" is said of a device its person signed
    /// for, once, and of no other.
    #[tokio::test]
    async fn a_new_device_is_one_its_person_signed_for() {
        let server = Shared::start().await;
        let (olivia, mut mo, _) = two(&server).await;
        let device = |by: &schatter_core::Identity, of: &str, n: u8| {
            let key = format!("{n:064x}");
            let text = schatter_proto::device_payload(server.key.id(), &key, "web", 5);
            json!({"user": of, "key": key, "kind": "web", "ts": 5,
                "sig": by.sign(&text), "package": "00".repeat(32)})
        };
        let live = |device: &Value, gone: bool| {
            let mut frame = device.clone();
            frame["t"] = json!("mls_device");
            frame["gone"] = json!(gone);
            frame
        };
        let listed =
            |devices: &[&Value]| json!({"t": "mls_ready", "devices": devices, "channels": []});
        let (me, her) = (mo.id(), olivia.id());
        let forged = device(&olivia.me, &me, 1);
        let hers = device(&olivia.me, &her, 2);
        let (one, two) = (device(&mo.me, &me, 3), device(&mo.me, &me, 4));
        let frames = [
            listed(&[&forged, &hers]),
            live(&forged, false),
            live(&hers, false),
            listed(&[&one]),
            live(&one, false),
            live(&two, false),
            live(&two, true),
            live(&two, false),
            listed(&[]),
            listed(&[&one, &two, &forged]),
        ];
        mo.frames.clear();
        lied(&server, &mut mo, &frames).await;
        mo.again(&server, true).await;
        lied(&server, &mut mo, &[listed(&[&one, &two])]).await;
        let told: Vec<String> = mo
            .frames
            .iter()
            .filter_map(|f| match f {
                Frame::Encrypted(news) => match &**news {
                    schatter_core::wire::News::Devices { new, .. } => Some(new.clone()),
                    _ => None,
                },
                _ => None,
            })
            .flatten()
            .collect();
        assert_eq!(told, [&one, &two].map(|d| d["key"].as_str().unwrap()));
        assert_eq!(mo.state.devices.len(), 3);
    }

    /// The action that took somebody out does not do so again once they were
    /// let in anew, however soon that was.
    #[tokio::test]
    async fn a_removal_counts_once() {
        let server = Shared::start().await;
        let (mut olivia, mut mo, c) = two(&server).await;
        let him = [mo.id()];
        let act = olivia.session().take_out(&c, &him).await.unwrap();
        olivia.acted(&act).await;
        mo.until("closed", |p| p.state.channel(&c).is_none()).await;
        assert_eq!(mo.state.missing().count(), 0);
        let signed = server.lock().heard.iter().find_map(|f| {
            let of = f["act"]["id"] == *act;
            of.then(|| f["act"].clone())
        });
        let mut signed = signed.unwrap();
        signed["user"] = json!(olivia.id());
        olivia.let_in(&c, &him).await;
        mo.people(&c, 2).await;
        let again = json!({"t": "mls_gone", "channel": c, "act": signed});
        lied(&server, &mut mo, &[again]).await;
        assert_eq!(mo.state.missing().count(), 1);
        // His place in the group was not given up for it.
        mo.again(&server, false).await;
        mo.people(&c, 2).await;
    }

    /// A server that answers everything written with "too late", names epochs
    /// that never come and gives the same page for ever is asked so often and
    /// no more.
    #[tokio::test]
    async fn a_server_cannot_make_a_client_go_in_circles() {
        let server = Shared::start().await;
        let (mut olivia, mut mo, c) = two(&server).await;
        let first = olivia.session().say(&c, "x", None).await.unwrap();
        mo.reads(&c, &first, "x").await;
        // It is read up to there, and the pages lead nowhere.
        let read = Request::Read {
            channel: c.clone(),
            seq: 1,
        };
        mo.session().request(read).await.unwrap();
        mo.until("read", |p| {
            p.frames.iter().any(|f| matches!(f, Frame::Read { .. }))
        })
        .await;
        drop(mo.session.take());
        for _ in 0..3 {
            first_reads(&mut olivia, &c).await;
        }
        server.lock().circles = true;
        server.lock().heard.clear();
        mo.again(&server, false).await;
        mo.open(&c).await;
        let stale = |epoch: u64| {
            json!({"t": "mls_stale", "channel": c, "generation": 1, "epoch": epoch,
                "mark": "ab".repeat(16)})
        };
        for n in 0..50 {
            lied(&server, &mut mo, &[stale(9 + n)]).await;
        }
        mo.session().say(&c, "late", None).await.unwrap();
        for n in 0..50 {
            lied(&server, &mut mo, &[stale(n)]).await;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        let hub = server.lock();
        let count = |t: &str| hub.heard.iter().filter(|f| f["t"] == *t).count();
        assert!(count("history") <= 4, "{}", count("history"));
        assert!(count("mls_log") <= 60, "{}", count("mls_log"));
        assert!(count("send") <= 2, "{}", count("send"));
        drop(hub);
        assert!(!format!("{:?}", server.lock().heard).contains("late\""));
    }

    async fn first_reads(olivia: &mut Person, c: &str) {
        let id = olivia.session().say(c, "y", None).await.unwrap();
        olivia.reads(c, &id, "y").await;
    }

    /// Changes nobody may make, and bytes that are none: nothing is written
    /// under what they lead to, and the session goes on.
    #[tokio::test]
    async fn a_change_that_is_none_closes_the_channel_and_no_more() {
        let server = Shared::start().await;
        let (_olivia, mut mo, c) = two(&server).await;
        let epoch = server.lock().mls.rooms[&c].at().epoch;
        let commit = json!({"t": "mls_commit", "channel": c, "generation": 1, "epoch": epoch,
            "commit": "AAECAwQF"});
        lied(&server, &mut mo, &[commit]).await;
        mo.until("broken", |p| {
            matches!(
                p.of(&c).access,
                Access::Broken {
                    why: Broken::Split | Broken::Rules
                } | Access::Waiting { .. }
            )
        })
        .await;
        let _ = mo.session().say(&c, "a secret", None).await;
        lied(&server, &mut mo, &[]).await;
        assert!(server.lock().messages.is_empty());
        // A connection later it is as it was.
        mo.again(&server, false).await;
        mo.open(&c).await;
        let said = mo.session().say(&c, "fine", None).await.unwrap();
        mo.reads(&c, &said, "fine").await;
    }

    /// Every frame of an honest life, damaged and out of place, thousands of
    /// them, and channels by the hundred: the session stays, what it holds
    /// has an end, and nothing it then says is in the clear.
    #[tokio::test]
    async fn damaged_frames_of_groups_end_nothing() {
        let server = Shared::start().await;
        server.lock().record = Some(Vec::new());
        let (mut olivia, mut mo, c) = two(&server).await;
        mo.again(&server, true).await;
        mo.open(&c).await;
        for p in [&mut olivia, &mut mo] {
            first_reads(p, &c).await;
        }
        let honest = server.lock().record.take().unwrap();
        let kinds: std::collections::BTreeSet<&str> =
            honest.iter().filter_map(|f| f["t"].as_str()).collect();
        assert!(kinds.len() >= 6, "{kinds:?}");
        let mut seed = 0x5eed_u64;
        let mut below = |n: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % n.max(1)
        };
        let mut lies = Vec::new();
        for n in 0..3000 {
            let mut frame = honest[below(honest.len())].clone();
            // Every tenth as it was: an honest frame at another time.
            if n % 10 != 0 {
                let Value::Object(map) = &mut frame else {
                    continue;
                };
                let keys: Vec<String> = map.keys().filter(|k| *k != "t").cloned().collect();
                let key = &keys[below(keys.len())];
                let value = map.get_mut(key).unwrap();
                *value = match (&*value, below(4)) {
                    (Value::String(text), 0..3) if !text.is_empty() => {
                        let at = below(text.len());
                        let with = ["A", "", "=", "zz"][below(4)];
                        let (left, right) = text.split_at(at);
                        json!(format!("{left}{with}{}", right.get(1..).unwrap_or("")))
                    }
                    (Value::Number(_), k) => json!([0_u64, 1, 2, u64::from(u32::MAX)][k]),
                    (_, 0) => json!([]),
                    (_, 1) => json!({}),
                    (value, _) => value.clone(),
                };
            }
            lies.push(frame);
        }
        for some in lies.chunks(50) {
            lied(&server, &mut mo, some).await;
        }
        let rows: Vec<Value> = (0..300)
            .map(|n| json!({"t": "mls_state", "channel": format!("{n:032x}"), "generation": 1, "epoch": 0,
                "mark": "ab".repeat(16)}))
            .collect();
        lied(&server, &mut mo, &rows).await;
        let _ = mo.session().say(&c, "a secret", None).await;
        lied(&server, &mut mo, &[]).await;
        assert!(!format!("{:?}", server.lock().heard).contains("a secret"));
        // And after all of it an honest connection brings it back.
        mo.again(&server, false).await;
        mo.open(&c).await;
        let said = mo.session().say(&c, "fine", None).await.unwrap();
        olivia.reads(&c, &said, "fine").await;
    }
}
