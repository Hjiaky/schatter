//! A small bot on `schatter-core`: it connects to a server with a key of
//! its own, joins by an invite the first time, and answers whoever names
//! it in a channel with a message that carries a panel (fields, a status,
//! two buttons and a choice), which it then changes by an edit, from busy
//! to done. Its buttons and its choice can be pressed: each press edits the
//! panel and names who pressed. "Stop" stops it, and only whoever stopped
//! it may undo that, to show how a bot checks who pressed. Once marked, it declares two
//! commands and answers each run with a panel (`commands.rs`). See
//! `README.md` for how to run it.
//!
//! It shows how a bot stands on the core and nothing more.

mod commands;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use schatter_core::panel::{Button, Status};
use schatter_core::press::Pressed;
use schatter_core::wire::{Frame, Message};
use schatter_core::{Error, Event, Handle, Identity, Options, Panel, Session, State};
use tokio::sync::mpsc;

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
                if !ready.server.has("press") {
                    eprintln!("this server passes on no presses (it does not list `press`)");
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

/// An answer the server has, and what its panel says now.
struct Answer {
    channel: String,
    asker: String,
    place: String,
    done: bool,
    /// The size chosen, and by whom.
    size: Option<(String, String)>,
    /// Who stopped it: their key, and their name.
    stopped: Option<(String, String)>,
    /// What the last press did, in a line.
    last: Option<String>,
}

/// Answers kept, to be pressed: bounded by what the server lets a member
/// send, and cleared past this.
const MOST_ANSWERS: usize = 256;

/// Answers whoever names the bot, and whoever presses its panels, until
/// the session ends.
async fn serve(mut session: Session, mut state: State) {
    let handle = session.handle();
    let me = session.user_id().to_owned();
    let mut pending: HashMap<String, Pending> = HashMap::new();
    let mut marked = state.is_bot(&me);
    if marked {
        commands::declare(&handle).await;
    }
    let mut answers: HashMap<String, Answer> = HashMap::new();
    // Answers whose time to be busy is over, by id.
    let (ready_tx, mut ready_rx) = mpsc::channel::<String>(64);
    loop {
        let event = tokio::select! {
            event = session.next() => match event {
                Some(event) => event,
                None => return,
            },
            Some(id) = ready_rx.recv() => {
                if let Some(answer) = answers.get_mut(&id)
                    && !answer.done
                {
                    answer.done = true;
                    show(&handle, &id, answer).await;
                }
                continue;
            }
        };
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
                    if answers.len() >= MOST_ANSWERS {
                        answers.clear();
                    }
                    answers.insert(
                        m.id.clone(),
                        Answer {
                            channel: answer.channel,
                            asker: answer.asker,
                            place: answer.place,
                            done: false,
                            size: None,
                            stopped: None,
                            last: None,
                        },
                    );
                    later(&ready_tx, &m.id);
                }
            }
            Frame::Message { m } if named(m, &me) => {
                let asker = state.name_of(&m.author);
                let place = state
                    .channel(&m.channel)
                    .map_or_else(|| "a conversation".to_owned(), |c| format!("#{}", c.name));
                match ask(&handle, m, &asker, &place).await {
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
            // The session checked the presser's signature; the state says
            // whether it is for one of our own panels, and what it pressed.
            Frame::Press {
                channel,
                msg,
                button,
                from,
                ..
            } => {
                let Some(pressed) = state.press(channel, msg, button) else {
                    eprintln!("a press for a panel that is not ours, or not here");
                    continue;
                };
                let Some(answer) = answers.get_mut(msg) else {
                    eprintln!("a press for an answer from before this connection");
                    continue;
                };
                let name = state.name_of(from);
                if press(answer, &pressed, from, &name) {
                    later(&ready_tx, msg);
                }
                show(&handle, msg, answer).await;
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

/// Says, after a while, that the answer `id` is done.
fn later(ready: &mpsc::Sender<String>, id: &str) {
    let ready = ready.clone();
    let id = id.to_owned();
    tokio::spawn(async move {
        tokio::time::sleep(BUSY_FOR).await;
        let _ = ready.send(id).await;
    });
}

/// What a press by `from` (called `name`) does to an answer. Whether the
/// answer is to be busy again for a while.
fn press(answer: &mut Answer, pressed: &Pressed, from: &str, name: &str) -> bool {
    match pressed {
        Pressed::Button(b) if b.id == "again" => {
            answer.done = false;
            answer.stopped = None;
            answer.last = Some(format!("{name} pressed Again"));
            true
        }
        Pressed::Button(b) if b.id == "stop" => {
            answer.stopped = Some((from.to_owned(), name.to_owned()));
            answer.last = Some(format!("{name} pressed Stop"));
            false
        }
        // Only whoever stopped it may undo that: the press names who
        // pressed, and the bot holds them to it.
        Pressed::Button(b) if b.id == "undo" => match &answer.stopped {
            Some((stopper, _)) if stopper == from => {
                answer.stopped = None;
                answer.last = Some(format!("{name} pressed Undo"));
                false
            }
            Some((_, stopper)) => {
                answer.last = Some(format!("Only {stopper} can undo this, not {name}"));
                false
            }
            None => false,
        },
        Pressed::Option { choice, option } if choice == "size" => {
            answer.size = Some((option.label.clone(), name.to_owned()));
            answer.last = Some(format!("{name} chose {}", option.label));
            false
        }
        _ => false,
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

/// The panel of an answer as it stands. An edit replaces the whole panel,
/// so it says everything again.
fn panel(answer: &Answer) -> Panel {
    let (state, text) = match (&answer.stopped, answer.done) {
        (Some((_, by)), _) => (Status::Failed, format!("Stopped by {by}")),
        (None, true) => (Status::Done, "Done".to_owned()),
        (None, false) => (Status::Busy, "Working on it".to_owned()),
    };
    let mut fields = vec![
        ("Asked by".to_owned(), answer.asker.clone()),
        ("Where".to_owned(), answer.place.clone()),
    ];
    if let Some((size, by)) = &answer.size {
        fields.push(("Size".to_owned(), format!("{size}, chosen by {by}")));
    }
    if let Some(last) = &answer.last {
        fields.push(("Last press".to_owned(), last.clone()));
    }
    let second = if answer.stopped.is_some() {
        Button::new("undo", "Undo")
    } else {
        Button::danger("stop", "Stop")
    };
    Panel::new()
        .fields(fields)
        .status(state, text)
        .buttons([Button::new("again", "Again"), second])
        .choice("size", "Size", [("small", "Small"), ("large", "Large")])
}

/// The text beside the panel, for whoever draws none.
fn text(answer: &Answer) -> String {
    match (&answer.stopped, answer.done) {
        (Some((_, by)), _) => format!("Stopped by {by}: what {} asked.", answer.asker),
        (None, true) => format!("Done with what {} asked.", answer.asker),
        (None, false) => format!("Working on what {} asked.", answer.asker),
    }
}

async fn ask(
    handle: &Handle,
    m: &Message,
    asker: &str,
    place: &str,
) -> schatter_core::Result<String> {
    let answer = Answer {
        channel: m.channel.clone(),
        asker: asker.to_owned(),
        place: place.to_owned(),
        done: false,
        size: None,
        stopped: None,
        last: None,
    };
    handle
        .say_panel(&m.channel, &text(&answer), &panel(&answer))
        .await
}

/// Edits the answer `id` to say what it says now.
async fn show(handle: &Handle, id: &str, answer: &Answer) {
    if let Err(why) = handle
        .edit_panel(&answer.channel, id, &text(answer), &panel(answer))
        .await
    {
        eprintln!("could not change the answer: {why}");
    }
}
