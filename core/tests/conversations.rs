//! How far a conversation goes and how far it was read, kept up from what
//! comes: between two people on the real server, and as a server that lies
//! would have it.

// Tests may end on what they did not expect; the code they test may not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{Client, join, wait, with_owner};
use schatter_core::State;
use schatter_core::wire::{Dm, Frame, Ready, Request};
use serde_json::json;

/// The next frame `pick` takes, which `state` takes in as well.
async fn take(state: &mut State, client: &mut Client, pick: impl Fn(&Frame) -> bool) {
    let frame = wait(client, |f| pick(f).then(|| f.clone())).await;
    assert!(state.apply(&frame).channels, "{frame:?}");
}

fn only(state: &State) -> &Dm {
    assert_eq!(state.dms.len(), 1);
    &state.dms[0]
}

fn unread(dm: &Dm) -> bool {
    dm.read_seq.is_none_or(|read| read < dm.last_seq)
}

#[tokio::test]
async fn a_conversation_moves_with_what_is_said_and_read_in_it() {
    let (server, olivia, mut hers, ready) = with_owner().await;
    let mut her = State::new(ready);
    let (gus, mut his, ready) = join(&server, &mut hers, "Gus").await;
    let mut him = State::new(ready.clone());

    let open = Request::DmOpen {
        user: olivia.id().into(),
    };
    his.request(open).await.unwrap();
    take(&mut him, &mut his, |f| matches!(f, Frame::Dm { .. })).await;
    let channel = only(&him).channel.clone();
    assert_eq!(
        (only(&him).last_seq, only(&him).peer.as_str()),
        (0, olivia.id())
    );

    // Nothing is in it, so no `ready` lists it; it stays all the same.
    him.apply(&Frame::Ready(Box::new(ready.clone())));
    assert_eq!(only(&him).channel, channel);
    // Not with someone who is no longer there.
    let mut alone = ready;
    alone.members.retain(|m| m.id == gus.id());
    let mut other = him.clone();
    other.apply(&Frame::Ready(Box::new(alone)));
    assert!(other.dms.is_empty());

    let came = |f: &Frame| matches!(f, Frame::Message { .. });
    his.say(&channel, "one", None).await.unwrap();
    take(&mut her, &mut hers, |f| matches!(f, Frame::Dm { .. })).await;
    take(&mut her, &mut hers, came).await;
    let first = only(&her).last_seq;
    assert!(first > 0 && unread(only(&her)));

    // Read: told back, and no longer unread.
    let read = |seq| Request::Read {
        channel: channel.clone(),
        seq,
    };
    hers.request(read(first)).await.unwrap();
    take(&mut her, &mut hers, |f| matches!(f, Frame::Read { .. })).await;
    assert!(!unread(only(&her)));

    // Put away, until the next message brings it back. The server says no
    // more of it than the message.
    let away = Request::DmArchive {
        channel: channel.clone(),
        on: true,
        seq: Some(first),
    };
    hers.request(away).await.unwrap();
    take(&mut her, &mut hers, |f| matches!(f, Frame::Dm { .. })).await;
    assert!(only(&her).archived());
    his.say(&channel, "two", None).await.unwrap();
    take(&mut her, &mut hers, came).await;
    assert!(only(&her).last_seq > first);
    assert!(!only(&her).archived() && unread(only(&her)));
}

#[test]
fn a_server_moves_a_conversation_by_what_is_in_it_and_no_other() {
    let (me, peer) = ("a".repeat(64), "b".repeat(64));
    let ready: Ready = serde_json::from_value(json!({
        "me": {"id": me, "name": "Me", "role": "member"},
        "server": {"id": "s", "name": "S"},
        "dms": [{"channel": "d", "peer": peer, "last_seq": 5, "read_seq": 5}],
    }))
    .unwrap();
    let mut state = State::new(ready);
    let message = |channel: &str, seq: i64| Frame::Message {
        m: serde_json::from_value(json!({
            "seq": seq, "id": format!("m{seq}"), "channel": channel, "author": peer,
            "content": "x", "ts": 0, "at": 0, "sig": "",
        }))
        .unwrap(),
    };
    // An older one does not take it back, one of elsewhere is not its own.
    state.apply(&message("d", 2));
    state.apply(&message("e", 9));
    assert_eq!(only(&state).last_seq, 5);
    for seq in [i64::MAX, i64::MIN] {
        state.apply(&message("d", seq));
        assert_eq!(only(&state).last_seq, i64::MAX);
        let read = Frame::Read {
            channel: "d".into(),
            seq,
        };
        assert!(state.apply(&read).channels);
        assert_eq!(only(&state).read_seq, Some(seq));
    }
    let elsewhere = Frame::Read {
        channel: "e".into(),
        seq: 1,
    };
    assert!(!state.apply(&elsewhere).any());
}
