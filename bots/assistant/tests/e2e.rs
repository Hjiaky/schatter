//! The assistant, as its binary, against a real server and a small fake
//! model in this process that speaks both kinds of endpoint (an
//! OpenAI-compatible chat completion and the Anthropic Messages API, both
//! streamed). Named in a channel, it answers with one message that
//! replies to the question, arrives by edits and ends done with what was
//! read, and reads no further back than its window; in a conversation it
//! first says what it is; Stop by someone else is refused in the panel and
//! by the asker ends the answer and the model's stream; a model that
//! breaks off mid-stream ends the answer as failed; a mention in the
//! model's text pings nobody; one person's questions per hour are bounded
//! and the next waits its turn; and without a model it says so.

// Tests may end on what they did not expect; the code they test may not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clap::Parser;
use schatter_core::panel::{Block, Status};
use schatter_core::wire::{Action, ChannelKind, Frame, Message, Request};
use schatter_core::{Event, Identity, Options, Panel, Session, State};
use schatter_server::Server;
use schatter_server::config::Config;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A bot's process, ended with the test however the test ends.
struct Bot(Child);

impl Drop for Bot {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

// --- the fake model ---------------------------------------------------------

/// What the fake model was asked, and how many streams were cut off by
/// whoever asked before they were done.
#[derive(Default)]
struct Seen {
    /// Path, and the question as the last line of the user's message.
    asked: Vec<(String, String, String)>,
    cut: usize,
}

type Shared = Arc<Mutex<Seen>>;

async fn fake_model() -> (SocketAddr, Shared) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen: Shared = Arc::default();
    let shared = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            tokio::spawn(serve_one(stream, shared.clone()));
        }
    });
    (addr, seen)
}

async fn serve_one(mut s: TcpStream, seen: Shared) {
    let mut raw = Vec::new();
    let mut buf = vec![0u8; 65536];
    let head_end = loop {
        let n = s.read(&mut buf).await.unwrap_or(0);
        if n == 0 {
            return;
        }
        raw.extend_from_slice(&buf[..n]);
        if let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
    };
    let head = String::from_utf8_lossy(&raw[..head_end]).to_lowercase();
    let length: usize = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length:"))
        .map(|v| v.trim().parse().unwrap())
        .unwrap();
    while raw.len() < head_end + length {
        let n = s.read(&mut buf).await.unwrap_or(0);
        if n == 0 {
            return;
        }
        raw.extend_from_slice(&buf[..n]);
    }
    let body: Value = serde_json::from_slice(&raw[head_end..head_end + length]).unwrap();
    let path = head.split(' ').nth(1).unwrap().to_owned();
    let anthropic = path == "/v1/messages";
    assert!(anthropic || path == "/v1/chat/completions", "{path}");
    assert!(body.get("tools").is_none(), "the model is given no tools");
    assert_eq!(body["stream"], true);
    let user = if anthropic {
        body["messages"][0]["content"].as_str().unwrap().to_owned()
    } else {
        body["messages"][1]["content"].as_str().unwrap().to_owned()
    };
    let question = user
        .lines()
        .rfind(|l| l.starts_with('{'))
        .map(|l| {
            serde_json::from_str::<Value>(l).unwrap()["text"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .unwrap_or_default();
    seen.lock()
        .unwrap()
        .asked
        .push((path.clone(), user.clone(), question.clone()));
    if anthropic
        && (!head.contains("x-api-key: test-key\r\n")
            || !head.contains("anthropic-version: 2026-10-21\r\n"))
    {
        let body = r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key test-key"}}"#;
        let _ = s
            .write_all(format!("HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes())
            .await;
        return;
    }

    // What to say, at what pace, and whether to end properly.
    let (pieces, pause, end): (Vec<String>, u64, bool) = if question.contains("long") {
        ((0..60).map(|i| format!("word{i} ")).collect(), 30, true)
    } else if question.contains("slow") {
        ((0..100).map(|i| format!("slow{i} ")).collect(), 250, true)
    } else if question.contains("fail") {
        (
            vec!["Half ".into(), "an ".into(), "answer".into()],
            50,
            false,
        )
    } else if question.contains("mention") {
        (
            vec!["Ask @Olivia or @everyone ".into(), "about it.".into()],
            50,
            true,
        )
    } else {
        (vec!["Hello, ".into(), "there.".into()], 50, true)
    };
    let mut events = Vec::new();
    if anthropic {
        events.push(r#"event: message_start
data: {"type":"message_start","message":{"id":"msg_1","type":"message","role":"assistant","content":[]}}

event: content_block_start
data: {"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}

"#.to_owned());
    }
    for p in &pieces {
        let text = serde_json::to_string(p).unwrap();
        events.push(if anthropic {
            format!("event: content_block_delta\ndata: {{\"type\":\"content_block_delta\",\"index\":0,\"delta\":{{\"type\":\"text_delta\",\"text\":{text}}}}}\n\n")
        } else {
            format!("data: {{\"choices\":[{{\"index\":0,\"delta\":{{\"content\":{text}}},\"finish_reason\":null}}]}}\n\n")
        });
    }
    if end {
        events.push(if anthropic {
            "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\nevent: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"}}\n\nevent: message_stop\ndata: {\"type\":\"message_stop\"}\n\n".to_owned()
        } else {
            "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n".to_owned()
        });
    }
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nTransfer-Encoding: chunked\r\n\r\n";
    if s.write_all(head.as_bytes()).await.is_err() {
        return;
    }
    for e in events {
        let chunk = format!("{:x}\r\n{e}\r\n", e.len());
        if s.write_all(chunk.as_bytes()).await.is_err() || s.flush().await.is_err() {
            seen.lock().unwrap().cut += 1;
            return;
        }
        tokio::time::sleep(Duration::from_millis(pause)).await;
    }
    if end {
        let _ = s.write_all(b"0\r\n\r\n").await;
    }
    // Without an end the connection just closes: the answer broke off.
}

// --- the server and its people ------------------------------------------------

fn bot(addr: SocketAddr, key: &Path, name: &str, invite: &str, config: Option<&Path>) -> Bot {
    let mut command = Command::new(env!("CARGO_BIN_EXE_schatter-assistant"));
    command
        .arg("--server")
        .arg(format!("http://{addr}"))
        .arg("--key")
        .arg(key)
        .arg("--name")
        .arg(name)
        .arg("--invite")
        .arg(invite);
    if let Some(config) = config {
        command.arg("--config").arg(config);
    }
    Bot(command.spawn().unwrap())
}

/// Takes frames into `state` until `pick` finds something in one.
async fn until<T>(
    session: &mut Session,
    state: &mut State,
    mut pick: impl FnMut(&Frame, &State) -> Option<T>,
) -> T {
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            match session.next().await.expect("session ended") {
                Event::Frame(frame) => {
                    if let Frame::Error { code, message, .. } = &frame {
                        eprintln!("the server refused ({code}): {message}");
                    }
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

async fn invite(owner: &mut Session, state: &mut State) -> String {
    owner
        .act(&Action::InviteCreate {
            max_uses: Some(1),
            expires_in: None,
        })
        .await
        .unwrap();
    until(owner, state, |f, _| match f {
        Frame::Invite { code } => Some(code.clone()),
        _ => None,
    })
    .await
}

/// Starts a bot, waits until it is there and marks it a bot.
async fn start(
    owner: &mut Session,
    state: &mut State,
    addr: SocketAddr,
    dir: &Path,
    name: &str,
    config: Option<&Path>,
) -> (Bot, String) {
    let code = invite(owner, state).await;
    let running = bot(addr, &dir.join(format!("{name}.key")), name, &code, config);
    let id = until(owner, state, |f, _| match f {
        Frame::Member { member } if member.name == name && member.online => Some(member.id.clone()),
        _ => None,
    })
    .await;
    owner
        .act(&Action::Bot {
            user: id.clone(),
            on: true,
        })
        .await
        .unwrap();
    until(owner, state, |_, state| state.is_bot(&id).then_some(())).await;
    (running, id)
}

async fn person(
    owner: &mut Session,
    state: &mut State,
    addr: SocketAddr,
    name: &str,
) -> (Session, State) {
    let code = invite(owner, state).await;
    let mut joining = Options::new(&format!("http://{addr}"));
    joining.invite = Some(code);
    let (session, ready) = Session::connect(&Identity::generate(name).unwrap(), &joining)
        .await
        .unwrap();
    (session, State::new(ready))
}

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

fn meta(m: &Message) -> Value {
    serde_json::from_str(m.meta.as_deref().unwrap_or("{}")).unwrap()
}

fn status(panel: &Panel) -> Option<(Status, String)> {
    panel.blocks.iter().find_map(|b| match b {
        Block::Status { state, text } => Some((*state, text.clone())),
        _ => None,
    })
}

fn field(panel: &Panel, label: &str) -> Option<String> {
    panel.blocks.iter().find_map(|b| match b {
        Block::Fields(rows) => rows
            .iter()
            .find(|r| r.label == label)
            .map(|r| r.value.clone()),
        _ => None,
    })
}

/// Names `bot` in `channel` with `text`; returns the question's id.
async fn ask(session: &Session, channel: &str, bot: &str, text: &str) -> String {
    let meta = format!(r#"{{"at":["{bot}"]}}"#);
    session.say(channel, text, Some(&meta)).await.unwrap()
}

/// The bot's message that replies to `question`.
async fn reply_to(session: &mut Session, state: &mut State, bot: &str, question: &str) -> Message {
    until(session, state, |f, _| match f {
        Frame::Message { m } if m.author == bot && meta(m)["re"] == question => Some(m.clone()),
        _ => None,
    })
    .await
}

/// Waits until the answer `id` is done or failed; returns it as it ends,
/// and how many edits it took.
async fn ended(
    session: &mut Session,
    state: &mut State,
    channel: &str,
    id: &str,
) -> (Message, Panel, usize) {
    let mut edits = 0;
    until(session, state, |f, state| match f {
        Frame::Edited { id: e, .. } if e == id => {
            edits += 1;
            let m = kept(state, channel, id);
            let panel = state.panel(&m)?;
            matches!(status(&panel), Some((Status::Done | Status::Failed, _)))
                .then(|| (m, panel, edits))
        }
        _ => None,
    })
    .await
}

/// Presses `button` of `msg` and waits until the bot was handed it.
async fn press(session: &mut Session, state: &mut State, channel: &str, msg: &str, button: &str) {
    let press = session.press(channel, msg, button).await.unwrap();
    let to = until(session, state, |f, _| match f {
        Frame::PressSent { id, to } if *id == press => Some(*to),
        Frame::Error {
            reference: Some(r),
            message,
            ..
        } if *r == press => panic!("refused: {message}"),
        _ => None,
    })
    .await;
    assert_eq!(to, 1);
}

fn no_ping(m: &Message) {
    let meta = meta(m);
    for key in ["at", "all", "here"] {
        assert!(meta.get(key).is_none(), "{key} in {meta}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_assistant_answers_by_edits_and_reads_only_its_window() {
    let dir = Dir(std::env::temp_dir().join(format!(
        "schatter-assistant-{}",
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
    let (model, seen) = fake_model().await;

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
    let g = general.as_str();
    let mut st = State::new(ready);

    let wren_config = dir.0.join("wren.toml");
    std::fs::write(
        &wren_config,
        format!(
            "[model]\nkind = \"openai\"\nurl = \"http://{model}/v1\"\nmodel = \"fake\"\n\
             [read]\nmessages = 5\n[answer]\nedit_every_ms = 1000\n"
        ),
    )
    .unwrap();
    let key = dir.0.join("quill-model.key");
    std::fs::write(&key, "test-key\n").unwrap();
    let quill_config = dir.0.join("quill.toml");
    std::fs::write(
        &quill_config,
        format!(
            "note = \"Answers are made by a fake model in a test\"\n\
             [model]\nkind = \"anthropic\"\nurl = \"http://{model}\"\nmodel = \"fake-anthropic\"\nkey_file = {:?}\n\
             [answer]\nper_person_per_hour = 2\nedit_every_ms = 1000\n",
            key.display().to_string()
        ),
    )
    .unwrap();
    let (_wren_bot, wren) = start(
        &mut owner,
        &mut st,
        addr,
        &dir.0,
        "Wren",
        Some(&wren_config),
    )
    .await;
    let (_quill_bot, quill) = start(
        &mut owner,
        &mut st,
        addr,
        &dir.0,
        "Quill",
        Some(&quill_config),
    )
    .await;
    let (_plain_bot, plain) = start(&mut owner, &mut st, addr, &dir.0, "Plain", None).await;

    // Named after eight messages, it reads the five before the question
    // and the question, and says so.
    for i in 1..=8 {
        owner.say(g, &format!("note {i}"), None).await.unwrap();
        // Within the server's budget for messages: 8 at once, then 2 a second.
        tokio::time::sleep(Duration::from_millis(600)).await;
    }
    let q = ask(&owner, g, &wren, "@Wren what is open?").await;
    let first = reply_to(&mut owner, &mut st, &wren, &q).await;
    assert!(first.verified);
    no_ping(&first);
    let panel = st.panel(&first).expect("a panel");
    assert_eq!(status(&panel).unwrap().0, Status::Busy);
    let (m, panel, _) = ended(&mut owner, &mut st, g, &first.id).await;
    assert!(m.verified && m.edit.is_some());
    assert_eq!(m.content, "Hello, there.");
    assert_eq!(status(&panel).unwrap(), (Status::Done, "Done".to_owned()));
    assert_eq!(field(&panel, "Read").unwrap(), "6 messages of #general");
    let since = field(&panel, "Since").unwrap();
    assert!(since.ends_with("UTC"), "{since}");
    assert_eq!(meta(&m)["re"], q.as_str());
    no_ping(&m);
    {
        let seen = seen.lock().unwrap();
        let (path, user, question) = seen.asked.last().unwrap();
        assert_eq!(path, "/v1/chat/completions");
        assert_eq!(question, "@Wren what is open?");
        for i in 4..=8 {
            assert!(
                user.contains(&format!("\"note {i}\"")),
                "note {i} in {user}"
            );
        }
        for i in 1..=3 {
            assert!(
                !user.contains(&format!("\"note {i}\"")),
                "note {i} read past the window"
            );
        }
    }

    // A long answer arrives in few edits.
    let q = ask(&owner, g, &wren, "@Wren a long one").await;
    let first = reply_to(&mut owner, &mut st, &wren, &q).await;
    let (m, panel, edits) = ended(&mut owner, &mut st, g, &first.id).await;
    assert_eq!(status(&panel).unwrap().0, Status::Done);
    assert!(
        m.content.starts_with("word0 word1 ") && m.content.ends_with("word59"),
        "{}",
        m.content
    );
    assert!((1..=10).contains(&edits), "{edits} edits");

    // A mention in the model's text pings nobody.
    let q = ask(&owner, g, &wren, "@Wren mention someone").await;
    let first = reply_to(&mut owner, &mut st, &wren, &q).await;
    let (m, _, _) = ended(&mut owner, &mut st, g, &first.id).await;
    assert_eq!(m.content, "Ask @Olivia or @everyone about it.");
    assert!(!m.ping && !first.ping);
    no_ping(&m);

    // The model breaks off: the answer fails, and says so.
    let q = ask(&owner, g, &wren, "@Wren fail please").await;
    let first = reply_to(&mut owner, &mut st, &wren, &q).await;
    let (m, panel, _) = ended(&mut owner, &mut st, g, &first.id).await;
    assert_eq!(
        status(&panel).unwrap(),
        (Status::Failed, "The model's answer broke off.".to_owned())
    );
    assert!(m.content.starts_with("Half an answer"), "{}", m.content);
    assert!(field(&panel, "Read").is_some());

    // Stop: someone else is told in the panel; the asker stops it, and the
    // model's stream with it.
    let (mut mia, mut mia_st) = person(&mut owner, &mut st, addr, "Mia").await;
    let q = ask(&owner, g, &wren, "@Wren slow please").await;
    let first = reply_to(&mut owner, &mut st, &wren, &q).await;
    until(&mut owner, &mut st, |f, state| match f {
        Frame::Edited { id, .. } if *id == first.id => kept(state, g, id)
            .content
            .starts_with("slow0")
            .then_some(()),
        _ => None,
    })
    .await;
    press(&mut mia, &mut mia_st, g, &first.id, "stop").await;
    until(&mut owner, &mut st, |f, state| match f {
        Frame::Edited { id, .. } if *id == first.id => {
            let panel = state.panel(&kept(state, g, id))?;
            assert_eq!(status(&panel).unwrap().0, Status::Busy, "Mia stopped it");
            (field(&panel, "Note").as_deref() == Some("Only Olivia can stop this, not Mia."))
                .then_some(())
        }
        _ => None,
    })
    .await;
    let cut_before = seen.lock().unwrap().cut;
    press(&mut owner, &mut st, g, &first.id, "stop").await;
    let (m, panel, _) = ended(&mut owner, &mut st, g, &first.id).await;
    assert_eq!(
        status(&panel).unwrap(),
        (Status::Failed, "Stopped by Olivia".to_owned())
    );
    assert!(m.content.ends_with("(Stopped by Olivia.)"), "{}", m.content);
    assert!(!m.content.contains("slow99"));
    // Stopped, it no longer offers Stop.
    assert!(!panel.blocks.iter().any(|b| matches!(b, Block::Buttons(_))));
    let mut cut = false;
    for _ in 0..50 {
        if seen.lock().unwrap().cut > cut_before {
            cut = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(cut, "the model's stream went on after Stop");

    // In a conversation, it first says what it is, then answers.
    mia.request(Request::DmOpen { user: wren.clone() })
        .await
        .unwrap();
    let dm = until(&mut mia, &mut mia_st, |f, _| match f {
        Frame::Dm { dm } => Some(dm.channel.clone()),
        _ => None,
    })
    .await;
    let q = mia.say(&dm, "What can you do?", None).await.unwrap();
    let intro = until(&mut mia, &mut mia_st, |f, _| match f {
        Frame::Message { m } if m.author == wren => Some(m.clone()),
        _ => None,
    })
    .await;
    assert!(
        intro.content.starts_with("I am Wren, a bot"),
        "{}",
        intro.content
    );
    assert!(
        intro
            .content
            .contains("a model on the machine this bot runs on")
    );
    assert!(intro.content.contains("at most 5 messages"));
    let first = reply_to(&mut mia, &mut mia_st, &wren, &q).await;
    let (m, panel, _) = ended(&mut mia, &mut mia_st, &dm, &first.id).await;
    assert_eq!(m.content, "Hello, there.");
    assert_eq!(
        field(&panel, "Read").unwrap(),
        "the question alone, in this conversation"
    );
    assert!(field(&panel, "Since").is_none());
    // The second time, no introduction.
    let q = mia.say(&dm, "And again?", None).await.unwrap();
    let next = until(&mut mia, &mut mia_st, |f, _| match f {
        Frame::Message { m } if m.author == wren => Some(m.clone()),
        _ => None,
    })
    .await;
    assert_eq!(meta(&next)["re"], q.as_str());
    let (_, panel, _) = ended(&mut mia, &mut mia_st, &dm, &next.id).await;
    assert_eq!(
        field(&panel, "Read").unwrap(),
        "4 messages of this conversation"
    );
    assert!(field(&panel, "Since").is_some());

    // Help says where answers are made and what is read.
    let q = ask(&owner, g, &wren, "@Wren help").await;
    let help = reply_to(&mut owner, &mut st, &wren, &q).await;
    assert!(
        help.content
            .contains("is sent to a model on the machine this bot runs on"),
        "{}",
        help.content
    );

    // The Messages API: the key in its header, the answer streamed.
    let q = ask(&owner, g, &quill, "@Quill hello").await;
    let first = reply_to(&mut owner, &mut st, &quill, &q).await;
    let (m, panel, _) = ended(&mut owner, &mut st, g, &first.id).await;
    assert_eq!(m.content, "Hello, there.");
    assert_eq!(status(&panel).unwrap().0, Status::Done);
    assert_eq!(seen.lock().unwrap().asked.last().unwrap().0, "/v1/messages");

    // Two questions an hour for one person: the second waits its turn, the
    // third is refused, plainly.
    let (tom, mut tom_st) = person(&mut owner, &mut st, addr, "Tom").await;
    let mut tom = tom;
    let one = ask(&tom, g, &quill, "@Quill slow one").await;
    let first = reply_to(&mut tom, &mut tom_st, &quill, &one).await;
    let two = ask(&tom, g, &quill, "@Quill two").await;
    let second = reply_to(&mut tom, &mut tom_st, &quill, &two).await;
    let panel = tom_st.panel(&second).unwrap();
    assert_eq!(
        status(&panel).unwrap(),
        (Status::Idle, "Waiting for the answer before it".to_owned())
    );
    let three = ask(&tom, g, &quill, "@Quill three").await;
    let refused = reply_to(&mut tom, &mut tom_st, &quill, &three).await;
    assert!(
        refused
            .content
            .contains("you asked 2 questions in the last hour"),
        "{}",
        refused.content
    );
    assert_eq!(
        status(&tom_st.panel(&refused).unwrap()).unwrap().0,
        Status::Failed
    );
    // Tom stops his slow one; the waiting one then runs and is done.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    press(&mut tom, &mut tom_st, g, &first.id, "stop").await;
    let (_, panel, _) = ended(&mut tom, &mut tom_st, g, &first.id).await;
    assert_eq!(
        status(&panel).unwrap(),
        (Status::Failed, "Stopped by Tom".to_owned())
    );
    let (m, panel, _) = ended(&mut tom, &mut tom_st, g, &second.id).await;
    assert_eq!(m.content, "Hello, there.");
    assert_eq!(status(&panel).unwrap().0, Status::Done);

    // Without a model, it says so.
    let q = ask(&owner, g, &plain, "@Plain anything?").await;
    let m = reply_to(&mut owner, &mut st, &plain, &q).await;
    assert!(
        m.content.starts_with("No model is set up for me yet"),
        "{}",
        m.content
    );
    assert_eq!(status(&st.panel(&m).unwrap()).unwrap().0, Status::Failed);
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
