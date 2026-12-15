//! The screen under Wayland, through the desktop's portal and PipeWire, as
//! the program asks for it. Run by `native/wayland.sh`: the real
//! `xdg-desktop-portal` and PipeWire, with a stand-in where a compositor's
//! backend would choose and record the screen (a compositor needs a GPU's
//! render node to hand the portal a screen, which there is none of here).
//! The stand-in answers the screen-cast calls with a PipeWire video stream
//! of one colour, which the script's GStreamer pipeline plays.
#![cfg(target_os = "linux")]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use schatter_video::wayland::Portal;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

type Results = HashMap<String, OwnedValue>;

/// The backend's side of the screen cast: what the person would choose is
/// the node `node`; what was asked is kept.
struct Backend {
    node: u32,
    asked: Arc<Mutex<Vec<String>>>,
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
        self.asked.lock().unwrap().push("create".into());
        (0, Results::new())
    }

    fn select_sources(
        &self,
        _handle: ObjectPath<'_>,
        _session: ObjectPath<'_>,
        _app_id: String,
        options: HashMap<String, OwnedValue>,
    ) -> (u32, Results) {
        let types = options
            .get("types")
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0);
        self.asked
            .lock()
            .unwrap()
            .push(format!("select types={types}"));
        (0, Results::new())
    }

    fn start(
        &self,
        _handle: ObjectPath<'_>,
        _session: ObjectPath<'_>,
        _app_id: String,
        _parent: String,
        _options: HashMap<String, OwnedValue>,
    ) -> (u32, Results) {
        self.asked.lock().unwrap().push("start".into());
        let mut props: HashMap<String, Value<'static>> = HashMap::new();
        props.insert("source_type".into(), Value::from(1u32));
        let streams = vec![(self.node, props)];
        let mut results = Results::new();
        results.insert(
            "streams".into(),
            OwnedValue::try_from(Value::from(streams)).unwrap(),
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

#[test]
#[ignore = "needs xdg-desktop-portal, PipeWire and the stream of wayland.sh"]
fn the_portal_hands_over_the_screen_it_was_given() {
    let hex = std::env::var("SCHATTER_PAINTED").expect("SCHATTER_PAINTED");
    let n = u32::from_str_radix(&hex, 16).unwrap();
    let (r, g, b) = ((n >> 16) as u8, (n >> 8) as u8, n as u8);
    let node = node_named("schatter-test-screen").expect("the test's stream in PipeWire");
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let _backend = zbus::blocking::connection::Builder::session()
        .unwrap()
        .name("org.freedesktop.impl.portal.desktop.schattertest")
        .unwrap()
        .serve_at(
            "/org/freedesktop/portal/desktop",
            Backend {
                node,
                asked: asked.clone(),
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
    std::thread::sleep(std::time::Duration::from_secs(2));

    let mut portal = Portal::start(false).expect("the portal");
    let mut last = None;
    for _ in 0..5 {
        last = Some(portal.grab().expect("a picture"));
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let picture = last.unwrap();
    // The stream sends the same colour ten times a second: a new picture
    // that shows what the last one did is no change, and a look before
    // the next one comes is none either.
    for _ in 0..3 {
        std::thread::sleep(std::time::Duration::from_millis(250));
        let (again, changed) = portal.look().expect("a picture");
        assert!(!changed, "the same screen again is no change");
        assert_eq!(*again, picture);
    }
    let (_, changed) = portal.look().expect("a picture");
    assert!(!changed);
    let painted = picture
        .bgra
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| {
            let near = |a: u8, b: u8| (i32::from(a) - i32::from(b)).abs() <= 3;
            near(p[2], r) && near(p[1], g) && near(p[0], b)
        })
        .count();
    let all = (picture.width * picture.height) as usize;
    println!(
        "{}x{} through the portal, {painted} of {all} pixels #{hex}; asked: {:?}",
        picture.width,
        picture.height,
        asked.lock().unwrap()
    );
    assert_eq!((picture.width, picture.height), (640, 360));
    assert!(
        painted * 10 >= all * 9,
        "{painted} of {all} pixels are #{hex}"
    );
    // A monitor or a window was asked for, as the program offers both.
    assert!(
        asked
            .lock()
            .unwrap()
            .contains(&"select types=3".to_string())
    );
    drop(portal);
    let _ = frontend.kill();
    let _ = frontend.wait();
}
