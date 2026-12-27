//! Direct messages sealed between their two people, from the outside: the
//! program and a client made of the core, on a server from before it and
//! then on a newer one. What goes out of the program is read at the other
//! end and in the server's directory; what comes in is read in its trace,
//! and how it looks in the pictures. Run by `./e2e.sh`.

use std::io::BufRead as _;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use clap::Parser as _;
use schatter_core::wire::{Ephemeral, Frame, Message, Request};
use schatter_core::{Event, Identity, Options, Seal, Session, ephemeral, new_id};
use schatter_server::Server;
use schatter_server::config::Config;

fn xdotool(args: &[&str]) {
    let status = Command::new("xdotool")
        .args(args)
        .status()
        .expect("xdotool runs");
    assert!(status.success(), "xdotool {args:?}");
}

fn click(x: u32, y: u32) {
    xdotool(&["mousemove", &x.to_string(), &y.to_string()]);
    std::thread::sleep(Duration::from_millis(200));
    xdotool(&["click", "1"]);
}

fn write_in_the_line(text: &str) {
    xdotool(&["type", "--delay", "15", text]);
    xdotool(&["key", "Return"]);
}

fn screenshot(name: &str) {
    if let Ok(dir) = std::env::var("E2E_SHOTS") {
        std::thread::sleep(Duration::from_millis(900));
        let _ = Command::new("import")
            .args(["-window", "root", &format!("{dir}/sealed-{name}.png")])
            .status();
    }
}

struct App {
    child: Child,
    lines: Receiver<String>,
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl App {
    fn start(args: &[&str], dir: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_schatter-native"))
            .args(args)
            .arg("--trace")
            .env("SCHATTER_NATIVE_DIR", dir)
            .env("SCHATTER_AUDIO", "null")
            .stdout(Stdio::piped())
            .spawn()
            .expect("the program starts");
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout)
                .lines()
                .map_while(Result::ok)
            {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Self { child, lines }
    }

    async fn expect(&self, what: &str, fits: impl Fn(&str) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            while let Ok(line) = self.lines.try_recv() {
                println!("  app: {line}");
                if fits(&line) {
                    return;
                }
            }
            assert!(Instant::now() < deadline, "the program never said: {what}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Opens the conversation from the list behind the bell, where its
    /// last message stands first.
    async fn open_the_conversation(&self) {
        tokio::time::sleep(Duration::from_millis(800)).await;
        click(BELL.0, BELL.1);
        self.expect("the list", |l| l.starts_with("TRACE inbox "))
            .await;
        tokio::time::sleep(Duration::from_millis(600)).await;
        click(NEWEST.0, NEWEST.1);
        self.expect("the conversation", |l| l == "TRACE inbox opened Dm")
            .await;
        // Who opens it means to write in it: the bell does not get the keys
        // back, or a space typed there would open its list again.
        self.expect("the keys in its line", |l| {
            assert_ne!(l, "TRACE menu closed keys=back");
            l == "TRACE menu closed keys=line"
        })
        .await;
        tokio::time::sleep(Duration::from_millis(800)).await;
    }
}

struct Harbour {
    url: String,
    claim: Option<String>,
    app: Arc<schatter_server::app::App>,
    stop: tokio::sync::oneshot::Sender<()>,
    over: tokio::task::JoinHandle<()>,
}

/// A server on `dir`, at `port` (0: any), that lists what `features` say.
async fn server(dir: &std::path::Path, port: u16, features: Option<String>) -> Harbour {
    let mut args = vec![
        "schatter".to_owned(),
        format!("--listen=127.0.0.1:{port}"),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        "--name=Harbour".to_owned(),
        "--guest-mode=off".to_owned(),
        "--open".to_owned(),
        format!("--data-dir={}", dir.display()),
    ];
    args.extend(features.map(|f| format!("--only-features={f}")));
    let server = Server::bind(Config::parse_from(args)).await.unwrap();
    let url = format!("http://{}", server.addr);
    let claim = server.claim_token.clone();
    let app = server.app.clone();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let over = tokio::spawn(async move {
        let _ = server
            .serve(async {
                let _ = stopped.await;
            })
            .await;
    });
    Harbour {
        url,
        claim,
        app,
        stop,
        over,
    }
}

async fn next<T>(session: &mut Session, pick: impl Fn(Frame) -> Option<T>) -> T {
    let found = async {
        loop {
            match session.next().await {
                Some(Event::Frame(frame)) => {
                    if let Some(found) = pick(frame) {
                        return found;
                    }
                }
                Some(Event::Closed(why)) => panic!("{why:?}"),
                Some(other) => panic!("{other:?}"),
                None => panic!("the session ended"),
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(20), found)
        .await
        .expect("what was waited for")
}

/// The next message of someone else.
async fn heard(session: &mut Session, me: &str) -> Message {
    next(session, |f| match f {
        Frame::Message { m } if m.author != me => Some(m),
        _ => None,
    })
    .await
}

async fn eph_heard(session: &mut Session) -> Ephemeral {
    next(session, |f| match f {
        Frame::Eph { e } => Some(e),
        _ => None,
    })
    .await
}

fn holds(dir: &std::path::Path, needle: &str) -> bool {
    std::fs::read_dir(dir).unwrap().flatten().any(|e| {
        let path = e.path();
        if path.is_dir() {
            return holds(&path, needle);
        }
        let bytes = std::fs::read(&path).unwrap_or_default();
        bytes.windows(needle.len()).any(|w| w == needle.as_bytes())
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn a_conversation_is_sealed_as_soon_as_both_can_and_says_so() {
    let scratch = std::env::temp_dir().join(format!("schatter-sealed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let (app_dir, data) = (scratch.join("app"), scratch.join("server"));
    std::fs::create_dir_all(&app_dir).unwrap();
    let look = |theme: &str, language: &str| {
        let settings = format!(r#"{{"theme":"{theme}","language":"{language}"}}"#);
        std::fs::write(app_dir.join("settings.json"), settings).unwrap();
    };
    look("moss-dark", "en");

    // ---- a server from before it
    let older = schatter_server::proto::FEATURES
        .iter()
        .filter(|f| **f != "dm_enc")
        .copied()
        .collect::<Vec<_>>()
        .join(",");
    let harbour = server(&data, 0, Some(older)).await;
    let url = harbour.url.clone();
    let port: u16 = url.rsplit(':').next().unwrap().parse().unwrap();
    let claim = harbour.claim.clone().unwrap();
    let app = App::start(
        &["--address", &url, "--claim", &claim, "--name", "Mo"],
        &app_dir,
    );
    app.expect("its state", |l| l.starts_with("TRACE ready members=1"))
        .await;
    let olivia = Identity::generate("Olivia").unwrap();
    let (mut hers, ready) = Session::connect(&olivia, &Options::new(&url))
        .await
        .unwrap();
    let mo = ready.members.iter().find(|m| m.name == "Mo").unwrap();
    let mo = mo.id.clone();
    let user = mo.clone();
    hers.request(Request::DmOpen { user }).await.unwrap();
    let dm = next(&mut hers, |f| match f {
        Frame::Dm { dm } => Some(dm.channel),
        _ => None,
    })
    .await;
    hers.say(&dm, "The old way, for all to read.", None)
        .await
        .unwrap();
    app.expect("a message in the clear", |l| {
        l.contains("Olivia signed The old way")
    })
    .await;
    app.open_the_conversation().await;
    write_in_the_line("Then let us be careful.");
    let m = heard(&mut hers, olivia.id()).await;
    assert_eq!(m.content, "Then let us be careful.");
    assert_eq!(m.seal, Seal::Plain);
    screenshot("1-clear");

    // ---- the same server, newer
    let _ = harbour.stop.send(());
    let _ = harbour.over.await;
    drop(hers);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let harbour = server(&data, port, None).await;
    app.expect("that it is back", |l| {
        l.starts_with("TRACE ready members=2")
    })
    .await;
    let (mut hers, ready) = Session::connect(&olivia, &Options::new(&url))
        .await
        .unwrap();
    // The program said by itself that it can: before she came or after.
    let there = |m: &schatter_core::wire::Member| m.id == mo && m.dm_key.is_some();
    if !ready.members.iter().any(there) {
        next(&mut hers, |f| match f {
            Frame::Member { member } if there(&member) => Some(()),
            _ => None,
        })
        .await;
    }
    let secret = "The spare key is under the blue pot.";
    hers.say(&dm, secret, None).await.unwrap();
    app.expect("a sealed message, opened", |l| {
        l.contains(&format!("Olivia signed {secret}"))
    })
    .await;
    write_in_the_line("Which blue pot?");
    let m = heard(&mut hers, olivia.id()).await;
    assert_eq!(
        (m.content.as_str(), m.seal),
        ("Which blue pot?", Seal::Open)
    );
    assert!(m.verified);
    let meta = format!(r#"{{"re":"{}"}}"#, m.id);
    let by_the_door = hers
        .say(&dm, "The one by the dor.", Some(&meta))
        .await
        .unwrap();
    app.expect("an answer", |l| l.contains("The one by the dor."))
        .await;
    hers.edit(&dm, &by_the_door, "The one by the door.", Some(&meta))
        .await
        .unwrap();
    app.expect("an edit", |l| {
        l.starts_with("TRACE edited") && l.ends_with("The one by the door.")
    })
    .await;

    // One that nobody can open: as long as a sealed text, and signed.
    let id = new_id().unwrap();
    let content = "hyAh".repeat(56);
    let ts = 1_700_000_000_000;
    let payload = schatter_proto::message_payload_v2(
        hers.server_id(),
        &dm,
        &id,
        ts,
        r#"{"enc":1}"#,
        &content,
    );
    let garbage = Request::Send {
        channel: dm.clone(),
        id,
        ts,
        content,
        meta: Some(r#"{"enc":1}"#.into()),
        sig: olivia.sign(&payload),
    };
    hers.request(garbage).await.unwrap();
    app.expect("one that does not open", |l| {
        l.ends_with("Olivia signed ") && !l.contains("hyAh")
    })
    .await;
    screenshot("2-sealed");

    // ---- ephemeral, both ways, hers with a file
    let id = new_id().unwrap();
    let plan: Vec<u8> = (0..300 * 1024u32).map(|i| (i * 7 % 251) as u8).collect();
    let file = ephemeral::File {
        name: "vault-plan.bin".into(),
        size: plan.len() as u64,
        hash: ephemeral::hash(&plan),
        mime: "application/octet-stream".into(),
        spoiler: false,
    };
    let packed = hers
        .pack(&dm, &id, &[file], vec![Arc::new(plan.clone())])
        .unwrap();
    hers.ephemeral_as(&id, &dm, "The door code is 4711.", &packed, 600)
        .await
        .unwrap();
    let relay = next(&mut hers, |f| match f {
        Frame::EphSent { relay, .. } => Some(relay),
        _ => None,
    })
    .await;
    assert!(relay);
    let step = ephemeral::MAX_PIECE;
    for (at, piece) in packed.data()[0].chunks(step).enumerate() {
        let at = (at * step) as u64;
        hers.eph_piece(&id, 0, at, piece).await.unwrap();
        next(&mut hers, |f| {
            matches!(f, Frame::EphAck { .. }).then_some(())
        })
        .await;
    }
    app.expect("it, opened", |l| {
        l == "TRACE eph Olivia The door code is 4711. files=true"
    })
    .await;
    app.expect("its file, as it was", |l| {
        l == format!("TRACE eph-file vault-plan.bin {}", plan.len())
    })
    .await;
    xdotool(&["key", "ctrl+e"]);
    tokio::time::sleep(Duration::from_millis(400)).await;
    screenshot("3-ephemeral");
    write_in_the_line("Read and forgotten.");
    let e = eph_heard(&mut hers).await;
    assert_eq!(
        (e.content.as_str(), e.seal),
        ("Read and forgotten.", Seal::Open)
    );

    // The head leads to the card with the key to compare.
    tokio::time::sleep(Duration::from_millis(500)).await;
    click(SEAL.0, SEAL.1);
    app.expect("her card", |l| l == "TRACE card Olivia").await;
    screenshot("4-card");
    xdotool(&["key", "Escape"]);

    // ---- what is kept of it: here that she can, there nothing to read
    let pins = std::fs::read_to_string(app_dir.join("sealed-dms")).unwrap();
    assert!(pins.starts_with(hers.server_id()) && pins.contains(&olivia.id()[..16]));
    assert!(holds(&data, r#""enc":1"#), "not the place to look");
    for word in [
        "blue pot",
        "by the d",
        "door code",
        "vault-plan",
        "forgotten",
    ] {
        assert!(!holds(&data, word), "the server keeps \"{word}\"");
    }

    // ---- somebody new writes, ephemerally: a conversation no server lists.
    // The connection is lost, and what is answered then is sealed as well.
    let pia = Identity::generate("Pia").unwrap();
    let (mut new, _) = Session::connect(&pia, &Options::new(&url)).await.unwrap();
    let with_pia = schatter_proto::dm_channel_id(new.server_id(), &mo, pia.id());
    let user = mo.clone();
    new.request(Request::DmOpen { user }).await.unwrap();
    new.ephemeral(&with_pia, "Are you there?", 600)
        .await
        .unwrap();
    app.expect("her words", |l| {
        l.starts_with("TRACE eph ") && l.contains("Are you there?")
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    click(SECOND.0, SECOND.1);
    tokio::time::sleep(Duration::from_millis(500)).await;
    harbour.app.close_user(&mo, None);
    app.expect("that it is back", |l| {
        l.starts_with("TRACE ready members=3")
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("7-somebody-new");
    write_in_the_line("Here, and still in private.");
    let m = heard(&mut new, pia.id()).await;
    assert_eq!(
        (m.channel.as_str(), m.seal),
        (with_pia.as_str(), Seal::Open)
    );
    assert_eq!(m.content, "Here, and still in private.");
    assert!(!holds(&data, "still in private"), "the server keeps it");

    // ---- started again, in the other look and narrow: the history opens
    drop(app);
    look("moss-light", "de");
    let app = App::start(&["--address", &url], &app_dir);
    app.expect("its state", |l| l.starts_with("TRACE ready members=3"))
        .await;
    hers.say(&dm, "Still between us.", None).await.unwrap();
    app.expect("a message after the start", |l| {
        l.contains("Olivia signed Still between us.")
    })
    .await;
    app.open_the_conversation().await;
    screenshot("5-light-de");
    xdotool(&["search", "--name", "^Schatter$", "windowsize", "520", "760"]);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    screenshot("6-narrow-de");
    drop(app);
    let _ = harbour.stop.send(());
    let _ = std::fs::remove_dir_all(&scratch);
}

/// Where things are in the window, which `openbox` puts in the middle of a
/// screen of 1600 by 1000.
const BELL: (u32, u32) = (1164, 104);
const NEWEST: (u32, u32) = (1000, 190);
const SEAL: (u32, u32) = (1350, 104);
/// The conversation below the newest in the column.
const SECOND: (u32, u32) = (304, 206);
