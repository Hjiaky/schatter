//! The screen under Wayland, through the desktop's portal and PipeWire, as
//! the program asks for it. Run by `native/wayland.sh`: the real
//! `xdg-desktop-portal` and PipeWire, with a stand-in where a compositor's
//! backend would choose and record the screen (a compositor needs a GPU's
//! render node to hand the portal a screen, which there is none of here).
//! The stand-in answers the screen-cast calls with a PipeWire video stream
//! of one colour, which the script's GStreamer pipeline plays.
//!
//! The stand-in also does what a desktop does that is not as it should be:
//! it refuses, it cancels, it never answers, it offers no pointer, and
//! the stream it gave is ended by the script's killing the pipeline.
#![cfg(target_os = "linux")]

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use schatter_video::wayland::{Limits, Portal, Request, valid_token};
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

type Results = HashMap<String, OwnedValue>;

/// What the backend does with the next calls: the test sets it between
/// its steps.
#[derive(Default)]
struct Script {
    /// The response of `Start`: 0 chosen, 1 cancelled, 2 other.
    start_response: u32,
    /// `Start` is not answered at all.
    hang: bool,
    /// What was asked, in order.
    asked: Vec<String>,
}

/// The backend's side of the screen cast: what the person would choose is
/// the node `node`; what was asked is kept.
struct Backend {
    node: u32,
    script: Arc<Mutex<Script>>,
}

#[zbus::interface(name = "org.freedesktop.impl.portal.ScreenCast")]
impl Backend {
    fn create_session(
        &self,
        _handle: ObjectPath<'_>,
        _session: ObjectPath<'_>,
        _app_id: String,
        _options: HashMap<String, OwnedValue>,
    ) -> (u32, Results) {
        self.script.lock().unwrap().asked.push("create".into());
        (0, Results::new())
    }

    fn select_sources(
        &self,
        _handle: ObjectPath<'_>,
        _session: ObjectPath<'_>,
        _app_id: String,
        options: HashMap<String, OwnedValue>,
    ) -> (u32, Results) {
        let number = |key: &str| {
            options
                .get(key)
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(0)
        };
        self.script.lock().unwrap().asked.push(format!(
            "select types={} cursor={} persist={} restore={}",
            number("types"),
            number("cursor_mode"),
            number("persist_mode"),
            options.contains_key("restore_data")
        ));
        (0, Results::new())
    }

    async fn start(
        &self,
        _handle: ObjectPath<'_>,
        _session: ObjectPath<'_>,
        _app_id: String,
        _parent: String,
        _options: HashMap<String, OwnedValue>,
    ) -> (u32, Results) {
        let (response, hang) = {
            let mut script = self.script.lock().unwrap();
            script.asked.push("start".into());
            (script.start_response, script.hang)
        };
        if hang {
            std::future::pending::<()>().await;
        }
        if response != 0 {
            return (response, Results::new());
        }
        let mut props: HashMap<String, Value<'static>> = HashMap::new();
        props.insert("source_type".into(), Value::from(1u32));
        let streams = vec![(self.node, props)];
        let mut results = Results::new();
        results.insert(
            "streams".into(),
            OwnedValue::try_from(Value::from(streams)).unwrap(),
        );
        // What the person chose is kept for next time: the portal turns it
        // into the token the program is handed.
        results.insert(
            "persist_mode".into(),
            OwnedValue::try_from(Value::from(2u32)).unwrap(),
        );
        results.insert(
            "restore_data".into(),
            OwnedValue::try_from(Value::from((
                "schattertest".to_string(),
                1u32,
                Value::from("chosen"),
            )))
            .unwrap(),
        );
        (0, results)
    }

    #[zbus(property)]
    fn available_source_types(&self) -> u32 {
        // A monitor or a window.
        3
    }

    #[zbus(property)]
    fn available_cursor_modes(&self) -> u32 {
        // Hidden, embedded and as metadata.
        7
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        4
    }
}

/// The PipeWire node of the stream named `name`.
fn node_named(name: &str) -> Option<u32> {
    let dump = std::process::Command::new("pw-dump").output().ok()?;
    let all: serde_json::Value = serde_json::from_slice(&dump.stdout).ok()?;
    all.as_array()?.iter().find_map(|o| {
        let props = o.get("info")?.get("props")?;
        (props.get("node.name")?.as_str()? == name)
            .then(|| o.get("id")?.as_u64())
            .flatten()
            .map(|id| id as u32)
    })
}

fn request(pointer: bool, restore: Option<String>) -> (Request, Arc<AtomicBool>) {
    let stop = Arc::new(AtomicBool::new(false));
    let mut request = Request::new(pointer, stop.clone());
    request.restore = restore;
    // Waits that are shorter than a person's, so that the test is not long.
    request.limits = Limits {
        answer: Duration::from_secs(10),
        choose: Duration::from_secs(4),
        first: Duration::from_secs(5),
    };
    (request, stop)
}

fn asked(script: &Arc<Mutex<Script>>) -> Vec<String> {
    std::mem::take(&mut script.lock().unwrap().asked)
}

fn painted_share(picture: &schatter_video::Picture, rgb: (u8, u8, u8)) -> bool {
    let near = |a: u8, b: u8| (i32::from(a) - i32::from(b)).abs() <= 3;
    let all = (picture.width * picture.height) as usize;
    let painted = picture
        .bgra
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| near(p[2], rgb.0) && near(p[1], rgb.1) && near(p[0], rgb.2))
        .count();
    painted * 10 >= all * 9
}

#[test]
#[ignore = "needs xdg-desktop-portal, PipeWire and the stream of wayland.sh"]
fn the_portal_hands_over_the_screen_it_was_given() {
    let hex = std::env::var("SCHATTER_PAINTED").expect("SCHATTER_PAINTED");
    let n = u32::from_str_radix(&hex, 16).unwrap();
    let rgb = ((n >> 16) as u8, (n >> 8) as u8, n as u8);
    // The stream is started beside this test and may take a while to show
    // in PipeWire on a busy machine.
    let began = Instant::now();
    let node = loop {
        match node_named("schatter-test-screen") {
            Some(node) => break node,
            None if began.elapsed() < Duration::from_secs(20) => {
                std::thread::sleep(Duration::from_millis(200));
            }
            None => panic!("the test's stream in PipeWire"),
        }
    };

    // No portal at all, which is what a desktop without one is: told in
    // words, at once, and nothing left running.
    let began = Instant::now();
    let (none, _) = request(false, None);
    let why = Portal::start(none).err().expect("no portal, no share");
    println!("without a portal: {why}");
    assert!(why.contains("no portal"), "{why}");
    assert!(
        began.elapsed() < Duration::from_secs(8),
        "{:?}",
        began.elapsed()
    );

    let script = Arc::new(Mutex::new(Script {
        ..Default::default()
    }));
    let _backend = zbus::blocking::connection::Builder::session()
        .unwrap()
        .name("org.freedesktop.impl.portal.desktop.schattertest")
        .unwrap()
        .serve_at(
            "/org/freedesktop/portal/desktop",
            Backend {
                node,
                script: script.clone(),
            },
        )
        .unwrap()
        .build()
        .unwrap();

    // The portal looks for its backends when it starts: after this one.
    let mut frontend = std::process::Command::new(
        std::env::var("SCHATTER_PORTAL_BIN").expect("SCHATTER_PORTAL_BIN"),
    )
    .arg("-r")
    .env("XDG_CURRENT_DESKTOP", "schattertest")
    .stderr(std::process::Stdio::null())
    .spawn()
    .expect("xdg-desktop-portal");
    std::thread::sleep(Duration::from_secs(2));

    // 1. A share: the picture is the screen, as sent, and what is asked is
    // what the program offers: a monitor or a window, the pointer in it,
    // and to be remembered.
    let (first, _) = request(true, None);
    let mut portal = Portal::start(first).expect("the portal");
    let mut last = None;
    for _ in 0..5 {
        last = Some(portal.grab().expect("a picture"));
        std::thread::sleep(Duration::from_millis(200));
    }
    let picture = last.unwrap();
    println!(
        "{}x{} through the portal; asked: {:?}",
        picture.width,
        picture.height,
        script.lock().unwrap().asked
    );
    assert_eq!((picture.width, picture.height), (640, 360));
    assert!(painted_share(&picture, rgb), "the screen is not #{hex}");
    let token = portal
        .restore_token()
        .expect("a token to ask with")
        .to_owned();
    assert!(valid_token(&token), "{token}");
    let first_asked = asked(&script);
    assert!(
        first_asked.contains(&"select types=3 cursor=2 persist=2 restore=false".to_string()),
        "{first_asked:?}"
    );
    // The same frame is not made again: what is handed is what was.
    assert_eq!(portal.grab().unwrap(), portal.grab().unwrap());
    drop(portal);

    // 2. Asked with that token, the desktop is handed it, and the person's
    // choice is kept.
    let (again, _) = request(true, Some(token.clone()));
    let portal = Portal::start(again).expect("the portal, again");
    let second_asked = asked(&script);
    assert!(
        second_asked.contains(&"select types=3 cursor=2 persist=2 restore=true".to_string()),
        "{second_asked:?}"
    );
    assert!(portal.restore_token().is_some());
    drop(portal);

    // A token that is not one is not passed on.
    let (odd, _) = request(true, Some("not a token\n".into()));
    drop(Portal::start(odd).expect("the portal"));
    assert!(
        asked(&script).iter().any(|a| a.ends_with("restore=false")),
        "a token with a space in it was sent"
    );

    // 3. No pointer asked for: none. (What is done where the desktop offers
    // no pointer inside the picture is in the unit tests: the portal reads
    // what a backend offers once, when it starts.)
    let (hidden, _) = request(false, None);
    drop(Portal::start(hidden).expect("the portal"));
    assert!(asked(&script).iter().any(|a| a.contains("cursor=1")));

    // 4. The person cancels, and the desktop fails: each said in words.
    script.lock().unwrap().start_response = 1;
    let (cancelled, _) = request(true, None);
    let why = Portal::start(cancelled).err().expect("cancelled");
    println!("cancelled: {why}");
    assert_eq!(why, "no screen was chosen");
    script.lock().unwrap().start_response = 2;
    let (failing, _) = request(true, None);
    let why = Portal::start(failing).err().expect("refused");
    println!("refused: {why}");
    assert!(why.contains("would not share"), "{why}");
    script.lock().unwrap().start_response = 0;

    // 5. A desktop that never answers: the wait ends, in its time, and
    // also at once when the share is stopped, which closes the dialog that
    // was open.
    script.lock().unwrap().hang = true;
    let began = Instant::now();
    let (waiting, _) = request(true, None);
    let why = Portal::start(waiting).err().expect("no answer");
    println!("no answer after {:?}: {why}", began.elapsed());
    assert!(why.contains("did not answer"), "{why}");
    assert!(
        began.elapsed() < Duration::from_secs(8),
        "{:?}",
        began.elapsed()
    );
    let (waiting, stop) = request(true, None);
    let stopper = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            stop.store(true, Ordering::Relaxed);
        })
    };
    let began = Instant::now();
    let why = Portal::start(waiting).err().expect("stopped");
    stopper.join().unwrap();
    println!("stopped after {:?}: {why}", began.elapsed());
    assert!(why.contains("stopped"), "{why}");
    assert!(
        began.elapsed() < Duration::from_secs(3),
        "{:?}",
        began.elapsed()
    );
    script.lock().unwrap().hang = false;

    // 6. The desktop ends the stream it gave: the share ends with it, and
    // is told so, not shown for ever as it last was.
    let (last_one, _) = request(true, None);
    let mut portal = Portal::start(last_one).expect("the portal");
    portal.grab().expect("a picture");
    let pid = std::env::var("SCHATTER_STREAM_PID").expect("SCHATTER_STREAM_PID");
    assert!(
        std::process::Command::new("kill")
            .arg(&pid)
            .status()
            .unwrap()
            .success()
    );
    let began = Instant::now();
    let why = loop {
        match portal.grab() {
            Ok(_) => {
                assert!(
                    began.elapsed() < Duration::from_secs(10),
                    "the share goes on"
                );
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(why) => break why,
        }
    };
    println!("the stream ended after {:?}: {why}", began.elapsed());
    assert!(why.contains("ended") || why.contains("failed"), "{why}");
    drop(portal);

    let _ = frontend.kill();
    let _ = frontend.wait();
}
