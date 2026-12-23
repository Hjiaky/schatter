//! What the window looks like with a server that has something in it:
//! formatted messages, a reply, a mention, reactions, a picture, a second
//! server in the rail, a member's card, a dialog. Screenshots go to
//! `$E2E_SHOTS`; what the program prints is checked as it goes.
//! `LOOK_THEME` names the theme it is shown in, where not the system's.
//!
//! Needs a display with a window manager, `xdotool` and `import`: run
//! `./e2e.sh`, which runs this after `e2e.rs`.

use std::io::BufRead;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use base64::Engine;
use clap::Parser;
use schatter_core::wire::{Action, ChannelKind, Frame, Request, Role};
use schatter_core::{Event, Identity, Options, Session};
use schatter_server::Server;
use schatter_server::config::Config;
use sha2::{Digest, Sha256};

/// One window at a time: the tests share the display, its keyboard and its
/// pointer, and cargo runs them side by side.
static DISPLAY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn server(dir: std::path::PathBuf, name: &str) -> (String, Option<String>) {
    server_with(dir, name, "off").await
}

async fn server_with(
    dir: std::path::PathBuf,
    name: &str,
    guest_mode: &str,
) -> (String, Option<String>) {
    let args = [
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        format!("--name={name}"),
        format!("--data-dir={}", dir.display()),
        format!("--guest-mode={guest_mode}"),
    ];
    let server = Server::bind(Config::parse_from(args)).await.unwrap();
    let url = format!("http://{}", server.addr);
    let claim = server.claim_token.clone();
    tokio::spawn(async move {
        let _ = server.serve(std::future::pending::<()>()).await;
    });
    (url, claim)
}

struct App {
    child: Child,
    lines: Receiver<String>,
}

impl App {
    fn start(args: &[&str], dir: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_schatter-native"))
            .args(args)
            .arg("--trace")
            .env("SCHATTER_NATIVE_DIR", dir)
            .env("SCHATTER_AUDIO", "null")
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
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

    async fn expect(&mut self, what: &str, fits: impl Fn(&str) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            while let Ok(line) = self.lines.try_recv() {
                println!("  app: {line}");
                if fits(&line) {
                    return;
                }
            }
            assert!(Instant::now() < deadline, "the program never said: {what}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn xdotool(args: &[&str]) {
    let _ = Command::new("xdotool").args(args).status();
}

fn screenshot(name: &str) {
    if let Some(dir) = std::env::var_os("E2E_SHOTS") {
        let path = std::path::Path::new(&dir).join(format!("{name}.png"));
        let _ = Command::new("import")
            .args(["-window", "root"])
            .arg(path)
            .status();
    }
}

async fn wait<T>(
    session: &mut Session,
    what: &str,
    mut pick: impl FnMut(&Frame) -> Option<T>,
) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, session.next()).await {
            Ok(Some(Event::Frame(frame))) => {
                if let Some(found) = pick(&frame) {
                    return found;
                }
            }
            Ok(Some(_)) => {}
            _ => panic!("never came: {what}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn the_window_with_something_in_it() {
    let _display = DISPLAY.lock().await;
    let scratch = std::env::temp_dir().join(format!("schatter-look-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let (url, claim) = server(scratch.join("server"), "Harbour").await;
    // Lighthouse hands out a newer version of this program.
    std::fs::create_dir_all(scratch.join("server2").join("desktop")).unwrap();
    std::fs::write(
        scratch
            .join("server2")
            .join("desktop")
            .join("schatter-native-9.0.0-x86_64.AppImage"),
        b"not really a program",
    )
    .unwrap();
    let (url2, claim2) = server(scratch.join("server2"), "Lighthouse").await;

    let olivia = Identity::generate("Olivia").unwrap();
    let mut options = Options::new(&url);
    options.claim = claim;
    let (mut session, ready) = Session::connect(&olivia, &options).await.unwrap();
    let general = ready
        .channels
        .iter()
        .find(|c| c.kind == ChannelKind::Text)
        .unwrap()
        .id
        .clone();
    session
        .act(&Action::InviteCreate {
            max_uses: None,
            expires_in: None,
        })
        .await
        .unwrap();
    let invite = wait(&mut session, "an invite", |f| match f {
        Frame::Invite { code } => Some(code.clone()),
        _ => None,
    })
    .await;

    let welcome = session
        .say(
            &general,
            "Welcome to **Harbour**. Read the `rules` first, and *be kind*.\n> A quote, as it stands\nThe answer is ||forty-two||; more at https://example.org/about.",
            None,
        )
        .await
        .unwrap();
    session
        .say(
            &general,
            "```rust\nfn main() {\n    println!(\"hello\");\n}\n```",
            None,
        )
        .await
        .unwrap();
    session.react(&general, &welcome, "👍", true).await.unwrap();
    session.react(&general, &welcome, "🎉", true).await.unwrap();

    let app_dir = scratch.join("app");
    // Another theme than the system's, to look at it: `LOOK_THEME=glass`.
    if let Ok(theme) = std::env::var("LOOK_THEME") {
        std::fs::create_dir_all(&app_dir).unwrap();
        std::fs::write(
            app_dir.join("settings.json"),
            serde_json::json!({ "theme": theme }).to_string(),
        )
        .unwrap();
    }
    let mut app = App::start(
        &["--address", &url, "--invite", &invite, "--name", "Mo"],
        &app_dir,
    );
    app.expect("online", |l| l.starts_with("TRACE online Harbour"))
        .await;
    app.expect("ready", |l| l.starts_with("TRACE ready")).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let mo = ready.me.id.clone();
    let _ = mo;
    let mo_id = loop {
        if let Event::Frame(Frame::Member { member }) = session.next().await.unwrap()
            && member.name == "Mo"
        {
            break member.id;
        }
    };
    let meta = format!(r#"{{"re":"{welcome}","at":["{mo_id}"]}}"#);
    session
        .say(
            &general,
            &format!("<@{mo_id}> glad you are here, have a look around."),
            Some(&meta),
        )
        .await
        .unwrap();
    app.expect("the mention", |l| l.contains("glad you are here"))
        .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    screenshot("look-1-chat");

    // Typed, with formatting.
    xdotool(&["type", "--delay", "15", "thanks, **this** looks *good*"]);
    xdotool(&["key", "Return"]);
    app.expect("Mo's message", |l| l.contains("Mo signed thanks"))
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("look-2-sent");

    // Up in the empty line edits the last message of one's own.
    xdotool(&["key", "Up"]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-3-editing");
    xdotool(&["key", "End"]);
    xdotool(&["type", "--delay", "15", " indeed"]);
    xdotool(&["key", "Return"]);
    app.expect("the edit", |l| {
        l.starts_with("TRACE edited") && l.ends_with("good* indeed")
    })
    .await;

    // A reaction, by its chip.
    tokio::time::sleep(Duration::from_millis(500)).await;
    xdotool(&["mousemove", "566", "600"]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-3b-before-click");
    click(566, 600);
    // Whichever of the two the server lists first is under the pointer.
    app.expect("a reaction", |l| {
        l.starts_with("TRACE reaction") && l.ends_with(" true Mo")
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-4-reacted");

    // Several lines, with Shift+Enter: a code block.
    xdotool(&["type", "--delay", "10", "two lines:"]);
    for line in ["```", "let x = 1;", "```"] {
        xdotool(&["key", "shift+Return"]);
        xdotool(&["type", "--delay", "10", line]);
    }
    tokio::time::sleep(Duration::from_millis(400)).await;
    screenshot("look-4b-lines");
    xdotool(&["key", "Return"]);
    app.expect("the lines", |l| {
        l.contains("Mo signed two lines: ``` let x = 1; ```")
    })
    .await;

    // The settings.
    xdotool(&["key", "ctrl+comma"]);
    app.expect("the settings", |l| l == "TRACE dialog settings")
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-5-settings");
    xdotool(&["key", "Escape"]);

    // A member's card, once the settings are gone.
    tokio::time::sleep(Duration::from_millis(500)).await;
    click(1347, 140);
    tokio::time::sleep(Duration::from_millis(800)).await;
    screenshot("look-6-card");
    // "Poke" in it opens a line for why; Enter sends it, signed, to Olivia.
    click(1321, 362);
    tokio::time::sleep(Duration::from_millis(400)).await;
    xdotool(&["type", "--delay", "10", "Are you there?"]);
    tokio::time::sleep(Duration::from_millis(400)).await;
    screenshot("look-6b-poke");
    xdotool(&["key", "Return"]);
    app.expect("the poke sent", |l| {
        l == "TRACE poke to Olivia Are you there?"
    })
    .await;
    wait(&mut session, "the poke", |f| match f {
        Frame::Poke { from, text, .. } if *from == mo_id && text == "Are you there?" => Some(()),
        _ => None,
    })
    .await;
    app.expect("the poke delivered", |l| {
        l == "TRACE notice You poked Olivia."
    })
    .await;
    xdotool(&["key", "Escape"]);

    // The second server, by its claim, from the dialog for adding one.
    click(131, 153);
    app.expect("the dialog", |l| l == "TRACE dialog add-server")
        .await;
    // One field, as on the web: the address, and the claim in its link.
    xdotool(&[
        "type",
        "--delay",
        "10",
        &format!("{url2}/#claim={}", claim2.unwrap()),
    ]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    screenshot("look-7-add");
    xdotool(&["key", "Return"]);
    app.expect("the second server", |l| {
        l.starts_with("TRACE online Lighthouse")
    })
    .await;
    app.expect("the offer of a newer version", |l| {
        l == format!("TRACE offer 9.0.0 {url2}/desktop/schatter-native-9.0.0-x86_64.AppImage")
    })
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("look-8-two-servers");
    // Dismissed, it is not offered again, also not after a restart.
    click(1223, 98);
    app.expect("the offer noticed", |l| l == "TRACE noticed 9.0.0")
        .await;
    let settings = std::fs::read_to_string(app_dir.join("settings.json")).unwrap();
    assert!(settings.contains("\"9.0.0\""), "{settings}");

    // Its menu: Mo owns it.
    click(300, 104);
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-9-menu");
    xdotool(&["key", "Escape"]);

    // Files: Mo is made a moderator of Harbour, Ines puts a file there,
    // and Mo makes a folder in the file browser and moves the file into it.
    let ines = Identity::generate("Ines").unwrap();
    let mut options = Options::new(&url);
    options.invite = Some(invite.clone());
    let (mut ines_session, _) = Session::connect(&ines, &options).await.unwrap();
    session
        .act(&Action::Role {
            user: mo_id.clone(),
            role: Role::Mod,
        })
        .await
        .unwrap();
    let body = b"A map of the harbour, drawn by hand.";
    let hash: String = Sha256::digest(body)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    ines_session
        .request(Request::FileBegin {
            id: schatter_core::new_id().unwrap(),
            channel: general.clone(),
            size: body.len() as u64,
            sha256: hash.clone(),
        })
        .await
        .unwrap();
    let ticket = wait(&mut ines_session, "a ticket", |f| match f {
        Frame::FileTicket { url, .. } => Some(url.clone()),
        _ => None,
    })
    .await;
    let put = schatter_core::http::put(
        &url,
        &format!("{ticket}?at=0"),
        "application/octet-stream",
        body,
        &schatter_core::http::Limits::new(4096, Duration::from_secs(20)),
    )
    .await
    .unwrap();
    assert_eq!(put.status, 201);
    let meta = format!(
        r#"{{"files":[{{"h":"{hash}","n":"harbour.txt","s":{},"m":"text/plain"}}]}}"#,
        body.len()
    );
    ines_session.say(&general, "", Some(&meta)).await.unwrap();
    click(131, 110);
    app.expect("the file", |l| l.contains("Ines signed")).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    xdotool(&["mousemove", "230", "192"]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-10-hover");
    click(391, 192);
    app.expect("the file browser", |l| l == "TRACE dialog files")
        .await;
    app.expect("the file", |l| l == "TRACE files /harbour.txt")
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-11-files");
    click(1113, 274);
    tokio::time::sleep(Duration::from_millis(400)).await;
    xdotool(&["type", "--delay", "10", "maps"]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    screenshot("look-12-new-folder");
    xdotool(&["key", "Return"]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-13-in-folder");
    // Left empty, the folder goes; a file is moved into a new one instead.
    click(473, 328);
    tokio::time::sleep(Duration::from_millis(500)).await;
    click(1167, 342);
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-14-move");
    click(462, 408);
    tokio::time::sleep(Duration::from_millis(400)).await;
    xdotool(&["type", "--delay", "10", "maps"]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    screenshot("look-14b-move-folder");
    xdotool(&["key", "Return"]);
    app.expect("the file, moved", |l| l == "TRACE files /maps/harbour.txt")
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-15-moved");
    xdotool(&["key", "Escape"]);

    // The soundboard: Olivia puts a sound on the server, makes Mo an
    // admin, and Mo joins voice and changes it.
    session
        .act(&Action::Role {
            user: mo_id.clone(),
            role: Role::Admin,
        })
        .await
        .unwrap();
    session
        .request(Request::SoundAdd {
            name: "Bell".into(),
            color: None,
            role: Role::Member,
            data: base64::engine::general_purpose::STANDARD.encode(wav()),
        })
        .await
        .unwrap();
    xdotool(&["key", "ctrl+j"]);
    app.expect("voice", |l| l == "TRACE voice connected").await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("look-16-voice");
    // What a share shows is chosen with a right click on its button.
    xdotool(&["mousemove", "340", "849"]);
    std::thread::sleep(Duration::from_millis(150));
    xdotool(&["click", "3"]);
    tokio::time::sleep(Duration::from_millis(600)).await;
    screenshot("look-16b-share-menu");
    // The menu hangs above the button: the note on sharing a window (a
    // window is offered here) stands under the targets and lifts them.
    click(447, 615);
    app.expect("what is shared chosen", |l| {
        l == "TRACE share target screen"
    })
    .await;
    xdotool(&["key", "Escape"]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    click(291, 849);
    tokio::time::sleep(Duration::from_millis(800)).await;
    screenshot("look-17-board");
    click(339, 371);
    tokio::time::sleep(Duration::from_millis(300)).await;
    click(220, 642);
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-17b-pad");
    xdotool(&["key", "End"]);
    xdotool(&["type", "--delay", "10", " ring"]);
    xdotool(&["key", "Return"]);
    app.expect("the sound renamed", |l| {
        l == "TRACE sounds Bell ring:Member:-"
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-18-sound-editor");
    click(315, 296);
    app.expect("the sound in blue", |l| {
        l == "TRACE sounds Bell ring:Member:#44689c"
    })
    .await;
    click(200, 426);
    app.expect("the sound for moderators", |l| {
        l == "TRACE sounds Bell ring:Mod:#44689c"
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    screenshot("look-19-sound-changed");
    click(367, 500);
    app.expect("the sound gone", |l| l.trim_end() == "TRACE sounds")
        .await;

    // Games, all behind the button in the channel's header: Mo, an admin,
    // is told tables are off and switches them on from there.
    xdotool(&["key", "Escape"]);
    let games = || click(1204, 104);
    games();
    tokio::time::sleep(Duration::from_millis(600)).await;
    screenshot("look-20-games");
    click(1010, 233);
    app.expect("tables on", |l| l == "TRACE tables on").await;
    // Now it invites the channel, and plays at this window.
    games();
    tokio::time::sleep(Duration::from_millis(600)).await;
    screenshot("look-21-games-on");
    // Under the game picked stand what it is ("Eight-ball for two."), then
    // "Invite this channel" and "Play at this window" (`games_menu`).
    click(1057, 281);
    app.expect("a game from the button", |l| {
        l == "TRACE game started pool hot-seat"
    })
    .await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    screenshot("look-21b-game");
    // With a game on, the button offers its sounds and closing it; the
    // game stands above the messages, where a watched screen would.
    games();
    tokio::time::sleep(Duration::from_millis(600)).await;
    screenshot("look-22-game-menu");
    click(1057, 175);
    app.expect("its sounds off", |l| l == "TRACE game sounds off")
        .await;
    games();
    tokio::time::sleep(Duration::from_millis(400)).await;
    click(1057, 211);
    app.expect("the game closed", |l| l == "TRACE game closed")
        .await;

    // Olivia pokes Mo: said at the top of the window, whatever is looked at.
    session.poke(&mo_id, "Tea is ready").await.unwrap();
    app.expect("the poke", |l| l == "TRACE poke from Olivia Tea is ready")
        .await;
    wait(&mut session, "the poke delivered", |f| {
        matches!(f, Frame::Poked { .. }).then_some(())
    })
    .await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    screenshot("look-23-poke");
}

/// Half a second of a tone, as a WAV: a sound for the soundboard.
fn wav() -> Vec<u8> {
    let rate = 48_000u32;
    let pcm: Vec<u8> = (0..rate / 2)
        .flat_map(|i| {
            (((i as f32 * 880.0 * std::f32::consts::TAU / rate as f32).sin() * 8000.0) as i16)
                .to_le_bytes()
        })
        .collect();
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(&pcm);
    out
}

fn click(x: u32, y: u32) {
    xdotool(&["mousemove", &x.to_string(), &y.to_string()]);
    std::thread::sleep(Duration::from_millis(150));
    xdotool(&["click", "1"]);
}

/// Someone who only has an invite: the lobby's chat is all there is, what
/// they write arrives, and once they are a member the rest opens up. Then,
/// as the owner, the switch for all of it and who sees a channel.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn a_guest_in_the_lobby_who_becomes_a_member() {
    let _display = DISPLAY.lock().await;
    let scratch = std::env::temp_dir().join(format!("schatter-guest-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let (url, claim) = server_with(scratch.join("server"), "Harbour", "on").await;
    let olivia = Identity::generate("Olivia").unwrap();
    let mut options = Options::new(&url);
    options.claim = claim;
    let (mut session, ready) = Session::connect(&olivia, &options).await.unwrap();
    let lobby = ready.channels.iter().find(|c| c.guests).unwrap().id.clone();
    let before = session
        .say(&lobby, "said before Mo came", None)
        .await
        .unwrap();
    wait(&mut session, "the first message", |f| match f {
        Frame::Message { m } if m.id == before => Some(()),
        _ => None,
    })
    .await;
    session
        .act(&Action::InviteCreate {
            max_uses: None,
            expires_in: None,
        })
        .await
        .unwrap();
    let invite = wait(&mut session, "an invite", |f| match f {
        Frame::Invite { code } => Some(code.clone()),
        _ => None,
    })
    .await;
    let mut app = App::start(
        &["--address", &url, "--invite", &invite, "--name", "Mo"],
        &scratch.join("app"),
    );
    // One channel: the others are not there for a guest.
    app.expect("a guest's channels", |l| {
        l == "TRACE ready members=2 channels=1"
    })
    .await;
    let mo = wait(&mut session, "Mo", |f| match f {
        Frame::Member { member } if member.name == "Mo" => Some(member.id.clone()),
        _ => None,
    })
    .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    // The lobby's chat is open already.
    xdotool(&["type", "--delay", "15", "hello from the lobby"]);
    xdotool(&["key", "Return"]);
    wait(&mut session, "what the guest wrote", |f| match f {
        Frame::Message { m } if m.author == mo && m.channel == lobby => Some(()),
        _ => None,
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("guest-1-lobby");

    session
        .act(&Action::Role {
            user: mo.clone(),
            role: Role::Regular,
        })
        .await
        .unwrap();
    app.expect("a member's channels", |l| {
        l == "TRACE ready members=2 channels=3"
    })
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("guest-2-member");

    // Mo owns the server now, and looks at what the owner sets.
    session
        .act(&Action::Role {
            user: mo,
            role: Role::Owner,
        })
        .await
        .unwrap();
    app.expect("the owner's channels", |l| l.starts_with("TRACE ready"))
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("guest-3-owner");
    // Who sees the lobby, in its settings: beside its row when pointed at.
    xdotool(&["mousemove", "240", "311"]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("guest-4-row");
    click(326, 311);
    app.expect("the lobby's settings", |l| {
        l == "TRACE dialog channel-settings"
    })
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("guest-5-visible");
    xdotool(&["key", "Escape"]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    // The switch, in the server's settings.
    click(209, 105);
    tokio::time::sleep(Duration::from_millis(500)).await;
    click(233, 403);
    app.expect("the server's settings", |l| {
        l == "TRACE dialog server-settings"
    })
    .await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    screenshot("guest-6-switch");
    // Off at once; on is asked about.
    click(572, 588);
    let mode = |on: bool| {
        move |f: &Frame| match f {
            Frame::Server { server } if server.guests == on => Some(()),
            _ => None,
        }
    };
    wait(&mut session, "guest mode off", mode(false)).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    click(572, 588);
    app.expect("the question", |l| l == "TRACE dialog guest-mode")
        .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    screenshot("guest-7-ask");
    // There is a lobby and nobody to promote: only yes is left to say.
    click(992, 612);
    wait(&mut session, "guest mode on", mode(true)).await;
}
