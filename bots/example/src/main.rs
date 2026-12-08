//! A small bot on `schatter-core`: it connects to a server with a key of
//! its own, joins by an invite the first time, and answers whoever names
//! it in a channel with a message that carries a panel (fields, a status,
//! two buttons and a choice), which it then changes once by an edit, from
//! busy to done. Once marked, it declares two commands and answers each
//! run with a panel (`commands.rs`). See `README.md` for how to run it.
//!
//! It shows how a bot stands on the core and nothing more: the buttons and
//! the choice cannot be pressed yet (that is step 3 of the roadmap in
//! `docs/design/bots-proposal.md`).

mod commands;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use schatter_core::panel::{Button, Status};
use schatter_core::wire::{Frame, Message};
use schatter_core::{Error, Event, Handle, Identity, Options, Panel, Session, State};

/// How long the answer stays busy before it says it is done.
const BUSY_FOR: Duration = Duration::from_secs(1);
/// How long to wait before connecting again when the connection is lost.
const AGAIN_AFTER: Duration = Duration::from_secs(5);

#[derive(Parser)]
#[command(
    version,
    about = "A Schatter bot that answers with a panel when it is named"
)]
struct Args {
    /// The server, as people open it: `https://chat.example.org`.
    #[arg(long, env = "SCHATTER_BOT_SERVER")]
    server: String,
    /// The bot's key: made here if the file is not there, and kept. Next
    /// to it, in `<key>.server`, the key of the server it first met.
    #[arg(long, env = "SCHATTER_BOT_KEY", default_value = "example-bot.key")]
    key: PathBuf,
    /// An invite, to join the server the first time. Not needed after.
    #[arg(long, env = "SCHATTER_BOT_INVITE")]
    invite: Option<String>,
    /// The name it joins under when its key is made.
    #[arg(long, env = "SCHATTER_BOT_NAME", default_value = "Example")]
    name: String,
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = Args::parse();
    let identity = match identity(&args.key, &args.name) {
        Ok(identity) => identity,
        Err(why) => {
            eprintln!("the key in {}: {why}", args.key.display());
            return ExitCode::FAILURE;
        }
    };
    tokio::select! {
        code = run(&args, &identity) => code,
        _ = tokio::signal::ctrl_c() => ExitCode::SUCCESS,
    }
}

/// The key in `path`, or a new one written there.
fn identity(path: &Path, name: &str) -> Result<Identity, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Identity::import(&text).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let identity = Identity::generate(name).map_err(|e| e.to_string())?;
            write_private(path, &identity.export()).map_err(|e| e.to_string())?;
            eprintln!("made a new key in {}", path.display());
            Ok(identity)
        }
        Err(e) => Err(e.to_string()),
    }
}

/// Writes a file only its owner may read.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(text.as_bytes())
}

/// Connects, serves, and connects again when the connection goes; stops
/// on what connecting again would not change.
async fn run(args: &Args, identity: &Identity) -> ExitCode {
    let pin = PathBuf::from(format!("{}.server", args.key.display()));
    loop {
        let mut options = Options::new(&args.server);
        options.invite = args.invite.clone();
        options.expect_server = std::fs::read_to_string(&pin)
            .ok()
            .map(|id| id.trim().to_owned());
        match Session::connect(identity, &options).await {
            Ok((session, ready)) => {
                if options.expect_server.is_none()
                    && let Err(why) = std::fs::write(&pin, session.server_id())
                {
                    eprintln!(
                        "could not keep the server's key in {}: {why}",
                        pin.display()
                    );
                }
                eprintln!("connected to {} as {}", ready.server.name, ready.me.name);
                if !ready.server.has("panel") {
                    eprintln!("this server takes no panels (it does not list `panel`)");
                }
                if !ready.me.bot {
                    eprintln!("{NOT_A_BOT}");
                }
                serve(session, State::new(ready)).await;
                eprintln!(
                    "the connection is gone; again in {}s",
                    AGAIN_AFTER.as_secs()
                );
            }
            Err(
                why @ (Error::Refused { .. }
                | Error::ServerChanged { .. }
                | Error::ServerProof
                | Error::Version(_)
                | Error::Identity(_)
                | Error::Address(_)),
            ) => {
                eprintln!("{why}");
                return ExitCode::FAILURE;
            }
            Err(why) => eprintln!("{why}; again in {}s", AGAIN_AFTER.as_secs()),
        }
        tokio::time::sleep(AGAIN_AFTER).await;
    }
}

const NOT_A_BOT: &str = "this member is not marked a bot: until an admin marks it \
                         (in its menu in the member list), the server refuses its panels";

/// An answer sent and not yet seen back from the server.
struct Pending {
    channel: String,
    asker: String,
    place: String,
}

/// Answers whoever names the bot, until the session ends.
async fn serve(mut session: Session, mut state: State) {
    let handle = session.handle();
    let me = session.user_id().to_owned();
    let mut pending: HashMap<String, Pending> = HashMap::new();
    let mut marked = state.is_bot(&me);
    if marked {
        commands::declare(&handle).await;
    }
    while let Some(event) = session.next().await {
        let frame = match event {
            Event::Frame(frame) => frame,
            Event::Closed(_) => return,
            Event::Forged { what, user } => {
                eprintln!("the server passed on a {what} as {user}'s that they did not sign");
                continue;
            }
            Event::Unreadable(why) => {
                eprintln!("a frame could not be read: {why}");
                continue;
            }
        };
        state.apply(&frame);
        // Marked just now: now it may declare its commands.
        if !marked && state.is_bot(&me) {
            commands::declare(&handle).await;
        }
        marked = state.is_bot(&me);
        match &frame {
            // A command: its own, typed and fitting what was declared.
            Frame::Message { m } if commands::run_of(m, &me).is_some() => {
                if let Some(run) = commands::run_of(m, &me) {
                    commands::answer(&handle, &state, m, &run).await;
                }
            }
            Frame::CommandsOk { .. } => eprintln!("the commands are declared"),
            Frame::Message { m } if m.author == me => {
                // Ours, as the server keeps it: now it can be changed.
                if let Some(answer) = pending.remove(&m.id) {
                    let handle = handle.clone();
                    let id = m.id.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(BUSY_FOR).await;
                        finish(&handle, &id, &answer).await;
                    });
                }
            }
            Frame::Message { m } if named(m, &me) => {
                let asker = state.name_of(&m.author);
                let place = state
                    .channel(&m.channel)
                    .map_or_else(|| "a conversation".to_owned(), |c| format!("#{}", c.name));
                match answer(&handle, m, &asker, &place).await {
                    Ok(id) => {
                        // Bounded by what the server lets a member send;
                        // an answer the server refused is never seen back.
                        if pending.len() >= 256 {
                            pending.clear();
                        }
                        pending.insert(
                            id,
                            Pending {
                                channel: m.channel.clone(),
                                asker,
                                place,
                            },
                        );
                    }
                    Err(why) => eprintln!("could not answer: {why}"),
                }
            }
            Frame::Error {
                code,
                message,
                reference,
            } => {
                if let Some(id) = reference {
                    pending.remove(id);
                }
                eprintln!("the server refused ({code}): {message}");
                if message == "Only a bot sends a panel." {
                    eprintln!("{NOT_A_BOT}");
                }
            }
            _ => {}
        }
    }
}

/// Whether `m` names `me`: signed by its author, and listing `me` among
/// whom it mentions.
fn named(m: &Message, me: &str) -> bool {
    if !m.verified || m.author == me {
        return false;
    }
    let Some(meta) = m.meta.as_deref() else {
        return false;
    };
    let Ok(meta) = serde_json::from_str::<serde_json::Value>(meta) else {
        return false;
    };
    meta.get("at")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|at| at.iter().any(|user| user.as_str() == Some(me)))
}

/// The panel of an answer, busy or done.
fn panel(asker: &str, place: &str, done: bool) -> Panel {
    let (state, text) = if done {
        (Status::Done, "Done")
    } else {
        (Status::Busy, "Working on it")
    };
    Panel::new()
        .fields([("Asked by", asker), ("Where", place)])
        .status(state, text)
        .buttons([
            Button::new("again", "Again"),
            Button::danger("stop", "Stop"),
        ])
        .choice("size", "Size", [("small", "Small"), ("large", "Large")])
}

async fn answer(
    handle: &Handle,
    m: &Message,
    asker: &str,
    place: &str,
) -> schatter_core::Result<String> {
    let text = format!("Working on what {asker} asked.");
    handle
        .say_panel(&m.channel, &text, &panel(asker, place, false))
        .await
}

async fn finish(handle: &Handle, id: &str, answer: &Pending) {
    let text = format!("Done with what {} asked.", answer.asker);
    // An edit replaces the whole panel, so it says everything again.
    let done = panel(&answer.asker, &answer.place, true);
    if let Err(why) = handle.edit_panel(&answer.channel, id, &text, &done).await {
        eprintln!("could not change the answer: {why}");
    }
}
