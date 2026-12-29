//! Schatter as a desktop program written in Rust: text, voice and screen
//! sharing on `schatter-core`, drawn with Rune.
//!
//! ```text
//! schatter-native [--address URL] [--invite CODE | --claim TOKEN] [--name NAME] [--trace]
//! ```
//!
//! Without arguments it goes to the server it used last, or asks. With
//! `--trace` it prints what happens, one line each, for tests.

// A window and no console on Windows; a debug build keeps the console.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(test)]
mod attack;
mod attention;
mod capslock;
mod cases;
mod changelog;
mod desktop;
mod effects;
mod elsewhere;
mod fetch;
mod film;
mod icon;
mod idb;
mod inbox;
mod keyring;
mod leveldb;
mod migrate;
mod names;
mod net;
mod offer;
mod online;
mod play;
mod rate;
mod readmarks;
mod retry;
mod skin;
mod sounds;
mod stage;
mod still;
mod store;
mod strip;
mod toast;
mod ui;
mod unbox;
mod update;
// fix-08: the reproductions of verification 04 (R12-1, R12-2, R12-4),
// now guards (docs/review/verify-04-native-store.md).
#[cfg(test)]
#[path = "../tests/verify_store/mod.rs"]
mod verify_store;

use std::sync::Arc;

struct Stderr;

impl log::Log for Stderr {
    /// Warnings of everything, and what this program's own crates note
    /// once and in passing: no tray, no sound device, which encoder a
    /// shared screen is encoded on and why not the graphics card's.
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Warn
            || (m.level() <= log::Level::Info && m.target().starts_with("schatter_"))
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("[{}] {}: {}", r.level(), r.target(), r.args());
        }
    }
    fn flush(&self) {}
}

#[derive(Default)]
struct Args {
    address: Option<String>,
    invite: Option<String>,
    claim: Option<String>,
    name: Option<String>,
    trace: bool,
}

fn args() -> Result<Args, String> {
    let mut args = Args::default();
    let mut given = std::env::args().skip(1);
    while let Some(arg) = given.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) => (flag.to_owned(), Some(value.to_owned())),
            None => (arg.clone(), None),
        };
        let mut value = || {
            inline
                .clone()
                .or_else(|| given.next())
                .ok_or(format!("{flag} needs a value"))
        };
        match flag.as_str() {
            "--address" => args.address = Some(value()?),
            "--invite" => args.invite = Some(value()?),
            "--claim" => args.claim = Some(value()?),
            "--name" => args.name = Some(value()?),
            "--trace" => args.trace = true,
            "--version" => {
                println!("schatter-native {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--help" | "-h" => {
                println!(
                    "schatter-native {}\n\n  --address URL    the server (https://host[:port])\n  --invite CODE    an invite, for a server you are not a member of\n  --claim TOKEN    the token a server prints at its first start\n  --name NAME      what to be called\n  --trace          print what happens, for tests",
                    env!("CARGO_PKG_VERSION")
                );
                std::process::exit(0);
            }
            // A file opened with the program (an identity's): Rune hands
            // it to the window (`App::on_open_files`), from this start or
            // from a later one.
            other if is_opened_file(other) => {}
            other => return Err(format!("unknown argument {other} (try --help)")),
        }
    }
    Ok(args)
}

#[cfg(test)]
#[test]
fn only_a_file_opened_with_the_program_is_an_argument_without_a_flag() {
    let file = std::env::temp_dir().join(format!("schatter-opened-{}", std::process::id()));
    std::fs::write(&file, b"{}").unwrap();
    assert!(is_opened_file(file.to_str().unwrap()));
    assert!(is_opened_file("file:///tmp/a.schatter-identity"));
    assert!(is_opened_file("FILE:///tmp/a"));
    assert!(!is_opened_file("a.schatter-identity"), "relative");
    assert!(
        !is_opened_file(std::env::temp_dir().to_str().unwrap()),
        "a folder"
    );
    assert!(!is_opened_file("--name"));
    assert!(!is_opened_file("https://chat.example.org"));
    let _ = std::fs::remove_file(&file);
}

/// Whether an argument is a file the desktop opens with this program: a
/// `file:` URI (Linux, `%U`) or a whole path to a file there (Windows,
/// `"%1"`).
fn is_opened_file(arg: &str) -> bool {
    arg.get(..5)
        .is_some_and(|s| s.eq_ignore_ascii_case("file:"))
        || {
            let path = std::path::Path::new(arg);
            path.is_absolute() && path.is_file()
        }
}

/// The voice gate as `SCHATTER_GATE` would have it for this run, for
/// tests: `off` sends the microphone as it is captured (always, not
/// cleaned), `always` sends it always and cleaned, `voice` only while a
/// voice is heard. Anything else leaves `saved` as it is.
fn gate_from_env(saved: schatter_gate::Settings, value: Option<&str>) -> schatter_gate::Settings {
    use schatter_gate::{Mode, Settings};
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("off") => Settings {
            mode: Mode::Always,
            clean: false,
            level: false,
            ..saved
        },
        Some("always") => Settings {
            mode: Mode::Always,
            clean: true,
            level: true,
            ..saved
        },
        Some("voice") => Settings {
            mode: Mode::Voice,
            ..saved
        },
        _ => saved,
    }
}

fn main() {
    log::set_logger(&Stderr).ok();
    log::set_max_level(log::LevelFilter::Info);
    let args = match args() {
        Ok(args) => args,
        Err(why) => {
            eprintln!("{why}");
            std::process::exit(2);
        }
    };
    let store = match store::Store::open() {
        Ok(store) => store,
        Err(why) => {
            eprintln!("{why}");
            std::process::exit(1);
        }
    };
    // One program for what is kept in one place, as the desktop app is
    // one: a second start shows the window of the first and ends, before
    // it has read or written a file there. No argument is a link to hand
    // over (the scheme named is nobody's), so `--address http://…` is not
    // taken for one, and every later start only shows the window.
    rune::url_schemes(["schatter"]);
    if !rune::single_instance(&store::instance_id(store.dir())) {
        if args.trace {
            println!("TRACE second");
        }
        return;
    }
    // The key the identities are sealed with is asked of the system's
    // keyring, and what is not sealed yet is (`store/seal.rs`). One that is
    // open answers at once; one that is not may ask the person, for which
    // the window does not wait.
    let store = Arc::new(store);
    let first = !store.has_identity();
    let ring = store.begin(true);
    let said = ring.recv_timeout(keyring::ANSWER + std::time::Duration::from_millis(500));
    // The first start: what the desktop app left on this machine is
    // taken over, if it left anything (`migrate.rs`).
    let mut moved = if first {
        migrate::first_start(&store)
    } else {
        None
    };
    // One that is sealed and does not open is said in the window, which
    // then has nobody to be. A file that cannot be read is put aside and a
    // new identity made, as the web client does, and the person is told.
    let shut = store.shut();
    let mut set_aside = None;
    let identity = if shut.is_some() {
        None
    } else {
        match store.identity_or_aside(args.name.as_deref().unwrap_or("")) {
            Ok((identity, aside)) => {
                set_aside = aside;
                Some(identity)
            }
            Err(why) => {
                // No identity can be made or kept at all (no folder to write
                // to): nothing to show a window over.
                eprintln!("{why}");
                std::process::exit(1);
            }
        }
    };

    // Begun before and left before there was a name: as at the first start.
    if !first
        && identity.as_ref().is_some_and(|i| i.name.trim().is_empty())
        && store.list().is_empty()
    {
        moved = migrate::still_sealed();
    }

    // A server asked for now; every server of the rail is connected to
    // in any case.
    let code = match (&args.claim, &args.invite) {
        (Some(claim), _) => format!("claim:{claim}"),
        (None, Some(invite)) => invite.clone(),
        (None, None) => String::new(),
    };
    let gate = gate_from_env(store.gate(), std::env::var("SCHATTER_GATE").ok().as_deref());
    let start = ui::Start {
        gate,
        name: args
            .name
            .clone()
            .unwrap_or_else(|| match (&identity, &shut) {
                (Some(identity), _) => identity.name.clone(),
                (None, Some(shut)) => shut.name.clone(),
                (None, None) => String::new(),
            }),
        address: args.address.clone().unwrap_or_default(),
        invite: code,
        moved,
        set_aside,
    };
    let me = match (&identity, &shut) {
        (Some(identity), _) => identity.id().to_owned(),
        (None, Some(shut)) => shut.id.clone(),
        (None, None) => String::new(),
    };
    let trace = args.trace;
    // Where a desktop finds the icon. Not for tests, which run a program
    // that is gone once they end.
    #[cfg(target_os = "linux")]
    if !trace && std::env::var_os("CI").is_none() {
        icon::install();
    }
    // Windows: who this program is, for the taskbar and for toasts; before
    // any window opens.
    #[cfg(windows)]
    desktop::register_identity(store.dir());
    if trace && identity.is_some() {
        println!("TRACE identity {me}");
    }

    let stage = stage::Stage::default();
    let player = film::Players::default();
    let (cmds, updates, ends) = net::ends();
    let boot = {
        let (store, stage, player) = (store.clone(), stage.clone(), player.clone());
        move |identity| net::start(identity, store, stage, player, gate, trace, ends)
    };
    let boot: ui::identity::Boot = Box::new(boot);
    // Who one is not yet, the window finds out, and starts it then.
    let boot = match identity {
        Some(identity) => {
            boot(identity);
            None
        }
        None => Some(boot),
    };

    rune::set_app_id(icon::APP_ID);
    // The window is made with its state by `init` below; `AppSpec` wants
    // a plain function too, which is never called.
    let mut spec = rune::AppSpec::new(
        "Schatter",
        (1400.0, 860.0),
        || unreachable!("the window's state is made by `init`"),
        ui::view,
    );
    spec.min_size = Some((720.0, 480.0));
    // The web client draws in the system's font (`system-ui`): Segoe UI
    // on Windows, San Francisco on macOS. Linux keeps Inter, which Rune
    // carries: there no one name is the desktop's font. Inter also stands
    // behind the system's font, should that be missing. The
    // mono slot is already the system's, as the web's is.
    if cfg!(windows) {
        spec.families = ("'Segoe UI', Inter", spec.families.1);
    } else if cfg!(target_os = "macos") {
        spec.families = ("'System Font', Inter", spec.families.1);
    }
    spec.poll = Some(|s: &mut ui::Client, _, tx| s.poll(tx));
    // Where nothing in the window has the keys, or what has them did not
    // take this one; where something has, the window's root hears them
    // first (`ui::view`).
    spec.on_key = Some(|s: &mut ui::Client, e, tx| s.key_left(e, tx));
    // Clear glass shows what is behind the window, where the desktop hands
    // it over. A window has to be made for that, and is only for that
    // theme: every other one gets the window it always had.
    // Blurring it is asked of the desktop later, once it has said that it
    // can (`ui::view`).
    // Shift, Ctrl, Alt and Super on their own can be the key to talk.
    let mut app = rune::App::new(spec).modifier_keys();
    if ui::theme::backdrop_for(&store.prefs().theme, true).is_active() && icon::see_through() {
        app = app.window_options(rune::WindowOptions {
            transparent: true,
            min_size: Some((720.0, 480.0)),
            ..Default::default()
        });
    }
    let app = app
        // Draws what Rune would, and what two themes are made of: liquid
        // metal, and clear glass.
        .compositor(effects::Effects::default())
        // Text as heavy as the web client's. Rune's default is Chromium's
        // weight on Windows and CoreText's on macOS; on Linux Chromium
        // draws lighter, hinted with whole pens, and Rune's default
        // carried a sixth more ink than it beside the web (`compare.sh`).
        // Hinted draws from outlines, so text that zooms stays sharp.
        .font_smoothing(if cfg!(target_os = "linux") {
            rune::FontSmoothing::Hinted
        } else {
            rune::FontSmoothing::default()
        })
        // The program's own arguments are not Rune's.
        .args(Vec::new())
        .on_focus(|s: &mut ui::Client, active, tx| s.fronted(active, tx))
        .on_close_request(|s: &mut ui::Client, tx| s.close_asked(tx))
        // Started once more: Rune shows the window and brings it forward.
        .on_reopen(|s: &mut ui::Client, _, _| s.reopened())
        // An identity's file opened with the program: offered to keep.
        .on_open_files(|s: &mut ui::Client, paths, tx| s.files_opened(paths, tx))
        // Where the desktop draws no menu of its own for a text field
        // (Linux), the program draws one.
        .on_field_menu(|s: &mut ui::Client, request, _| s.field_menu(request))
        .on_ready(|window| {
            attention::remember(window);
            #[cfg(target_os = "linux")]
            icon::set();
        });
    // The stage makes a screen's next picture once the window has shown
    // the one before (`stage.rs`).
    let shown = stage.clone();
    let app = app.on_frame_encoded(move |frame| match frame.outcome() {
        rune::FrameOutcome::Drawn => shown.frame(true),
        rune::FrameOutcome::Skipped => shown.frame(false),
        _ => {}
    });
    // With `--trace` the frames drawn are counted, for `measure.sh`.
    let app = if trace {
        app.on_frame_drawn(|rt| rt.state.frame_drawn())
    } else {
        app
    };
    let handle = app.handle();
    ui::Client::listen(handle.clone(), updates);
    let at_start = start.clone();
    let started = handle.clone();
    let app = app.init(move || {
        let mut s = ui::Client::new(cmds, stage, player, store, me, start.clone(), trace, handle);
        if let (Some(shut), Some(boot)) = (shut, boot) {
            s.shut(shut, boot, start);
        }
        s
    });
    // What the keyring says only now, the window hears.
    if said.is_err() {
        let waits = started.clone();
        let _ = std::thread::Builder::new()
            .name("keyring-late".into())
            .spawn(move || {
                if let Ok(said) = ring.recv() {
                    waits.update(move |s: &mut ui::Client, tx| s.ring_said(said, tx));
                }
            });
    }
    started.update(move |s: &mut ui::Client, tx| s.begin(at_start, tx));
    if let Err(why) = app.try_run() {
        eprintln!("no window: {why}");
        std::process::exit(1);
    }
    // Quit while the screen was shared with its sound.
    #[cfg(target_os = "linux")]
    schatter_share::finish(std::time::Duration::from_secs(1));
}
