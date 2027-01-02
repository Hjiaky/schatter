//! Encrypted channels from the outside: the program as one person, clients
//! made of the core as the others, and the real server between them. What
//! goes out is read at the other ends and in the server's directory; what
//! comes in and how a channel stands is read in the program's trace, and how
//! it looks in the pictures. Run by `./e2e.sh`.

use std::io::BufRead as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use clap::Parser as _;
use schatter_core::wire::{Access, Action, Frame, Message, Request, Role};
use schatter_core::{Devices, Event, Identity, Options, Seal, Session, State};
use schatter_server::Server;
use schatter_server::config::Config;

fn xdotool(args: &[&str]) {
    let status = Command::new("xdotool")
        .args(args)
        .status()
        .expect("xdotool runs");
    assert!(status.success(), "xdotool {args:?}");
}

fn click((x, y): (u32, u32)) {
    xdotool(&["mousemove", &x.to_string(), &y.to_string()]);
    std::thread::sleep(Duration::from_millis(250));
    xdotool(&["click", "1"]);
}

fn write(text: &str) {
    xdotool(&["type", "--delay", "15", text]);
}

fn key(name: &str) {
    xdotool(&["key", name]);
}

async fn pause(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

fn screenshot(name: &str) {
    if let Ok(dir) = std::env::var("E2E_SHOTS") {
        std::thread::sleep(Duration::from_millis(900));
        let _ = Command::new("import")
            .args(["-window", "root", &format!("{dir}/encrypted-{name}.png")])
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
    /// Says so if anything was opened or picked since: nobody did that.
    fn nothing_opened(&self) {
        while let Ok(line) = self.lines.try_recv() {
            println!("  app: {line}");
            let by_itself = [
                "TRACE dialog ",
                "TRACE channel ",
                "TRACE menu ",
                "TRACE card ",
            ];
            let opened = by_itself.iter().any(|start| line.starts_with(start));
            assert!(!opened, "{line}");
        }
    }

    fn start(args: &[&str], dir: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_schatter-native"))
            .args(args)
            .arg("--trace")
            .env("SCHATTER_NATIVE_DIR", dir)
            .env("SCHATTER_AUDIO", "null")
            .env("SCHATTER_RETRY_SCALE", "0.1")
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

    async fn expect(&self, what: &str, fits: impl Fn(&str) -> bool) -> String {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            while let Ok(line) = self.lines.try_recv() {
                if !line.starts_with("TRACE drawn") {
                    println!("  app: {line}");
                }
                if fits(&line) {
                    return line;
                }
            }
            if Instant::now() > deadline {
                screenshot("failed");
                panic!("the program never said: {what}");
            }
            pause(20).await;
        }
    }

    /// The channel stands so, with so many people in it.
    async fn stands(&self, name: &str, is: &str, people: usize) -> String {
        let start = format!("TRACE encrypted {name} {{\"is\":\"{is}\"");
        let people = format!("people={people} ");
        self.expect(&format!("{start} {people}"), |l| {
            l.starts_with(&start) && l.contains(&people)
        })
        .await
    }

    async fn happened(&self, words: &str) {
        let line = format!("TRACE happened {words}");
        self.expect(words, |l| l == line).await;
    }

    async fn reads(&self, who: &str, text: &str) {
        let end = format!("{who} signed {text}");
        self.expect(text, |l| {
            l.starts_with("TRACE message ") && l.ends_with(&end)
        })
        .await;
    }
}

struct Harbour {
    dir: PathBuf,
    url: String,
    claim: Option<String>,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    over: Option<tokio::task::JoinHandle<()>>,
}

impl Harbour {
    async fn start(dir: PathBuf) -> Self {
        let mut harbour = Self {
            dir,
            url: String::new(),
            claim: None,
            stop: None,
            over: None,
        };
        harbour.run("127.0.0.1:0").await;
        harbour
    }

    async fn run(&mut self, listen: &str) {
        let args = [
            "schatter".to_owned(),
            format!("--listen={listen}"),
            "--voice-port=0".to_owned(),
            "--voice-ip=127.0.0.1".to_owned(),
            "--name=Harbour".to_owned(),
            "--guest-mode=off".to_owned(),
            "--open".to_owned(),
            "--trial-encrypted-channels".to_owned(),
            format!("--data-dir={}", self.dir.display()),
        ];
        let server = Server::bind(Config::parse_from(args)).await.unwrap();
        self.url = format!("http://{}", server.addr);
        if self.claim.is_none() {
            self.claim.clone_from(&server.claim_token);
        }
        let (stop, stopped) = tokio::sync::oneshot::channel();
        self.stop = Some(stop);
        self.over = Some(tokio::spawn(async move {
            let _ = server
                .serve(async {
                    let _ = stopped.await;
                })
                .await;
        }));
    }

    /// Ends it, lets `between` at its files, and starts it where it was.
    async fn stopped(&mut self, between: impl FnOnce(&Path)) {
        drop(self.stop.take());
        if let Some(over) = self.over.take() {
            let ended = tokio::time::timeout(Duration::from_secs(20), over);
            ended.await.expect("the server does not end").unwrap();
        }
        between(&self.dir);
        let at = self.url.trim_start_matches("http://").to_owned();
        self.run(&at).await;
    }
}

fn copy(from: &Path, to: &Path) {
    let _ = std::fs::remove_dir_all(to);
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        match entry.file_type().unwrap().is_dir() {
            true => copy(&entry.path(), &to),
            false => drop(std::fs::copy(entry.path(), to).unwrap()),
        }
    }
}

/// Whether a file under `dir` holds `needle` as it is.
fn holds(dir: &Path, needle: &str) -> bool {
    std::fs::read_dir(dir).unwrap().flatten().any(|e| {
        let path = e.path();
        if path.is_dir() {
            return holds(&path, needle);
        }
        let bytes = std::fs::read(&path).unwrap_or_default();
        bytes.windows(needle.len()).any(|w| w == needle.as_bytes())
    })
}

/// Somebody else, with a client made of the core.
struct Person {
    me: Identity,
    devices: Devices,
    session: Session,
    state: State,
    frames: Vec<Frame>,
}

impl Person {
    async fn new(at: &Harbour, scratch: &Path, me: Identity, kind: &str) -> Self {
        let dir = scratch.join(format!("{}-{kind}", me.name));
        let devices = Devices::new(kind, dir, None);
        let mut options = Options::new(&at.url);
        options.devices = Some(devices.clone());
        options.claim = at.claim.clone().filter(|_| me.name == "Olivia");
        let (session, ready) = Session::connect(&me, &options).await.unwrap();
        let mut person = Self {
            me,
            devices,
            session,
            state: State::new(ready),
            frames: Vec::new(),
        };
        person
            .until("a device", |p| !p.state.devices.is_empty())
            .await;
        // What is answered next came after its key package.
        person
            .session
            .request(Request::MembersGet { ids: Vec::new() })
            .await
            .unwrap();
        person
            .until("the package", |p| {
                p.frames.iter().any(|f| matches!(f, Frame::Members { .. }))
            })
            .await;
        person
    }

    async fn again(&mut self, at: &Harbour) {
        let mut options = Options::new(&at.url);
        options.devices = Some(self.devices.clone());
        let (session, ready) = Session::connect(&self.me, &options).await.unwrap();
        self.session = session;
        self.state.apply(&Frame::Ready(Box::new(ready)));
    }

    fn id(&self) -> String {
        self.me.id().to_owned()
    }

    async fn until(&mut self, what: &str, is: impl Fn(&Self) -> bool) {
        let done = tokio::time::timeout(Duration::from_secs(20), async {
            while !is(self) {
                match self.session.next().await {
                    Some(Event::Frame(frame)) => {
                        self.state.apply(&frame);
                        self.frames.push(frame);
                    }
                    other => panic!("waiting for {what}: {other:?}"),
                }
            }
        });
        assert!(done.await.is_ok(), "{} waited for: {what}", self.me.name);
    }

    async fn people(&mut self, channel: &str, n: usize) {
        self.until(&format!("{n} people"), |p| {
            let e = p.state.encrypted(channel);
            e.is_some_and(|e| e.access == Access::Open && e.readers.len() == n)
        })
        .await;
    }

    async fn acted(&mut self, act: &str) {
        self.until("that it was done", |p| {
            p.frames.iter().any(|f| match f {
                Frame::Acted { id } => id == act,
                Frame::Error { reference, .. } if reference.as_deref() == Some(act) => {
                    panic!("refused: {f:?}")
                }
                _ => false,
            })
        })
        .await;
    }

    async fn let_in(&mut self, channel: &str, who: &[String]) {
        let act = self.session.let_in(channel, who).await.unwrap();
        self.acted(&act).await;
    }

    fn message(&self, text: &str) -> Option<&Message> {
        self.frames.iter().rev().find_map(|f| match f {
            Frame::Message { m } if m.content == text => Some(m),
            _ => None,
        })
    }

    async fn reads(&mut self, text: &str) -> Message {
        self.until(text, |p| p.message(text).is_some()).await;
        self.message(text).unwrap().clone()
    }

    fn channel(&self, name: &str) -> Option<String> {
        let c = self.state.channels.iter().find(|c| c.name == name);
        c.map(|c| c.id.clone())
    }
}

/// A place for everything a test keeps, and the program's look in it.
fn scratch(name: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("schatter-enc-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let app = dir.join("app");
    std::fs::create_dir_all(&app).unwrap();
    look(&app, "moss-dark", "en");
    (dir, app)
}

fn look(app: &Path, theme: &str, language: &str) {
    let settings = format!(r#"{{"theme":"{theme}","language":"{language}"}}"#);
    std::fs::write(app.join("settings.json"), settings).unwrap();
}

/// Olivia, whose server it is, and Mo, who is the program and an admin.
async fn two(dir: &Path, app_dir: &Path) -> (Harbour, Person, App, String) {
    let harbour = Harbour::start(dir.join("server")).await;
    let olivia = Identity::generate("Olivia").unwrap();
    let mut olivia = Person::new(&harbour, dir, olivia, "desktop").await;
    let app = App::start(&["--address", &harbour.url, "--name", "Mo"], app_dir);
    app.expect("its state", |l| l.starts_with("TRACE ready members=2"))
        .await;
    app.expect("its device", |l| l == "TRACE devices 1 new=0")
        .await;
    let mo = |p: &Person| {
        let all = p.state.members.values();
        all.into_iter()
            .find(|m| m.name == "Mo")
            .map(|m| m.id.clone())
    };
    olivia.until("Mo", |p| mo(p).is_some()).await;
    let mo = mo(&olivia).unwrap();
    let admin = Action::Role {
        user: mo.clone(),
        role: Role::Admin,
    };
    let act = olivia.session.act(&admin).await.unwrap();
    olivia.acted(&act).await;
    (harbour, olivia, app, mo)
}

/// The program makes an encrypted channel by its dialog, and is in it.
async fn make(app: &App, name: &str) {
    click(NEW_TEXT);
    app.expect("the dialog", |l| l == "TRACE dialog create-channel")
        .await;
    pause(400).await;
    write(name);
    click(ENCRYPT);
    pause(400).await;
    screenshot("1-make");
    click(CREATE);
    app.stands(name, "open", 1).await;
    app.expect("that it is opened", |l| l.starts_with("TRACE channel "))
        .await;
    pause(300).await;
}

/// Lets in whoever is first in the list of the people there are.
async fn let_in_first(app: &App, at: (u32, u32), shot: Option<&str>) {
    click(SEAL);
    app.expect("who can read it", |l| l == "TRACE dialog readers")
        .await;
    pause(700).await;
    click(at);
    pause(400).await;
    if let Some(shot) = shot {
        screenshot(shot);
    }
    // The question has the keys.
    key("Return");
}

/// What the server holds of a channel that is not encrypted.
async fn said_in(person: &mut Person, channel: &str) -> Vec<String> {
    let n = person.frames.len();
    let request = Request::History {
        channel: channel.into(),
        before: None,
        after: None,
        around: None,
        limit: None,
    };
    person.session.request(request).await.unwrap();
    let page = |p: &Person| {
        p.frames.iter().skip(n).find_map(|f| match f {
            Frame::History {
                channel: c,
                messages,
                ..
            } if c == channel => Some(messages.iter().map(|m| m.content.clone()).collect()),
            _ => None,
        })
    };
    person.until("a page", |p| page(p).is_some()).await;
    page(person).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn a_channel_is_made_shared_and_taken_away() {
    let (dir, app_dir) = scratch("life");
    let (harbour, mut olivia, app, mo) = two(&dir, &app_dir).await;
    let ada = Identity::generate("Ada").unwrap();
    let mut ada = Person::new(&harbour, &dir, ada, "web").await;
    pause(800).await;

    // ---- made, with what is different about it said first
    make(&app, "secret").await;
    screenshot("2-begin");
    write("Nobody reads this but me.");
    key("Return");
    app.reads("Mo", "Nobody reads this but me.").await;
    olivia
        .until("its row", |p| p.channel("secret").is_some())
        .await;
    let secret = olivia.channel("secret").unwrap();
    assert!(
        olivia.state.encrypted(&secret).is_none(),
        "she is not in it"
    );

    // ---- shared
    let_in_first(&app, FIRST_IN, Some("3-let-in")).await;
    app.happened("Mo added Ada").await;
    let line = app.stands("secret", "open", 2).await;
    ada.people(&secret, 2).await;
    let code = ada.state.encrypted(&secret).unwrap().code.clone();
    assert!(line.ends_with(&format!("code={code}")), "{line}");
    pause(600).await;
    screenshot("4-two-readers");
    key("Escape");
    pause(400).await;
    let meta = format!(r#"{{"at":["{mo}"]}}"#);
    ada.session
        .say(&secret, &format!("Hello, <@{mo}>."), Some(&meta))
        .await
        .unwrap();
    app.reads("Ada", &format!("Hello, <@{mo}>.")).await;
    write("Welcome, Ada.");
    key("Return");
    let m = ada.reads("Welcome, Ada.").await;
    assert!(m.verified && m.seal == Seal::Open);
    // Somebody who came later reads nothing from before.
    assert!(ada.message("Nobody reads this but me.").is_none());
    key("ctrl+e");
    pause(400).await;
    screenshot("5-ephemeral");
    write("Read and forgotten.");
    key("Return");
    ada.until("an ephemeral message", |p| {
        p.frames.iter().any(|f| {
            matches!(f, Frame::Eph { e }
                if e.content == "Read and forgotten." && e.seal == Seal::Open)
        })
    })
    .await;
    key("ctrl+e");
    let phone = Person::new(&harbour, &dir, ada.me.clone(), "android").await;
    app.happened("Ada uses a new device (Android)").await;
    drop(phone);
    pause(500).await;
    screenshot("6-chat");
    xdotool(&["mousemove", "260", "227", "click", "3"]);
    pause(500).await;
    screenshot("6-menu");
    click(MENU_SETTINGS);
    pause(900).await;
    screenshot("6-settings");
    key("Escape");
    pause(400).await;

    // ---- a second keeper, who takes the program's person out while they type
    click(SEAL);
    pause(900).await;
    screenshot("7-readers");
    click(KEEP_SECOND);
    app.happened("Mo made Ada a manager").await;
    pause(400).await;
    screenshot("8-keepers");
    key("Escape");
    pause(400).await;

    // Whoever is taken out while they type types on nowhere.
    let typing = std::thread::spawn(|| {
        let text = "This line is for the people in here.\nAnd so is this one, and this.\n";
        xdotool(&["type", "--delay", "60", text]);
    });
    pause(900).await;
    let out = ada
        .session
        .take_out(&secret, std::slice::from_ref(&mo))
        .await
        .unwrap();
    ada.acted(&out).await;
    app.stands("secret", "closed", 0).await;
    typing.join().unwrap();
    for name in ["Return", "space", "Return"] {
        key(name);
    }
    pause(700).await;
    app.nothing_opened();
    // (An admin still sees that it is there.)
    screenshot("9-closed-admin");
    let general = olivia.channel("general").unwrap();
    assert_eq!(said_in(&mut olivia, &general).await, [""; 0]);

    // ---- as an admin outside: its list, and off it
    ada.let_in(&secret, &[olivia.id()]).await;
    olivia.people(&secret, 2).await;
    click(SEAL);
    app.expect("who is on its list", |l| l == "TRACE dialog readers")
        .await;
    pause(700).await;
    screenshot("10-readers-admin");
    click(OFF_FIRST);
    pause(500).await;
    screenshot("10-take-out");
    key("Return");
    let first = if olivia.id() < ada.id() {
        &mut olivia
    } else {
        &mut ada
    };
    first
        .until("that an admin took them out", |p| {
            let e = p.state.encrypted(&secret);
            e.is_some_and(|e| matches!(e.access, Access::Closed { .. }))
        })
        .await;
    key("Escape");

    // ---- one that is deleted while the program's person types in it
    let (act, plans) = olivia.session.create_encrypted("plans").await.unwrap();
    olivia.acted(&act).await;
    olivia.people(&plans, 1).await;
    olivia.let_in(&plans, std::slice::from_ref(&mo)).await;
    app.stands("plans", "open", 2).await;
    pause(500).await;
    click(THIRD_CHANNEL);
    app.expect("it opens", |l| l == format!("TRACE channel {plans}"))
        .await;
    write("I am in.");
    key("Return");
    olivia.reads("I am in.").await;
    let typing = std::thread::spawn(|| {
        let text = "Nobody else may read this.\nNor this line here, whatever happens.\n";
        xdotool(&["type", "--delay", "60", text]);
    });
    pause(900).await;
    let id = plans.clone();
    let act = olivia.session.act(&Action::ChannelDelete { id }).await;
    olivia.acted(&act.unwrap()).await;
    app.expect("that it is gone", |l| l == format!("TRACE left {plans}"))
        .await;
    typing.join().unwrap();
    for name in ["Return", "space", "Return"] {
        key(name);
    }
    write("Nor this.");
    key("Return");
    pause(700).await;
    app.nothing_opened();
    screenshot("11-left");
    assert_eq!(said_in(&mut olivia, &general).await, [""; 0]);
    // Only a press opens another, with a line of its own.
    click(GENERAL);
    app.expect("a channel is picked", |l| {
        l == format!("TRACE channel {general}")
    })
    .await;
    pause(300).await;
    write("This is for everybody.");
    key("Return");
    app.reads("Mo", "This is for everybody.").await;
    assert_eq!(
        said_in(&mut olivia, &general).await,
        ["This is for everybody."]
    );

    // ---- nothing of it lies open, there or here
    drop(app);
    let said = [
        "Nobody reads this",
        "Welcome, Ada",
        "Read and forgotten",
        "I am in.",
        "Hello, <@",
    ];
    for word in said {
        assert!(!holds(&harbour.dir, word), "the server keeps {word:?}");
        assert!(!holds(&app_dir, word), "the program keeps {word:?} open");
    }
    assert!(
        holds(&harbour.dir, "This is for everybody."),
        "not the place"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A server that was set back to a backup: what is behind says so and is
/// repaired, what is not there any more is missing, and whoever types
/// meanwhile types nowhere.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn a_server_that_was_set_back() {
    let (dir, app_dir) = scratch("back");
    let (mut harbour, mut olivia, app, _) = two(&dir, &app_dir).await;
    let ada = Identity::generate("Ada").unwrap();
    let mut ada = Person::new(&harbour, &dir, ada, "web").await;
    let general = olivia.channel("general").unwrap();
    pause(800).await;
    make(&app, "secret").await;
    let_in_first(&app, FIRST_IN, None).await;
    app.stands("secret", "open", 2).await;
    key("Escape");
    pause(400).await;
    write("Before the backup.");
    key("Return");
    ada.reads("Before the backup.").await;

    let backup = dir.join("backup");
    harbour.stopped(|data| copy(data, &backup)).await;
    app.stands("secret", "open", 2).await;
    // The line has the keys again, and what is written in it still goes there.
    pause(600).await;
    write("After it.");
    key("Return");
    app.reads("Mo", "After it.").await;
    let_in_first(&app, FIRST_OF_TWO, None).await;
    app.stands("secret", "open", 3).await;
    key("Escape");
    pause(400).await;
    make(&app, "later").await;
    write("This one the backup does not know.");
    key("Return");
    app.reads("Mo", "This one the backup does not know.").await;

    let typing = std::thread::spawn(|| {
        let text = "One line while it is away.\nAnd another one of them.\n".repeat(3);
        xdotool(&["type", "--delay", "40", &text]);
    });
    harbour.stopped(|data| copy(&backup, data)).await;
    app.expect("that it is missing", |l| {
        l.starts_with("TRACE encrypted later ") && l.contains("missing=true")
    })
    .await;
    typing.join().unwrap();
    key("Return");
    pause(600).await;
    app.nothing_opened();
    screenshot("12-missing");
    olivia.again(&harbour).await;
    assert_eq!(said_in(&mut olivia, &general).await, [""; 0]);
    click(FORGET);
    app.expect("the question", |l| l == "TRACE dialog confirm")
        .await;
    screenshot("13-forget");
    key("Return");
    pause(600).await;

    click(SECRET);
    pause(700).await;
    screenshot("14-set-back");
    click(REPAIR);
    pause(700).await;
    xdotool(&["mousemove", "800", "600"]);
    xdotool(&["click", "--repeat", "20", "5"]);
    pause(700).await;
    screenshot("15-repair");
    click(REPAIR_GO);
    app.stands("secret", "open", 3).await;
    key("Escape");
    pause(500).await;
    ada.again(&harbour).await;
    ada.people(&app_channel(&olivia, "secret"), 3).await;
    write("And on we go.");
    key("Return");
    ada.reads("And on we go.").await;
    screenshot("16-repaired");
    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

fn app_channel(person: &Person, name: &str) -> String {
    person.channel(name).unwrap()
}

/// One's own devices, and a server that lost what happened while this one
/// was away.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn devices_and_strangers() {
    let (dir, app_dir) = scratch("devices");
    let (mut harbour, mut olivia, app, mo) = two(&dir, &app_dir).await;
    let (act, secret) = olivia.session.create_encrypted("secret").await.unwrap();
    olivia.acted(&act).await;
    olivia.people(&secret, 1).await;
    olivia.let_in(&secret, &[mo]).await;
    app.stands("secret", "open", 2).await;
    pause(500).await;
    click(SECRET);

    // ---- another device of the program's person, and off the list again
    let me = std::fs::read_to_string(app_dir.join("identity.json")).unwrap();
    let me = || Identity::import(&me).unwrap();
    let browser = Person::new(&harbour, &dir, me(), "web").await;
    app.expect("its news", |l| l == "TRACE devices 2 new=1")
        .await;
    app.happened("Mo uses a new device (Browser)").await;
    pause(400).await;
    screenshot("20-new-device");
    click(NEW_DEVICE);
    app.expect("the settings", |l| l == "TRACE dialog settings")
        .await;
    pause(600).await;
    xdotool(&["mousemove", "900", "600"]);
    xdotool(&["click", "--repeat", "20", "5"]);
    pause(600).await;
    screenshot("21-devices");
    click(REMOVE_DEVICE);
    pause(500).await;
    screenshot("22-remove-device");
    key("Return");
    app.happened("A device of Mo was removed (Browser)").await;
    drop(browser);

    // ---- what happened while it was away, the server no longer has
    drop(app);
    let bo = Identity::generate("Bo").unwrap();
    let mut bo = Person::new(&harbour, &dir, bo, "bot").await;
    olivia.let_in(&secret, &[bo.id()]).await;
    bo.people(&secret, 3).await;
    for text in ["Hello, Bo.", "Mo is away."] {
        olivia.session.say(&secret, text, None).await.unwrap();
        bo.reads(text).await;
    }
    harbour
        .stopped(|data| {
            let lose = "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); \
                        c.execute('DELETE FROM mls_log'); c.commit()";
            let python = Command::new("python3")
                .args(["-c", lose])
                .arg(data.join("schatter.db"))
                .status();
            assert!(python.expect("python3 runs").success());
        })
        .await;
    look(&app_dir, "moss-light", "de");
    let app = App::start(&["--address", &harbour.url], &app_dir);
    app.stands("secret", "unproven", 3).await;
    pause(500).await;
    click(SECRET);
    pause(700).await;
    screenshot("23-strangers");
    // Nothing is written before somebody looked.
    write("Too early.");
    key("Return");
    olivia.again(&harbour).await;
    bo.again(&harbour).await;
    click(FINE);
    app.stands("secret", "open", 3).await;
    pause(400).await;
    click(LINE);
    write("Willkommen, Bo.");
    key("Return");
    bo.reads("Willkommen, Bo.").await;
    assert!(bo.message("Too early.").is_none());
    pause(400).await;
    screenshot("24-chat");
    click(SEAL_DE);
    pause(900).await;
    screenshot("25-readers");
    key("Escape");
    pause(400).await;
    click(NEW_TEXT);
    pause(600).await;
    write("geheim");
    click(ENCRYPT);
    pause(400).await;
    screenshot("26-make");
    key("Escape");

    // ---- the program's own device is removed from another one
    let mut phone = Person::new(&harbour, &dir, me(), "android").await;
    let native = |p: &Person| {
        let all = p.state.devices.iter();
        all.into_iter()
            .find(|d| d.kind == "native")
            .map(|d| d.key.clone())
    };
    phone.until("the program", |p| native(p).is_some()).await;
    let key_of = native(&phone).unwrap();
    phone.session.remove_device(&key_of).await.unwrap();
    app.expect("that it is out", |l| l == "TRACE device out Removed")
        .await;
    pause(600).await;
    screenshot("27-removed");
    click(OWN);
    pause(700).await;
    key("Escape");
    // Started again it is listed no such channel, and says why.
    drop(app);
    let app = App::start(&["--address", &harbour.url], &app_dir);
    app.expect("that it is still out", |l| l == "TRACE device out Removed")
        .await;
    pause(900).await;
    screenshot("27-removed-again");
    click(OUT_OWN);
    app.expect("the settings", |l| l == "TRACE dialog settings")
        .await;
    pause(700).await;
    xdotool(&["mousemove", "900", "600"]);
    xdotool(&["click", "--repeat", "20", "5"]);
    pause(600).await;
    screenshot("28-removed-settings");

    // ---- and used again: another device, which reads what it could
    click(AGAIN);
    app.expect("another connection", |l| l == "TRACE status online")
        .await;
    app.stands("secret", "open", 3).await;
    key("Escape");
    pause(600).await;
    click(SECRET);
    pause(600).await;
    screenshot("29-again");
    write("Wieder da.");
    key("Return");
    bo.reads("Wieder da.").await;
    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Where things are in the window, which `openbox` puts in the middle of a
/// screen of 1600 by 1000.
const NEW_TEXT: (u32, u32) = (398, 157);
const ENCRYPT: (u32, u32) = (624, 500);
const CREATE: (u32, u32) = (944, 797);
const SEAL: (u32, u32) = (1140, 105);
const SEAL_DE: (u32, u32) = (1130, 105);
const FIRST_IN: (u32, u32) = (1007, 732);
/// The same, once there are two in it, one in a browser.
const FIRST_OF_TWO: (u32, u32) = (1007, 805);
const KEEP_SECOND: (u32, u32) = (895, 471);
const OFF_FIRST: (u32, u32) = (998, 561);
const GENERAL: (u32, u32) = (260, 191);
const SECRET: (u32, u32) = (260, 227);
const THIRD_CHANNEL: (u32, u32) = (260, 263);
const MENU_SETTINGS: (u32, u32) = (304, 326);
const LINE: (u32, u32) = (800, 887);
const FORGET: (u32, u32) = (221, 235);
const REPAIR: (u32, u32) = (1166, 862);
const REPAIR_GO: (u32, u32) = (635, 837);
const NEW_DEVICE: (u32, u32) = (862, 218);
const REMOVE_DEVICE: (u32, u32) = (1099, 834);
const FINE: (u32, u32) = (1196, 859);
const OUT_OWN: (u32, u32) = (235, 260);
const AGAIN: (u32, u32) = (792, 800);
const OWN: (u32, u32) = (1180, 862);
