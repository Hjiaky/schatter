//! The example bot, as its binary, against a real server: it joins by an
//! invite, is marked a bot by the owner, answers when named with a panel
//! and changes it from busy to done; a press of each of its buttons and of
//! its choice edits the panel and names who pressed, and what one person
//! stopped another cannot undo; and it comes back with its key without an
//! invite.

// Tests may end on what they did not expect; the code they test may not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Duration;

use clap::Parser;
use schatter_core::panel::{Block, Button, Status};
use schatter_core::wire::{Action, ChannelKind, Frame, Message};
use schatter_core::{Event, Identity, Options, Panel, Session, State};
use schatter_server::Server;
use schatter_server::config::Config;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The bot's process, ended with the test however the test ends.
struct Bot(Child);

impl Drop for Bot {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn bot(addr: SocketAddr, key: &Path, invite: Option<&str>) -> Bot {
    let mut command = Command::new(env!("CARGO_BIN_EXE_schatter-example-bot"));
    command
        .arg("--server")
        .arg(format!("http://{addr}"))
        .arg("--key")
        .arg(key)
        .arg("--name")
        .arg("Harbour");
    if let Some(invite) = invite {
        command.arg("--invite").arg(invite);
    }
    Bot(command.spawn().unwrap())
}

/// Takes frames into `state` until `pick` finds something in one.
async fn until<T>(
    session: &mut Session,
    state: &mut State,
    mut pick: impl FnMut(&Frame, &State) -> Option<T>,
) -> T {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            match session.next().await.expect("session ended") {
                Event::Frame(frame) => {
                    state.apply(&frame);
                    if let Some(found) = pick(&frame, state) {
                        return found;
                    }
                }
                Event::Closed(why) => panic!("closed: {why:?}"),
                _ => {}
            }
        }
    })
    .await
    .expect("timed out")
}

/// The message `id` as `state` keeps it.
fn kept(state: &State, channel: &str, id: &str) -> Message {
    state
        .log(channel)
        .unwrap()
        .messages
        .iter()
        .find(|m| m.id == id)
        .unwrap()
        .clone()
}

fn status(panel: &Panel) -> Option<Status> {
    panel.blocks.iter().find_map(|b| match b {
        Block::Status { state, .. } => Some(*state),
        _ => None,
    })
}

/// Names the bot in `channel` and waits for its answer, busy and then
/// done. Returns the answer's id.
async fn ask(session: &mut Session, state: &mut State, channel: &str, harbour: &str) -> String {
    let meta = format!(r#"{{"at":["{harbour}"]}}"#);
    session
        .say(channel, "@Harbour how is the build?", Some(&meta))
        .await
        .unwrap();
    let answer = until(session, state, |f, _| match f {
        Frame::Message { m } if m.author == harbour => Some(m.id.clone()),
        _ => None,
    })
    .await;
    let m = kept(state, channel, &answer);
    assert!(m.verified);
    let panel = state.panel(&m).expect("a panel");
    assert_eq!(status(&panel), Some(Status::Busy));
    let kinds: Vec<&str> = panel
        .blocks
        .iter()
        .map(|b| match b {
            Block::Fields(_) => "fields",
            Block::Status { .. } => "status",
            Block::Buttons(items) if items.len() == 2 => "two buttons",
            Block::Buttons(_) => "buttons",
            Block::Choice(_) => "choice",
            Block::Progress(_) => "progress",
        })
        .collect();
    assert_eq!(kinds, ["fields", "status", "two buttons", "choice"]);
    assert!(!m.content.trim().is_empty());

    until(session, state, |f, _| match f {
        Frame::Edited { id, .. } if *id == answer => Some(()),
        _ => None,
    })
    .await;
    let m = kept(state, channel, &answer);
    assert!(m.verified);
    assert!(m.edit.is_some());
    assert_eq!(status(&state.panel(&m).unwrap()), Some(Status::Done));
    answer
}

/// The line of a panel's fields labelled `label`.
fn field(panel: &Panel, label: &str) -> Option<String> {
    panel.blocks.iter().find_map(|b| match b {
        Block::Fields(rows) => rows
            .iter()
            .find(|r| r.label == label)
            .map(|r| r.value.clone()),
        _ => None,
    })
}

/// `presser` presses `button` of the answer `id`; the press reaches the
/// bot, and `owner` sees the edit it answers with. Returns the panel then.
#[allow(clippy::too_many_arguments)]
async fn press(
    presser: &mut Session,
    owner: &mut Session,
    state: &mut State,
    channel: &str,
    id: &str,
    button: &str,
    names: &str,
) -> Panel {
    let press = presser.press(channel, id, button).await.unwrap();
    let to = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            match presser.next().await.expect("session ended") {
                Event::Frame(Frame::PressSent { id, to }) if id == press => return to,
                Event::Frame(Frame::Error {
                    reference: Some(r),
                    message,
                    ..
                }) if r == press => panic!("refused: {message}"),
                _ => {}
            }
        }
    })
    .await
    .expect("timed out");
    assert_eq!(to, 1, "the bot is connected once");
    // The edit that names this press.
    until(owner, state, |f, state| match f {
        Frame::Edited { id: edited, .. } if edited == id => {
            let panel = state.panel(&kept(state, channel, id))?;
            field(&panel, "Last press")
                .is_some_and(|last| last.contains(names))
                .then_some(panel)
        }
        _ => None,
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_example_bot_answers_with_a_panel_and_is_pressed() {
    let dir = Dir(std::env::temp_dir().join(format!(
        "schatter-bot-{}",
        hex(&schatter_server::auth::random_bytes::<8>())
    )));
    std::fs::create_dir_all(&dir.0).unwrap();
    let server = Server::bind(Config::parse_from([
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        format!("--data-dir={}", dir.0.join("data").display()),
    ]))
    .await
    .unwrap();
    let addr = server.addr;
    let claim = server.claim_token.clone().unwrap();
    tokio::spawn(server.serve(std::future::pending()));

    let olivia = Identity::generate("Olivia").unwrap();
    let mut options = Options::new(&format!("http://{addr}"));
    options.claim = Some(claim);
    let (mut owner, ready) = Session::connect(&olivia, &options).await.unwrap();
    let general = ready
        .channels
        .iter()
        .find(|c| c.kind == ChannelKind::Text)
        .unwrap()
        .id
        .clone();
    let mut state = State::new(ready);
    owner
        .act(&Action::InviteCreate {
            max_uses: Some(1),
            expires_in: None,
        })
        .await
        .unwrap();
    let code = until(&mut owner, &mut state, |f, _| match f {
        Frame::Invite { code } => Some(code.clone()),
        _ => None,
    })
    .await;

    // It joins with the invite and makes its key.
    let key = dir.0.join("harbour.key");
    let running = bot(addr, &key, Some(&code));
    let harbour = until(&mut owner, &mut state, |f, _| match f {
        Frame::Member { member } if member.name == "Harbour" && member.online => {
            Some(member.id.clone())
        }
        _ => None,
    })
    .await;
    assert!(key.exists());

    // An admin says it is a bot; named, it answers.
    owner
        .act(&Action::Bot {
            user: harbour.clone(),
            on: true,
        })
        .await
        .unwrap();
    until(&mut owner, &mut state, |_, state| {
        state.is_bot(&harbour).then_some(())
    })
    .await;
    let answer = ask(&mut owner, &mut state, &general, &harbour).await;

    // Its buttons and its choice do something, and say who pressed.
    owner
        .act(&Action::InviteCreate {
            max_uses: Some(1),
            expires_in: None,
        })
        .await
        .unwrap();
    let code = until(&mut owner, &mut state, |f, _| match f {
        Frame::Invite { code } => Some(code.clone()),
        _ => None,
    })
    .await;
    let mia = Identity::generate("Mia").unwrap();
    let mut joining = Options::new(&format!("http://{addr}"));
    joining.invite = Some(code);
    let (mut mia, _) = Session::connect(&mia, &joining).await.unwrap();
    let g = general.as_str();
    // Olivia presses from another connection, while this one watches.
    let mut olivia_too = owner_too(&addr, &olivia).await;
    let panel = press(
        &mut olivia_too,
        &mut owner,
        &mut state,
        g,
        &answer,
        "large",
        "Olivia chose Large",
    )
    .await;
    assert_eq!(
        field(&panel, "Size").as_deref(),
        Some("Large, chosen by Olivia")
    );
    // Stopped by Olivia: Mia may not undo it, Olivia may.
    let panel = press(
        &mut olivia_too,
        &mut owner,
        &mut state,
        g,
        &answer,
        "stop",
        "Olivia pressed Stop",
    )
    .await;
    assert_eq!(status(&panel), Some(Status::Failed));
    let undo = panel.blocks.iter().any(
        |b| matches!(b, Block::Buttons(items) if items.contains(&Button::new("undo", "Undo"))),
    );
    assert!(undo, "{panel:?}");
    let panel = press(
        &mut mia,
        &mut owner,
        &mut state,
        g,
        &answer,
        "undo",
        "Only Olivia can undo this, not Mia",
    )
    .await;
    assert_eq!(status(&panel), Some(Status::Failed));
    let panel = press(
        &mut olivia_too,
        &mut owner,
        &mut state,
        g,
        &answer,
        "undo",
        "Olivia pressed Undo",
    )
    .await;
    assert_eq!(status(&panel), Some(Status::Done));
    // Again: busy, then done again.
    let panel = press(
        &mut mia,
        &mut owner,
        &mut state,
        g,
        &answer,
        "again",
        "Mia pressed Again",
    )
    .await;
    assert_eq!(status(&panel), Some(Status::Busy));
    until(&mut owner, &mut state, |f, state| match f {
        Frame::Edited { id, .. } if *id == answer => {
            (status(&state.panel(&kept(state, g, &answer))?) == Some(Status::Done)).then_some(())
        }
        _ => None,
    })
    .await;

    // It keeps the key of the server it met, to know it again.
    assert!(dir.0.join("harbour.key.server").exists());

    // Stopped and started again, it comes back with its key and needs no
    // invite (the one it had is used up).
    drop(running);
    until(&mut owner, &mut state, |f, _| match f {
        Frame::Member { member } if member.id == harbour && !member.online => Some(()),
        _ => None,
    })
    .await;
    let _running = bot(addr, &key, None);
    until(&mut owner, &mut state, |f, _| match f {
        Frame::Member { member } if member.id == harbour && member.online => Some(()),
        _ => None,
    })
    .await;
    ask(&mut owner, &mut state, &general, &harbour).await;
}

/// Another connection of the owner, to press from while the first one
/// watches.
async fn owner_too(addr: &SocketAddr, olivia: &Identity) -> Session {
    Session::connect(olivia, &Options::new(&format!("http://{addr}")))
        .await
        .unwrap()
        .0
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Commands: once marked, the bot declares two; asked for, they are there
/// as it signed them; run, each is answered with a panel; one that does
/// not fit is refused by the server and never reaches it.
#[tokio::test(flavor = "multi_thread")]
async fn the_example_bot_declares_two_commands_and_answers_a_run_with_a_panel() {
    use schatter_core::command::{Kind, Run, Value};

    let dir = Dir(std::env::temp_dir().join(format!(
        "schatter-bot-{}",
        hex(&schatter_server::auth::random_bytes::<8>())
    )));
    std::fs::create_dir_all(&dir.0).unwrap();
    let server = Server::bind(Config::parse_from([
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        format!("--data-dir={}", dir.0.join("data").display()),
    ]))
    .await
    .unwrap();
    let addr = server.addr;
    let claim = server.claim_token.clone().unwrap();
    tokio::spawn(server.serve(std::future::pending()));

    let olivia = Identity::generate("Olivia").unwrap();
    let mut options = Options::new(&format!("http://{addr}"));
    options.claim = Some(claim);
    let (mut owner, ready) = Session::connect(&olivia, &options).await.unwrap();
    assert!(ready.server.has("commands"));
    let general = ready
        .channels
        .iter()
        .find(|c| c.kind == ChannelKind::Text)
        .unwrap()
        .id
        .clone();
    let mut state = State::new(ready);
    owner
        .act(&Action::InviteCreate {
            max_uses: Some(1),
            expires_in: None,
        })
        .await
        .unwrap();
    let code = until(&mut owner, &mut state, |f, _| match f {
        Frame::Invite { code } => Some(code.clone()),
        _ => None,
    })
    .await;
    let _running = bot(addr, &dir.0.join("harbour.key"), Some(&code));
    let harbour = until(&mut owner, &mut state, |f, _| match f {
        Frame::Member { member } if member.name == "Harbour" && member.online => {
            Some(member.id.clone())
        }
        _ => None,
    })
    .await;

    // Not marked, it declares nothing; marked, it does at once.
    owner
        .act(&Action::Bot {
            user: harbour.clone(),
            on: true,
        })
        .await
        .unwrap();
    let list = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            owner.bot_commands(&general).await.unwrap();
            let bots = until(&mut owner, &mut state, |f, _| match f {
                Frame::BotCommands { bots, .. } => Some(bots.clone()),
                _ => None,
            })
            .await;
            if let Some(found) = bots.into_iter().find(|d| d.bot == harbour) {
                return found.list;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .expect("the bot's commands");
    let names: Vec<&str> = list.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["deploy", "roll"]);
    assert!(matches!(&list[0].args[0].kind, Kind::Choice(o) if o.len() == 2));
    assert!(list[0].args[0].need);
    assert_eq!(list[0].args[1].kind, Kind::Member);

    // Run: answered with a panel that says what was asked.
    let run = Run::new(&harbour, "deploy")
        .with("target", Value::Str("live".into()))
        .with("who", Value::Str(olivia.id().to_owned()));
    owner.run(&general, &run, "/deploy live").await.unwrap();
    let answer = until(&mut owner, &mut state, |f, _| match f {
        Frame::Message { m } if m.author == harbour => Some(m.id.clone()),
        _ => None,
    })
    .await;
    let m = kept(&state, &general, &answer);
    let panel = state.panel(&m).expect("a panel");
    assert_eq!(status(&panel), Some(Status::Done));
    let Block::Fields(rows) = &panel.blocks[0] else {
        panic!("{panel:?}")
    };
    assert_eq!(rows[0].value, "Live");
    assert_eq!(rows[1].value, "Olivia");

    // What does not fit is refused, and the bot says nothing to it.
    let wrong = Run::new(&harbour, "deploy").with("target", Value::Str("moon".into()));
    let id = owner.run(&general, &wrong, "/deploy moon").await.unwrap();
    let why = until(&mut owner, &mut state, |f, _| match f {
        Frame::Error {
            message, reference, ..
        } if reference.as_deref() == Some(id.as_str()) => Some(message.clone()),
        _ => None,
    })
    .await;
    assert_eq!(why, "Invalid command.");
    owner
        .run(&general, &Run::new(&harbour, "roll"), "/roll")
        .await
        .unwrap();
    let rolled = until(&mut owner, &mut state, |f, _| match f {
        Frame::Message { m } if m.author == harbour => Some(m.content.clone()),
        _ => None,
    })
    .await;
    assert!(rolled.starts_with("Olivia rolled "), "{rolled}");
}
