//! Schatter as a desktop program written in Rust: text, voice and screen
//! sharing on `schatter-core`, drawn with GPUI.
//!
//! ```text
//! schatter-native [--address URL] [--invite CODE | --claim TOKEN] [--name NAME] [--trace]
//! ```
//!
//! Without arguments it goes to the server it used last, or asks. With
//! `--trace` it prints what happens, one line each, for tests.

// A window and no console on Windows; a debug build keeps the console.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod desktop;
mod fetch;
mod icon;
mod net;
mod offer;
mod play;
#[cfg(target_os = "linux")]
mod share_sound;
#[cfg(windows)]
mod share_sound {
    //! The screen's sound on Windows: WASAPI's loopback, in the audio crate.
    pub use schatter_audio::ShareSound;
}
mod sounds;
mod stage;
mod store;
mod ui;

use std::sync::Arc;

use gpui::{
    App, Application, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size,
};

struct Stderr;

impl log::Log for Stderr {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Warn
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
            other => return Err(format!("unknown argument {other} (try --help)")),
        }
    }
    Ok(args)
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
    log::set_max_level(log::LevelFilter::Warn);
    let args = match args() {
        Ok(args) => args,
        Err(why) => {
            eprintln!("{why}");
            std::process::exit(2);
        }
    };
    let prepared = store::Store::open().and_then(|store| {
        let identity = store.identity(args.name.as_deref().unwrap_or(""))?;
        Ok((Arc::new(store), identity))
    });
    let (store, identity) = match prepared {
        Ok(prepared) => prepared,
        Err(why) => {
            eprintln!("{why}");
            std::process::exit(1);
        }
    };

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
        name: args.name.clone().unwrap_or_else(|| identity.name.clone()),
        address: args.address.clone().unwrap_or_default(),
        invite: code,
    };
    let me = identity.id().to_owned();
    let trace = args.trace;
    // Where a desktop finds the icon. Not for tests, which run a program
    // that is gone once they end.
    #[cfg(target_os = "linux")]
    if !trace && std::env::var_os("CI").is_none() {
        icon::install();
    }
    if trace {
        println!("TRACE identity {}", identity.id());
    }

    let stage = stage::Stage::default();
    let (cmds, updates) = net::start(identity, store.clone(), stage.clone(), gate, trace);

    Application::new()
        .with_assets(ui::icons::Assets)
        .run(move |cx: &mut App| {
            schatter_input::bind_keys(cx);
            ui::bind_keys(cx);
            let bounds = Bounds::centered(None, size(px(1400.), px(860.)), cx);
            let opened = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Schatter".into()),
                        ..Default::default()
                    }),
                    app_id: Some(icon::APP_ID.into()),
                    ..Default::default()
                },
                |window, cx| {
                    cx.new(|cx| {
                        ui::Client::new(cmds, updates, stage, store, me, start, trace, window, cx)
                    })
                },
            );
            if let Err(e) = opened {
                eprintln!("no window: {e}");
                cx.quit();
                return;
            }
            #[cfg(target_os = "linux")]
            icon::set();
            // The last window closed is the program closed.
            cx.on_window_closed(|cx| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            cx.activate(true);
        });
}
