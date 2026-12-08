//! The core against a real server: logging in, writing, and every kind of
//! frame the server answers with.

// Tests may end on what they did not expect; the code they test may not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{Client, channel, join, start, start_with, wait, with_owner};
use schatter_core::wire::{Action, ChannelKind, Frame, Request, Role};
use schatter_core::{Error, Event, Identity, Options, Session, verify};

#[tokio::test]
async fn logging_in_and_being_refused() {
    let (server, olivia, mut owner, ready) = with_owner().await;
    assert_eq!(ready.me.role, Role::Owner);
    assert_eq!(ready.me.id, olivia.id());
    assert_eq!(ready.me.name, "Olivia");
    assert_eq!(ready.server.id, owner.server_id());
    assert!(ready.server.has("act"));
    assert!(ready.server.limits.content >= 1000);

    // Nobody gets in without an invite, and the refusal says so.
    let mallory = Identity::generate("Mallory").unwrap();
    let refused = Session::connect(&mallory, &server.options()).await;
    assert!(
        matches!(&refused, Err(Error::Refused { code, .. }) if code == "invite_required"),
        "{refused:?}"
    );
    let mut options = server.options();
    options.claim = Some("wrong-token".into());
    let refused = Session::connect(&mallory, &options).await;
    assert!(
        matches!(&refused, Err(Error::Refused { code, .. }) if code == "forbidden"),
        "{refused:?}"
    );

    // With an invite, in; and the owner sees them arrive.
    let (mo, _mo_session, ready) = join(&server, &mut owner, "Mo").await;
    assert_eq!(ready.me.role, Role::Member);
    assert_eq!(ready.members.len(), 2);
    let arrived = wait(&mut owner, |f| match f {
        Frame::Member { member } if member.id == mo.id() => Some(member.clone()),
        _ => None,
    })
    .await;
    assert!(arrived.online);

    // A member comes back without an invite, from the same identity as
    // the file the web client would have exported.
    let again = Identity::import(&mo.export()).unwrap();
    let (_s, ready) = Session::connect(&again, &server.options()).await.unwrap();
    assert_eq!(ready.me.id, mo.id());
}

#[tokio::test]
async fn a_server_is_its_key() {
    let (server, olivia, owner, _ready) = with_owner().await;
    let id = owner.server_id().to_owned();

    // The same server again: fine.
    let mut options = server.options();
    options.expect_server = Some(id.clone());
    Session::connect(&olivia, &options).await.unwrap();

    // Another key at this address than last time: refused before the
    // server is told who is asking.
    let other = Identity::generate("").unwrap();
    options.expect_server = Some(other.id().to_owned());
    let refused = Session::connect(&olivia, &options).await;
    assert_eq!(
        refused.err(),
        Some(Error::ServerChanged {
            expected: other.id().to_owned(),
            found: id,
        })
    );
}

#[tokio::test]
async fn what_is_written_arrives_signed() {
    let (server, olivia, mut owner, ready) = with_owner().await;
    let general = channel(&ready, ChannelKind::Text);
    let (mo, mut mo_session, _) = join(&server, &mut owner, "Mo").await;

    // A message, to both, with a signature that holds.
    let id = owner.say(&general, "hello\nworld", None).await.unwrap();
    for session in [&mut owner, &mut mo_session] {
        let m = wait(session, |f| match f {
            Frame::Message { m } => Some(m.clone()),
            _ => None,
        })
        .await;
        assert_eq!(
            (m.id.as_str(), m.content.as_str()),
            (id.as_str(), "hello\nworld")
        );
        assert_eq!(m.author, olivia.id());
        assert!(m.verified);
    }

    // With meta next to it.
    let meta = format!(r#"{{"reply":"{id}"}}"#);
    let reply = mo_session.say(&general, "hi", Some(&meta)).await.unwrap();
    let m = wait(&mut owner, |f| match f {
        Frame::Message { m } if m.id == reply => Some(m.clone()),
        _ => None,
    })
    .await;
    assert_eq!(m.meta.as_deref(), Some(meta.as_str()));
    assert!(m.verified);

    // An edit: the frame does not name the author, so the keeper of the
    // message checks it.
    owner
        .edit(&general, &id, "hello again", None)
        .await
        .unwrap();
    let (content, edit) = wait(&mut mo_session, |f| match f {
        Frame::Edited {
            id: edited,
            content,
            edit,
            ..
        } if *edited == id => Some((content.clone(), edit.clone())),
        _ => None,
    })
    .await;
    let server_id = owner.server_id().to_owned();
    assert!(verify::edited(
        &server_id,
        olivia.id(),
        &general,
        &id,
        &content,
        None,
        &edit
    ));
    assert!(!verify::edited(
        &server_id,
        mo.id(),
        &general,
        &id,
        &content,
        None,
        &edit
    ));
    assert!(!verify::edited(
        &server_id,
        olivia.id(),
        &general,
        &id,
        "other words",
        None,
        &edit
    ));

    // A reaction, and who reacted.
    mo_session.react(&general, &id, "👍", true).await.unwrap();
    wait(&mut owner, |f| match f {
        Frame::Reaction {
            user,
            emoji,
            on: true,
            ..
        } if user == mo.id() && emoji == "👍" => Some(()),
        _ => None,
    })
    .await;
    owner
        .request(Request::ReactionsGet { id: id.clone() })
        .await
        .unwrap();
    let items = wait(&mut owner, |f| match f {
        Frame::Reactions { items, .. } => Some(items.clone()),
        _ => None,
    })
    .await;
    assert_eq!(items.len(), 1);
    assert!(verify::reaction_item(&server_id, &general, &id, &items[0]));

    // History comes back checked, the edited message by its edit.
    mo_session
        .request(Request::History {
            channel: general.clone(),
            before: None,
            after: None,
            around: None,
            limit: None,
        })
        .await
        .unwrap();
    let messages = wait(&mut mo_session, |f| match f {
        Frame::History { messages, .. } => Some(messages.clone()),
        _ => None,
    })
    .await;
    assert_eq!(messages.len(), 2);
    assert!(messages.iter().all(|m| m.verified));
    assert_eq!(messages[0].content, "hello again");
    assert!(messages[0].edit.is_some());
    assert_eq!(messages[0].reactions[0].e, "👍");

    // A deletion says who deleted, and they signed it.
    owner.delete(&general, &reply).await.unwrap();
    let (by, verified) = wait(&mut mo_session, |f| match f {
        Frame::Deleted {
            id, by, verified, ..
        } if *id == reply => Some((by.clone(), *verified)),
        _ => None,
    })
    .await;
    assert_eq!(by, olivia.id());
    assert!(verified);

    // What the server refuses comes back as an error that names the request.
    let refused = mo_session.say(&general, "   ", None).await.unwrap();
    let code = wait(&mut mo_session, |f| match f {
        Frame::Error {
            code, reference, ..
        } if reference.as_deref() == Some(&refused) => Some(code.clone()),
        _ => None,
    })
    .await;
    assert_eq!(code, "bad_request");
}

#[tokio::test]
async fn ephemeral_messages_and_their_files_pass_through() {
    use schatter_core::ephemeral::{self, Incoming, Piece};
    let (server, olivia, mut owner, ready) = with_owner().await;
    let general = channel(&ready, ChannelKind::Text);
    assert!(ready.server.has("eph"));
    let most = ready.server.limits.eph_piece;
    assert!(ready.server.limits.eph_files >= 1024 * 1024 && most >= 1024);
    let (_mo, mut mo_session, _) = join(&server, &mut owner, "Mo").await;

    let data: Vec<u8> = (0..most + 1000).map(|i| (i * 7 % 251) as u8).collect();
    let file = ephemeral::File {
        name: ephemeral::file_name("key/.bin"),
        size: data.len() as u64,
        hash: ephemeral::hash(&data),
        mime: "application/octet-stream".into(),
        spoiler: false,
    };
    let id = owner
        .ephemeral(
            &general,
            "the code is 4711",
            std::slice::from_ref(&file),
            60,
        )
        .await
        .unwrap();
    let (to, relay) = wait(&mut owner, |f| match f {
        Frame::EphSent {
            id: sent,
            to,
            relay,
        } if *sent == id => Some((*to, *relay)),
        _ => None,
    })
    .await;
    assert_eq!((to, relay), (1, true));
    let e = wait(&mut mo_session, |f| match f {
        Frame::Eph { e } => Some(e.clone()),
        _ => None,
    })
    .await;
    assert_eq!(
        (e.author.as_str(), e.content.as_str()),
        (olivia.id(), "the code is 4711")
    );
    let files = ephemeral::files(e.meta.as_deref()).unwrap();
    assert_eq!(files, vec![file]);

    // One piece at a time, each when the last was passed on.
    for (at, piece) in [(0, &data[..most]), (most, &data[most..])] {
        owner.eph_piece(&id, 0, at as u64, piece).await.unwrap();
        wait(&mut owner, |f| {
            matches!(f, Frame::EphAck { id: acked } if *acked == id).then_some(())
        })
        .await;
    }
    let mut incoming = Incoming::new(&files);
    let whole = loop {
        let (file, at, piece) = wait(&mut mo_session, |f| match f {
            Frame::EphPiece { file, at, data, .. } => Some((*file, *at, data.clone())),
            _ => None,
        })
        .await;
        match incoming.take(file, at, &piece).unwrap() {
            Piece::More => {}
            Piece::Whole { data, .. } => break data,
        }
    };
    assert_eq!(whole, data);

    // A transfer the sender stops ends for those who wait.
    let id = owner.ephemeral(&general, "", &files, 60).await.unwrap();
    wait(&mut mo_session, |f| {
        matches!(f, Frame::Eph { .. }).then_some(())
    })
    .await;
    owner.eph_cancel(&id).await.unwrap();
    let reason = wait(&mut mo_session, |f| match f {
        Frame::EphEnd { id: ended, reason } if *ended == id => Some(reason.clone()),
        _ => None,
    })
    .await;
    assert_eq!(reason, "gone");

    // What a server would refuse is not sent.
    assert!(owner.ephemeral(&general, "x", &[], 5).await.is_err());
    assert!(owner.ephemeral("a\nb", "x", &[], 60).await.is_err());
    assert!(owner.eph_piece(&id, 0, 0, &[]).await.is_err());
}

#[tokio::test]
async fn what_would_break_a_signature_is_not_sent() {
    let (_server, _olivia, owner, ready) = with_owner().await;
    let general = channel(&ready, ChannelKind::Text);
    // A line break anywhere but in the text would shift what is signed.
    for refused in [
        owner.say("chan\nnel", "x", None).await.err(),
        owner.say(&general, "x", Some("{\n}")).await.err(),
        owner.edit(&general, "id\n", "x", None).await.err(),
        owner.react(&general, "id", "a\nb", true).await.err(),
        owner.delete(&general, "id\r").await.err(),
        owner.poke("someone\n", "x").await.err(),
        owner.poke("someone", "two\nlines").await.err(),
        owner.poke("someone", &"x".repeat(101)).await.err(),
        owner.poke("someone", "\u{202e}gnp.exe").await.err(),
    ] {
        assert!(matches!(refused, Some(Error::Invalid(_))), "{refused:?}");
    }
}

/// Every request the core can make is one the real server takes, and every
/// answer the real server gives is one the core reads.
#[tokio::test]
async fn every_frame_both_ways() {
    let (server, olivia, mut owner, ready) = with_owner().await;
    let general = channel(&ready, ChannelKind::Text);
    let (mo, mut mo_session, _) = join(&server, &mut owner, "Mo").await;
    let user = mo.id().to_owned();

    // Actions: confirmed with `acted`, and told to everyone they concern.
    let acted = owner
        .act(&Action::ChannelCreate {
            name: "plans".into(),
            kind: ChannelKind::Text,
            view: None,
        })
        .await
        .unwrap();
    let plans = wait(&mut owner, |f| match f {
        Frame::Channel { channel } if channel.name == "plans" => Some(channel.clone()),
        _ => None,
    })
    .await;
    // What may be done in it comes with everything else, sent again.
    wait(&mut owner, |f| match f {
        Frame::Ready(ready) => ready
            .channels
            .iter()
            .any(|c| c.id == plans.id && c.can("send"))
            .then_some(()),
        _ => None,
    })
    .await;
    wait(&mut owner, |f| {
        matches!(f, Frame::Acted { id } if *id == acted).then_some(())
    })
    .await;
    owner
        .act(&Action::ChannelUpdate {
            id: plans.id.clone(),
            name: None,
            topic: Some("what next".into()),
            position: None,
        })
        .await
        .unwrap();
    // A changed channel is told by sending everything again.
    wait(&mut mo_session, |f| match f {
        Frame::Ready(ready) => ready
            .channels
            .iter()
            .any(|c| c.id == plans.id && c.topic == "what next")
            .then_some(()),
        _ => None,
    })
    .await;
    owner
        .act(&Action::GroupCreate {
            name: "crew".into(),
            color: Some("#336699".into()),
        })
        .await
        .unwrap();
    owner
        .act(&Action::ServerUpdate {
            name: Some("Harbour".into()),
            invites_by: None,
        })
        .await
        .unwrap();
    let name = wait(&mut mo_session, |f| match f {
        Frame::Server { server } => Some(server.name.clone()),
        _ => None,
    })
    .await;
    assert_eq!(name, "Harbour");
    // The owner says he is a program, and everyone hears it; a bot is
    // given no role; then the owner takes it back.
    for on in [true, false] {
        owner
            .act(&Action::Bot {
                user: user.clone(),
                on,
            })
            .await
            .unwrap();
        wait(&mut mo_session, |f| match f {
            Frame::Member { member } if member.id == user && member.bot == on => Some(()),
            _ => None,
        })
        .await;
        if on {
            let id = owner
                .act(&Action::Role {
                    user: user.clone(),
                    role: Role::Mod,
                })
                .await
                .unwrap();
            let refused = wait(&mut owner, |f| match f {
                Frame::Error {
                    code, reference, ..
                } if reference.as_deref() == Some(id.as_str()) => Some(code.clone()),
                _ => None,
            })
            .await;
            assert_eq!(refused, "bad_request");
        }
    }
    owner
        .act(&Action::Role {
            user: user.clone(),
            role: Role::Mod,
        })
        .await
        .unwrap();
    // What Mo may see changed: he is sent everything again.
    let again = wait(&mut mo_session, |f| match f {
        Frame::Ready(ready) if ready.me.role == Role::Mod => Some(ready.clone()),
        _ => None,
    })
    .await;
    assert_eq!(again.groups.len(), 1);
    owner
        .act(&Action::ChannelDelete {
            id: plans.id.clone(),
        })
        .await
        .unwrap();
    wait(&mut mo_session, |f| {
        matches!(f, Frame::ChannelDeleted { id } if *id == plans.id).then_some(())
    })
    .await;

    // Questions and their answers.
    let msg = owner.say(&general, "one", None).await.unwrap();
    wait(&mut owner, |f| {
        matches!(f, Frame::Message { .. }).then_some(())
    })
    .await;
    owner
        .request(Request::MessagesGet {
            channel: general.clone(),
            ids: vec![msg.clone()],
        })
        .await
        .unwrap();
    let got = wait(&mut owner, |f| match f {
        Frame::Messages { messages, .. } => Some(messages.clone()),
        _ => None,
    })
    .await;
    assert!(got[0].verified);

    owner.request(Request::InviteList).await.unwrap();
    let invites = wait(&mut owner, |f| match f {
        Frame::Invites { invites } => Some(invites.clone()),
        _ => None,
    })
    .await;
    assert_eq!(invites[0].created_by, olivia.id());

    owner.request(Request::BansGet).await.unwrap();
    wait(&mut owner, |f| {
        matches!(f, Frame::Bans { bans } if bans.is_empty()).then_some(())
    })
    .await;

    owner
        .request(Request::AuditGet {
            before: None,
            limit: Some(50),
        })
        .await
        .unwrap();
    let entries = wait(&mut owner, |f| match f {
        Frame::Audit { entries, .. } => Some(entries.clone()),
        _ => None,
    })
    .await;
    assert!(entries.len() >= 5);
    // Every action in the log was signed by its actor.
    assert!(
        entries.iter().all(|e| e.verified == Some(true)),
        "{entries:?}"
    );

    owner
        .request(Request::MemberInfo { user: user.clone() })
        .await
        .unwrap();
    let info = wait(&mut owner, |f| match f {
        Frame::MemberInfo { info } => Some(info.clone()),
        _ => None,
    })
    .await;
    assert_eq!(info.invited_by.as_deref(), Some(olivia.id()));

    owner
        .request(Request::PresenceGet { user: user.clone() })
        .await
        .unwrap();
    let presence = wait(&mut owner, |f| match f {
        Frame::Presence { presence } => Some(presence.clone()),
        _ => None,
    })
    .await;
    assert_eq!(presence.devices, 1);

    owner
        .request(Request::MembersGet {
            ids: vec![user.clone()],
        })
        .await
        .unwrap();
    wait(&mut owner, |f| {
        matches!(f, Frame::Members { .. }).then_some(())
    })
    .await;

    owner
        .request(Request::AclGet {
            channel: general.clone(),
        })
        .await
        .unwrap();
    wait(&mut owner, |f| matches!(f, Frame::Acl { .. }).then_some(())).await;

    owner
        .request(Request::FilesList {
            channel: general.clone(),
        })
        .await
        .unwrap();
    wait(&mut owner, |f| {
        matches!(f, Frame::Files { .. }).then_some(())
    })
    .await;

    owner
        .request(Request::Read {
            channel: general.clone(),
            seq: 1,
        })
        .await
        .unwrap();
    wait(&mut owner, |f| {
        matches!(f, Frame::Read { seq: 1, .. }).then_some(())
    })
    .await;

    owner
        .request(Request::NotifySet {
            scope: "server".into(),
            level: Some("mentions".into()),
        })
        .await
        .unwrap();
    wait(&mut owner, |f| {
        matches!(f, Frame::Notify { .. }).then_some(())
    })
    .await;

    owner
        .request(Request::SetName { name: "Liv".into() })
        .await
        .unwrap();
    wait(&mut mo_session, |f| {
        matches!(f, Frame::Member { member } if member.name == "Liv").then_some(())
    })
    .await;

    owner.request(Request::Active).await.unwrap();

    // Conversations between two.
    owner
        .request(Request::DmOpen { user: user.clone() })
        .await
        .unwrap();
    let dm = wait(&mut owner, |f| match f {
        Frame::Dm { dm } => Some(dm.clone()),
        _ => None,
    })
    .await;
    assert_eq!(dm.peer, user);
    assert_eq!(
        dm.channel,
        schatter_proto::dm_channel_id(owner.server_id(), olivia.id(), &user)
    );
    owner.say(&dm.channel, "between us", None).await.unwrap();
    let m = wait(&mut mo_session, |f| match f {
        Frame::Message { m } if m.channel == dm.channel => Some(m.clone()),
        _ => None,
    })
    .await;
    assert!(m.verified);

    // A poke: to the one it names, signed for them, and confirmed.
    let poke = owner.poke(&user, "over here").await.unwrap();
    let (from, text) = wait(&mut mo_session, |f| match f {
        Frame::Poke { from, id, text, .. } if *id == poke => Some((from.clone(), text.clone())),
        _ => None,
    })
    .await;
    assert_eq!((from.as_str(), text.as_str()), (olivia.id(), "over here"));
    wait(&mut owner, |f| {
        matches!(f, Frame::Poked { id } if *id == poke).then_some(())
    })
    .await;

    mo_session
        .request(Request::Block {
            user: olivia.id().into(),
            on: true,
        })
        .await
        .unwrap();
    let blocked = wait(&mut mo_session, |f| match f {
        Frame::DmSettings { blocked, .. } => Some(blocked.clone()),
        _ => None,
    })
    .await;
    assert_eq!(blocked, [olivia.id()]);
    mo_session
        .request(Request::DmPolicy {
            allow: "nobody".into(),
        })
        .await
        .unwrap();
    wait(&mut mo_session, |f| {
        matches!(f, Frame::DmSettings { dm_open: false, .. }).then_some(())
    })
    .await;

    // A file: the ticket to upload against.
    owner
        .request(Request::FileBegin {
            id: "file0000000000000001".into(),
            channel: general.clone(),
            size: 10,
            sha256: "ab".repeat(32),
        })
        .await
        .unwrap();
    let url = wait(&mut owner, |f| match f {
        Frame::FileTicket { url, .. } => Some(url.clone()),
        _ => None,
    })
    .await;
    assert!(url.starts_with("/api/upload/"), "{url}");
    owner
        .request(Request::FileCancel {
            id: "file0000000000000001".into(),
        })
        .await
        .unwrap();

    // Moderation, and leaving.
    let in_an_hour = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
        + 3_600_000;
    owner
        .act(&Action::Timeout {
            user: user.clone(),
            until: Some(in_an_hour),
            reason: None,
        })
        .await
        .unwrap();
    wait(&mut mo_session, |f| {
        matches!(f, Frame::Member { member } if member.id == user && member.muted_until.is_some())
            .then_some(())
    })
    .await;
    owner
        .act(&Action::Kick {
            user: user.clone(),
            reason: Some("test".into()),
        })
        .await
        .unwrap();
    wait(&mut owner, |f| {
        matches!(f, Frame::Member { member } if member.id == user && member.gone).then_some(())
    })
    .await;
    // Being kicked ends his session.
    loop {
        match mo_session.next().await {
            Some(Event::Closed(_)) => break,
            Some(Event::Unreadable(why)) => panic!("{why}"),
            Some(_) => {}
            None => panic!("ended without saying so"),
        }
    }
    assert_eq!(mo_session.next().await, None);
    assert_eq!(
        mo_session.say(&general, "x", None).await.err(),
        Some(Error::Closed)
    );
}

#[tokio::test]
async fn a_session_ends_when_nobody_holds_it() {
    let (server, _olivia, mut owner, _ready) = with_owner().await;
    let (mo, mo_session, _) = join(&server, &mut owner, "Mo").await;
    wait(&mut owner, |f| {
        matches!(f, Frame::Member { member } if member.id == mo.id() && member.online).then_some(())
    })
    .await;
    let handle = mo_session.handle();
    drop(mo_session.session);
    // A handle is still there: he stays.
    handle.request(Request::Active).await.unwrap();
    drop(handle);
    wait(&mut owner, |f| {
        matches!(f, Frame::Member { member } if member.id == mo.id() && !member.online)
            .then_some(())
    })
    .await;
}

#[tokio::test]
async fn addresses_nobody_answers_at() {
    let olivia = Identity::generate("Olivia").unwrap();
    // Nothing listens there.
    let server = start().await;
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let refused =
        Session::connect(&olivia, &Options::new(&format!("http://127.0.0.1:{port}"))).await;
    assert!(matches!(refused, Err(Error::Network(_))), "{refused:?}");
    // Not an address at all.
    let refused = Session::connect(&olivia, &Options::new("ftp://example.org")).await;
    assert!(matches!(refused, Err(Error::Address(_))), "{refused:?}");
    // TLS to a server that speaks none.
    let refused =
        Session::connect(&olivia, &Options::new(&format!("https://{}", server.addr))).await;
    assert!(matches!(refused, Err(Error::Network(_))), "{refused:?}");
}

/// The server's own HTTPS: its certificate is checked, and the login is
/// signed for the name it was reached by.
#[tokio::test]
async fn over_tls() {
    let server = start_with(&["--open", "--tls-self-signed"]).await;
    let olivia = Identity::generate("Olivia").unwrap();
    let address = format!("https://localhost:{}", server.addr.port());

    // A certificate nobody vouches for is refused.
    let refused = Session::connect(&olivia, &Options::new(&address)).await;
    assert!(
        matches!(&refused, Err(Error::Network(why)) if why.contains("TLS")),
        "{refused:?}"
    );

    // Trusted by hand, it is taken, for the name it was made for only.
    let pem = std::fs::read_to_string(server.dir.join("tls/cert.pem")).unwrap();
    let der = pem_to_der(&pem);
    let mut options = Options::new(&address);
    options.extra_roots = vec![der.clone()];
    let (session, ready) = Session::connect(&olivia, &options).await.unwrap();
    assert_eq!(ready.me.id, olivia.id());
    let general = channel(&ready, ChannelKind::Text);
    let mut client = common::Client::from(session);
    let id = client.say(&general, "over TLS", None).await.unwrap();
    let m = wait(&mut client, |f| match f {
        Frame::Message { m } if m.id == id => Some(m.clone()),
        _ => None,
    })
    .await;
    assert!(m.verified);

    // What is no certificate is not trusted, and says so.
    let mut options = Options::new(&address);
    options.extra_roots = vec![b"not a certificate".to_vec()];
    let refused = Session::connect(&olivia, &options).await;
    assert!(matches!(refused, Err(Error::Network(_))), "{refused:?}");
}

fn pem_to_der(pem: &str) -> Vec<u8> {
    use base64::Engine;
    let body: String = pem.lines().filter(|l| !l.starts_with("-----")).collect();
    base64::engine::general_purpose::STANDARD
        .decode(body)
        .unwrap()
}

#[tokio::test]
async fn games_are_played_at_a_table_until_tables_are_switched_off() {
    let (server, olivia, mut owner, ready) = with_owner().await;
    let general = channel(&ready, ChannelKind::Text);
    let (mo, mut mo_session, ready) = join(&server, &mut owner, "Mo").await;
    let table = "table000000000001";

    // A new server has tables off, and can switch them.
    assert!(!ready.server.has("table"));
    assert!(ready.server.has("table_switch"));
    mo_session.table_join(table, &general).await.unwrap();
    let refused = wait(&mut mo_session, |f| match f {
        Frame::Error {
            code, reference, ..
        } => Some((code.clone(), reference.clone())),
        _ => None,
    })
    .await;
    assert_eq!(refused, ("tables_off".into(), Some(table.into())));
    // A member may not switch them on.
    let id = mo_session.act(&Action::Tables { on: true }).await.unwrap();
    let refused = wait(&mut mo_session, |f| match f {
        Frame::Error {
            code, reference, ..
        } if reference.as_deref() == Some(id.as_str()) => Some(code.clone()),
        _ => None,
    })
    .await;
    assert_eq!(refused, "forbidden");

    // The owner does; everyone hears of it.
    let id = owner.act(&Action::Tables { on: true }).await.unwrap();
    wait(&mut owner, |f| match f {
        Frame::Acted { id: done } if *done == id => Some(()),
        _ => None,
    })
    .await;
    let info = wait(&mut mo_session, |f| match f {
        Frame::Server { server } => Some(server.clone()),
        _ => None,
    })
    .await;
    assert!(info.has("table"));

    // Both sit down; each is told who sits there, in order.
    owner.table_join(table, &general).await.unwrap();
    let seats = |f: &Frame| match f {
        Frame::Table { id, users, .. } if id == "table000000000001" => Some(users.clone()),
        _ => None,
    };
    assert_eq!(wait(&mut owner, seats).await, [olivia.id()]);
    mo_session.table_join(table, &general).await.unwrap();
    let both = vec![olivia.id().to_owned(), mo.id().to_owned()];
    assert_eq!(wait(&mut owner, seats).await, both);
    assert_eq!(wait(&mut mo_session, seats).await, both);

    // What one sends reaches both, decoded, with the sender the server
    // names.
    owner.table_send(table, b"break").await.unwrap();
    mo_session.table_send(table, &[0u8; 4096]).await.unwrap();
    for client in [&mut owner, &mut mo_session] {
        let data = |f: &Frame| match f {
            Frame::TableData { from, bytes, .. } => Some((from.clone(), bytes.clone())),
            _ => None,
        };
        assert_eq!(
            wait(client, data).await,
            (olivia.id().to_owned(), b"break".to_vec())
        );
        assert_eq!(
            wait(client, data).await,
            (mo.id().to_owned(), vec![0u8; 4096])
        );
    }

    // Mo gets up and comes back.
    mo_session.table_leave(table).await.unwrap();
    assert_eq!(wait(&mut owner, seats).await, [olivia.id()]);
    mo_session.table_join(table, &general).await.unwrap();
    assert_eq!(wait(&mut mo_session, seats).await, both);
    assert_eq!(wait(&mut owner, seats).await, both);

    // Switched off mid-game: the table is over for both, and the server
    // says it has no tables.
    let id = owner.act(&Action::Tables { on: false }).await.unwrap();
    wait(&mut owner, |f| match f {
        Frame::Acted { id: done } if *done == id => Some(()),
        _ => None,
    })
    .await;
    for client in [&mut owner, &mut mo_session] {
        assert!(wait(client, seats).await.is_empty());
        wait(client, |f| match f {
            Frame::Server { server } if !server.has("table") => Some(()),
            _ => None,
        })
        .await;
    }
    owner.table_send(table, b"more").await.unwrap();
    let refused = wait(&mut owner, |f| match f {
        Frame::Error { code, .. } => Some(code.clone()),
        _ => None,
    })
    .await;
    assert_eq!(refused, "tables_off");
}

// fix-06: TLS 1.3 only (R09-8). Every Schatter server speaks only 1.3; an
// answer in 1.2, with a certificate the client trusts, is still refused.
#[tokio::test]
async fn tls_older_than_1_3_is_refused() {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};

    // The server only makes the certificate; another speaks 1.2 with it.
    let made = start_with(&["--open", "--tls-self-signed"]).await;
    let pem = std::fs::read_to_string(made.dir.join("tls/cert.pem")).unwrap();
    let der = pem_to_der(&pem);
    let chain = vec![CertificateDer::from(der.clone())];
    let key = PrivateKeyDer::from_pem_file(made.dir.join("tls/key.pem")).unwrap();
    let provider = std::sync::Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS12])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(std::sync::Arc::new(config));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (done, agreed) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let _ = done.send(acceptor.accept(tcp).await.is_ok());
    });

    let olivia = Identity::generate("Olivia").unwrap();
    let mut options = Options::new(&format!("https://localhost:{port}"));
    options.extra_roots = vec![der];
    let refused = Session::connect(&olivia, &options).await;
    assert!(
        matches!(&refused, Err(Error::Network(why)) if why.contains("TLS")),
        "{refused:?}"
    );
    assert!(!agreed.await.unwrap(), "a TLS 1.2 connection came up");
}

#[tokio::test]
async fn a_bot_sends_a_panel_and_changes_it_by_an_edit() {
    use schatter_core::panel::{Block, Button, Status};
    use schatter_core::{Panel, State};

    let (server, olivia, mut owner, ready) = with_owner().await;
    assert!(ready.server.has("panel"));
    let general = channel(&ready, ChannelKind::Text);
    let (harbour, mut bot, _) = join(&server, &mut owner, "Harbour").await;
    let (_mo, mut mo, _) = join(&server, &mut owner, "Mo").await;
    let panel = |state: Status, text: &str| {
        Panel::new()
            .fields([("Branch", "main"), ("Took", "3 min")])
            .status(state, text)
            .buttons([
                Button::new("retry", "Retry"),
                Button::danger("stop", "Stop"),
            ])
            .choice("target", "Target", [("linux", "Linux"), ("mac", "Mac")])
    };

    // Not yet a bot: the server says so.
    let busy = panel(Status::Busy, "Building");
    let id = bot
        .say_panel(&general, "Build of main", &busy)
        .await
        .unwrap();
    let why = wait(&mut bot, |f| match f {
        Frame::Error {
            message, reference, ..
        } if reference.as_deref() == Some(id.as_str()) => Some(message.clone()),
        _ => None,
    })
    .await;
    assert_eq!(why, "Only a bot sends a panel.");

    owner
        .act(&Action::Bot {
            user: harbour.id().to_owned(),
            on: true,
        })
        .await
        .unwrap();
    // Whoever looks on, with what the server says of its members.
    let (watching, ready) = Session::connect(&olivia, &server.options()).await.unwrap();
    let mut watching: Client = watching.into();
    let mut state = State::new(ready);
    assert!(state.is_bot(harbour.id()));

    // Sent, and drawn from what came back.
    let id = bot
        .say_panel(&general, "Build of main", &busy)
        .await
        .unwrap();
    let frame = wait(&mut watching, |f| match f {
        Frame::Message { m } if m.id == id => Some(f.clone()),
        _ => None,
    })
    .await;
    state.apply(&frame);
    let m = state
        .log(&general)
        .unwrap()
        .messages
        .last()
        .unwrap()
        .clone();
    assert!(m.verified);
    assert_eq!(state.panel(&m), Some(busy));

    // Changed by a signed edit.
    let done = panel(Status::Done, "Built");
    bot.edit_panel(&general, &id, "Build of main: done", &done)
        .await
        .unwrap();
    let frame = wait(&mut watching, |f| match f {
        Frame::Edited { id: edited, .. } if *edited == id => Some(f.clone()),
        _ => None,
    })
    .await;
    state.apply(&frame);
    let m = state
        .log(&general)
        .unwrap()
        .messages
        .last()
        .unwrap()
        .clone();
    assert!(m.verified);
    let drawn = state.panel(&m).unwrap();
    assert_eq!(drawn, done);
    assert!(matches!(
        drawn.blocks[1],
        Block::Status {
            state: Status::Done,
            ..
        }
    ));

    // What the server would refuse is not sent.
    let twice = Panel::new().buttons([Button::new("a", "A"), Button::new("a", "B")]);
    assert!(matches!(
        bot.say_panel(&general, "Twice", &twice).await,
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        bot.say_panel(&general, " ", &done).await,
        Err(Error::Invalid(_))
    ));

    // Someone who is no bot is refused, however the panel was made.
    let id = mo
        .say(&general, "Mine", Some(&done.to_meta().unwrap()))
        .await
        .unwrap();
    let why = wait(&mut mo, |f| match f {
        Frame::Error {
            message, reference, ..
        } if reference.as_deref() == Some(id.as_str()) => Some(message.clone()),
        _ => None,
    })
    .await;
    assert_eq!(why, "Only a bot sends a panel.");

    // The mark goes: the panel is no longer drawn, the text stands.
    owner
        .act(&Action::Bot {
            user: harbour.id().to_owned(),
            on: false,
        })
        .await
        .unwrap();
    let frame = wait(&mut watching, |f| match f {
        Frame::Member { member } if member.id == harbour.id() => Some(f.clone()),
        _ => None,
    })
    .await;
    state.apply(&frame);
    let m = state
        .log(&general)
        .unwrap()
        .messages
        .last()
        .unwrap()
        .clone();
    assert_eq!(state.panel(&m), None);
    assert_eq!(m.content, "Build of main: done");
}

/// An admin's invite for a bot lets a program in marked as one, says who
/// added it, and anyone may ask what it reads.
#[tokio::test]
async fn a_bot_comes_in_by_an_invite_for_one() {
    let (server, olivia, mut owner, ready) = with_owner().await;
    assert!(ready.server.has("bot_invite"));
    let general = channel(&ready, ChannelKind::Text);
    owner
        .act(&Action::BotInvite {
            expires_in: Some(600),
        })
        .await
        .unwrap();
    let code = wait(&mut owner, |f| match f {
        Frame::Invite { code } => Some(code.clone()),
        _ => None,
    })
    .await;
    owner.request(Request::InviteList).await.unwrap();
    let invites = wait(&mut owner, |f| match f {
        Frame::Invites { invites } => Some(invites.clone()),
        _ => None,
    })
    .await;
    assert!(
        invites
            .iter()
            .any(|i| i.code == code && i.bot && i.max_uses == Some(1))
    );
    let harbour = Identity::generate("Harbour").unwrap();
    let mut options = server.options();
    options.invite = Some(code);
    let (bot, ready) = Session::connect(&harbour, &options).await.unwrap();
    assert!(ready.me.bot);
    assert_eq!(ready.me.bot_by.as_deref(), Some(olivia.id()));
    assert!(ready.me.bot_at.is_some());
    let mut bot: common::Client = bot.into();
    bot.request(Request::BotReads {
        user: harbour.id().to_owned(),
    })
    .await
    .unwrap();
    let reads = wait(&mut bot, |f| match f {
        Frame::BotReads { channels, .. } => Some(channels.clone()),
        _ => None,
    })
    .await;
    assert!(reads.contains(&general));
}

#[tokio::test]
async fn a_press_goes_to_the_bot_signed_and_the_bot_knows_what_was_pressed() {
    use schatter_core::panel::{Button, Status};
    use schatter_core::press::Pressed;
    use schatter_core::{Panel, State};

    let (server, _olivia, mut owner, ready) = with_owner().await;
    assert!(ready.server.has("press"));
    let general = channel(&ready, ChannelKind::Text);
    let (harbour, first, _) = join(&server, &mut owner, "Harbour").await;
    let (mo_id, mut mo, _) = join(&server, &mut owner, "Mo").await;
    owner
        .act(&Action::Bot {
            user: harbour.id().to_owned(),
            on: true,
        })
        .await
        .unwrap();
    // The bot as it comes back marked, keeping what it is told.
    let (bot, ready) = Session::connect(&harbour, &server.options()).await.unwrap();
    let mut bot: Client = bot.into();
    let mut state = State::new(ready);
    assert!(state.is_bot(harbour.id()));
    let panel = Panel::new()
        .status(Status::Idle, "Ready")
        .buttons([Button::new("retry", "Retry")])
        .choice("target", "Target", [("linux", "Linux"), ("mac", "Mac")]);
    let id = bot.say_panel(&general, "Build", &panel).await.unwrap();
    let frame = wait(&mut bot, |f| match f {
        Frame::Message { m } if m.id == id => Some(f.clone()),
        _ => None,
    })
    .await;
    state.apply(&frame);

    // A button: the bot is told, signed, and knows it is its own.
    let press = mo.press(&general, &id, "retry").await.unwrap();
    let to = wait(&mut mo, |f| match f {
        Frame::PressSent { id, to } if *id == press => Some(*to),
        _ => None,
    })
    .await;
    // Both connections of the bot took it.
    assert_eq!(to, 2);
    let (from, pressed) = wait(&mut bot, |f| match f {
        Frame::Press {
            channel,
            msg,
            button,
            from,
            ..
        } => Some((from.clone(), state.press(channel, msg, button))),
        _ => None,
    })
    .await;
    assert_eq!(from, mo_id.id());
    assert!(matches!(pressed, Some(Pressed::Button(b)) if b.id == "retry"));

    // An option of the choice.
    mo.press(&general, &id, "mac").await.unwrap();
    let pressed = wait(&mut bot, |f| match f {
        Frame::Press {
            channel,
            msg,
            button,
            ..
        } => Some(state.press(channel, msg, button)),
        _ => None,
    })
    .await;
    assert!(
        matches!(&pressed, Some(Pressed::Option { choice, option }) if choice == "target" && option.id == "mac"),
        "{pressed:?}"
    );

    // What the panel does not hold is refused, as a message not there.
    let press = mo.press(&general, &id, "target").await.unwrap();
    let code = wait(&mut mo, |f| match f {
        Frame::Error {
            code, reference, ..
        } if reference.as_deref() == Some(press.as_str()) => Some(code.clone()),
        _ => None,
    })
    .await;
    assert_eq!(code, "not_found");

    // The bot gone: nobody took it.
    drop(bot);
    drop(first);
    loop {
        let press = mo.press(&general, &id, "retry").await.unwrap();
        let to = wait(&mut mo, |f| match f {
            Frame::PressSent { id, to } if *id == press => Some(*to),
            _ => None,
        })
        .await;
        if to == 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

#[tokio::test]
async fn a_kept_panel_with_progress_is_asked_for_followed_and_let_go() {
    use schatter_core::panel::{Block, Progress, Status};
    use schatter_core::{Panel, State};

    let (server, olivia, mut owner, ready) = with_owner().await;
    assert!(ready.server.has("progress"));
    assert!(ready.server.has("kept"));
    let general = channel(&ready, ChannelKind::Text);
    let (tuner, mut bot, _) = join(&server, &mut owner, "Tuner").await;
    owner
        .act(&Action::Bot {
            user: tuner.id().to_owned(),
            on: true,
        })
        .await
        .unwrap();
    let (watching, ready) = Session::connect(&olivia, &server.options()).await.unwrap();
    let mut watching: Client = watching.into();
    let mut state = State::new(ready);
    assert!(state.is_bot(tuner.id()));

    // Playing, counted on by each client's clock from `since`.
    let since = 1_765_000_000_000;
    let playing = Panel::new()
        .status(Status::Busy, "Playing in Lounge")
        .progress(Progress::running(30, 200, since));
    let id = bot.say_panel(&general, "Low Tide", &playing).await.unwrap();
    wait(&mut watching, |f| match f {
        Frame::Message { m } if m.id == id => Some(()),
        _ => None,
    })
    .await;

    // The bot keeps nothing, its own least of all.
    // (`Client::keep` keeps a frame; the request is the handle's.)
    let refused = bot.handle().keep(&general, &id, true).await.unwrap();
    let code = wait(&mut bot, |f| match f {
        Frame::Error {
            code, reference, ..
        } if reference.as_deref() == Some(refused.as_str()) => Some(code.clone()),
        _ => None,
    })
    .await;
    assert_eq!(code, "forbidden");

    // Kept by the owner: everyone who may view the channel is told.
    owner.handle().keep(&general, &id, true).await.unwrap();
    let frame = wait(&mut watching, |f| match f {
        Frame::Kept { channel, .. } if *channel == general => Some(f.clone()),
        _ => None,
    })
    .await;
    state.apply(&frame);
    let kept = state.kept(&general);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].0.id, id);
    assert_eq!(kept[0].1, playing);
    let progress = *kept[0].1.progress_block().unwrap();
    assert_eq!(progress.at_time(since + 10_500), 40);

    // Paused by an edit: the kept panel follows it.
    let paused = Panel::new()
        .status(Status::Idle, "Paused")
        .progress(Progress::new(95, 200));
    bot.edit_panel(&general, &id, "Low Tide", &paused)
        .await
        .unwrap();
    let frame = wait(&mut watching, |f| match f {
        Frame::Edited { id: edited, .. } if *edited == id => Some(f.clone()),
        _ => None,
    })
    .await;
    state.apply(&frame);
    let kept = state.kept(&general);
    assert_eq!(kept[0].1, paused);
    assert!(matches!(kept[0].1.blocks[1], Block::Progress(p) if p.at_time(i64::MAX) == 95));

    // Asked for again, as after a reconnect: the same, in its newest edit.
    let mut fresh = State::new(state_ready(&olivia, &server).await.1);
    watching.ask_kept(&general).await.unwrap();
    let frame = wait(&mut watching, |f| match f {
        Frame::Kept { channel, .. } if *channel == general => Some(f.clone()),
        _ => None,
    })
    .await;
    fresh.apply(&frame);
    assert_eq!(fresh.kept(&general)[0].1, paused);

    // Let go.
    owner.handle().keep(&general, &id, false).await.unwrap();
    let frame = wait(&mut watching, |f| match f {
        Frame::Kept { channel, .. } if *channel == general => Some(f.clone()),
        _ => None,
    })
    .await;
    state.apply(&frame);
    assert!(state.kept(&general).is_empty());

    // A progress goes only where the server lists it; one the server would
    // refuse is not sent at all.
    let twice = Panel::new()
        .progress(Progress::new(0, 10))
        .progress(Progress::new(0, 10));
    assert!(matches!(
        bot.say_panel(&general, "Twice", &twice).await,
        Err(Error::Invalid(_))
    ));
}

/// A second connection's `ready`, for a state built afresh.
async fn state_ready(
    who: &schatter_core::Identity,
    server: &common::TestServer,
) -> (Session, schatter_core::wire::Ready) {
    Session::connect(who, &server.options()).await.unwrap()
}

#[tokio::test]
async fn a_bot_declares_commands_and_a_command_reaches_it_typed() {
    use schatter_core::State;
    use schatter_core::command::{Command, Kind, Run, Value};
    use schatter_core::panel::Choosable;

    let (server, _olivia, mut owner, ready) = with_owner().await;
    assert!(ready.server.has("commands"));
    let general = channel(&ready, ChannelKind::Text);
    let (harbour, mut bot, _) = join(&server, &mut owner, "Harbour").await;
    let (mo_id, mut mo, mo_ready) = join(&server, &mut owner, "Mo").await;
    let list = vec![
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
        Command::new("ping", "Say pong"),
    ];

    // Not yet a bot: the server says so.
    bot.set_commands(&list).await.unwrap();
    let why = wait(&mut bot, |f| match f {
        Frame::Error { message, .. } => Some(message.clone()),
        _ => None,
    })
    .await;
    assert_eq!(why, "Only a bot declares commands.");

    owner
        .act(&Action::Bot {
            user: harbour.id().to_owned(),
            on: true,
        })
        .await
        .unwrap();
    // Whoever looks on hears of the mark, and keeps what it knows.
    let mut state = State::new(mo_ready);
    let marked = wait(&mut mo, |f| match f {
        Frame::Member { member } if member.id == harbour.id() && member.bot => Some(f.clone()),
        _ => None,
    })
    .await;
    state.apply(&marked);
    let ts = bot.set_commands(&list).await.unwrap();
    let ok = wait(&mut bot, |f| match f {
        Frame::CommandsOk { ts } => Some(*ts),
        _ => None,
    })
    .await;
    assert_eq!(ok, ts);

    // Asked for, checked and read.
    mo.bot_commands(&general).await.unwrap();
    let bots = wait(&mut mo, |f| match f {
        Frame::BotCommands { bots, .. } => Some(bots.clone()),
        _ => None,
    })
    .await;
    assert_eq!(bots.len(), 1);
    assert_eq!(bots[0].bot, harbour.id());
    assert_eq!(bots[0].list, list);

    // Run, received by the bot as the message it is, and typed by it.
    let wanted = Run::new(harbour.id(), "deploy")
        .with("target", Value::Str("live".into()))
        .with("who", Value::Str(mo_id.id().to_owned()));
    let id = mo.run(&general, &wanted, "/deploy live").await.unwrap();
    let frame = wait(&mut bot, |f| match f {
        Frame::Message { m } if m.id == id => Some(f.clone()),
        _ => None,
    })
    .await;
    let Frame::Message { m } = &frame else {
        unreachable!()
    };
    let run = Run::of(m, harbour.id(), &list).expect("a run that fits");
    assert_eq!(run.choice("target"), Some("live"));
    assert_eq!(run.member("who"), Some(mo_id.id()));
    // Whoever looks on draws it as a command of a bot marked now.
    let seen = wait(&mut mo, |f| match f {
        Frame::Message { m } if m.id == id => Some(f.clone()),
        _ => None,
    })
    .await;
    state.apply(&seen);
    let m = state
        .log(&general)
        .unwrap()
        .messages
        .last()
        .unwrap()
        .clone();
    assert_eq!(state.command(&m), Some(wanted));

    // What does not fit is refused by the server.
    let wrong = Run::new(harbour.id(), "deploy").with("target", Value::Str("moon".into()));
    let id = mo.run(&general, &wrong, "/deploy moon").await.unwrap();
    let why = wait(&mut mo, |f| match f {
        Frame::Error {
            message, reference, ..
        } if reference.as_deref() == Some(id.as_str()) => Some(message.clone()),
        _ => None,
    })
    .await;
    assert_eq!(why, "Invalid command.");
    // What the server would refuse in any list is not sent.
    let broken = Run::new("not a key", "deploy");
    assert!(matches!(
        mo.run(&general, &broken, "/x").await,
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        bot.set_commands(&[Command::new("Ping", "x")]).await,
        Err(Error::Invalid(_))
    ));
}
