//! The assistant: a Schatter bot on `schatter-core` that answers when it is
//! named in a channel, and to every message in a conversation with it, by
//! a language model its operator points it at (an OpenAI-compatible
//! endpoint, which is what local model servers speak, or the Anthropic
//! Messages API). Its answer is one message that replies to the question
//! and arrives by signed edits, with a panel: how it stands, "Stop" while
//! it writes, and when done what was read to make it. See `README.md`.
//!
//! It reads only the place it was asked in, back to a bounded window; it
//! gives the model no tools, so whatever a message makes the model say, it
//! can only say it; and what the model writes is posted as plain text that
//! pings nobody.

mod answer;
mod budget;
mod config;
mod http;
mod model;
mod sse;
mod text;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use schatter_core::panel::Status;
use schatter_core::wire::{Frame, Message};
use schatter_core::{Error, Event, Identity, Options, Panel, Session, State};
use serde_json::json;
use tokio::sync::mpsc;
use tokio::time::Instant;

use answer::{Ctx, Done, Job, Line, To};
use budget::{Hourly, Pacer, Refused, Spent, Told};
use config::Config;

/// How long to wait before connecting again when the connection is lost.
const AGAIN_AFTER: Duration = Duration::from_secs(5);
/// The pace of everything the bot writes, all answers together.
const PACE: Duration = Duration::from_millis(600);

#[derive(Parser)]
#[command(
    version,
    about = "A Schatter bot that answers when it is named, by a language model"
)]
struct Args {
    /// The server, as people open it: `https://chat.example.org`.
    #[arg(long, env = "SCHATTER_BOT_SERVER")]
    server: String,
    /// The bot's key: made here if the file is not there, and kept. Next
    /// to it, in `<key>.server`, the key of the server it first met.
    #[arg(long, env = "SCHATTER_BOT_KEY", default_value = "assistant.key")]
    key: PathBuf,
    /// An invite, to join the server the first time. Not needed after.
    #[arg(long, env = "SCHATTER_BOT_INVITE")]
    invite: Option<String>,
    /// The name it joins under when its key is made.
    #[arg(long, env = "SCHATTER_BOT_NAME", default_value = "Assistant")]
    name: String,
    /// The configuration: which model, what is read, the budgets. Without
    /// one no model is set up, and the bot says so when it is asked.
    #[arg(long, env = "SCHATTER_ASSISTANT_CONFIG")]
    config: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = Args::parse();
    let cfg = match &args.config {
        Some(path) => match Config::load(path) {
            Ok(cfg) => cfg,
            Err(why) => {
                eprintln!("the configuration in {}: {why}", path.display());
                return ExitCode::FAILURE;
            }
        },
        None => Config::none(),
    };
    match &cfg.model {
        Some(m) => eprintln!(
            "answers are made by {} at {} ({})",
            m.model,
            m.url.host,
            match m.kind {
                config::Kind::Openai => "OpenAI-compatible",
                config::Kind::Anthropic => "Anthropic",
            }
        ),
        None => eprintln!("no model is set up (--config): every answer will say so"),
    }
    let identity = match identity(&args.key, &args.name) {
        Ok(identity) => identity,
        Err(why) => {
            eprintln!("the key in {}: {why}", args.key.display());
            return ExitCode::FAILURE;
        }
    };
    let cfg = Arc::new(cfg);
    tokio::select! {
        code = run(&args, &identity, cfg) => code,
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
/// on what connecting again would not change. The budgets of the bot's
/// own outlive a connection.
async fn run(args: &Args, identity: &Identity, cfg: Arc<Config>) -> ExitCode {
    let pin = PathBuf::from(format!("{}.server", args.key.display()));
    let mut kept = Kept {
        hourly: Hourly::new(cfg.answer.per_person_per_hour, cfg.answer.per_hour),
        told: Told::default(),
        pacer: Pacer::new(PACE),
        spent: Spent::new(cfg.answer.daily_text_bytes),
        full_until_day: None,
    };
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
                    eprintln!("this server passes on no presses: answers cannot be stopped");
                }
                serve(session, State::new(ready), cfg.clone(), &mut kept).await;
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

/// What outlives a connection.
struct Kept {
    hourly: Hourly,
    told: Told,
    pacer: Pacer,
    spent: Spent,
    /// The server said the day's text is used up: nothing is asked of the
    /// model until this day (since 1970) is over.
    full_until_day: Option<i64>,
}

/// An answer that is running or waiting.
struct Running {
    place: String,
    tx: mpsc::Sender<To>,
    /// Whether it is writing (holds its place), not waiting.
    started: bool,
    /// Whether its place is free again.
    free: bool,
}

/// The loop's own view of the answers.
#[derive(Default)]
struct Answers {
    by_id: HashMap<String, Running>,
    /// Waiting, in the order asked.
    queue: VecDeque<String>,
}

impl Answers {
    fn busy(&self, place: &str) -> bool {
        self.by_id
            .values()
            .any(|r| r.place == place && r.started && !r.free)
    }

    fn writing(&self) -> usize {
        self.by_id.values().filter(|r| r.started && !r.free).count()
    }

    fn waiting_in(&self, place: &str) -> usize {
        self.queue
            .iter()
            .filter(|id| self.by_id.get(*id).is_some_and(|r| r.place == place))
            .count()
    }

    /// Starts what waits and may start: the first in the queue whose place
    /// is free, while fewer than `at_once` are writing.
    async fn dispatch(&mut self, at_once: usize) {
        let mut at = 0;
        while at < self.queue.len() && self.writing() < at_once {
            let Some(id) = self.queue.get(at).cloned() else {
                break;
            };
            let place = match self.by_id.get(&id) {
                Some(r) => r.place.clone(),
                None => {
                    self.queue.remove(at);
                    continue;
                }
            };
            if self.busy(&place) {
                at += 1;
                continue;
            }
            self.queue.remove(at);
            if let Some(r) = self.by_id.get_mut(&id) {
                r.started = true;
                let _ = r.tx.send(To::Go).await;
            }
        }
    }
}

/// Answers until the session ends. Answers still running when it ends are
/// told nothing more and finish on their own (their edits fail).
async fn serve(mut session: Session, mut state: State, cfg: Arc<Config>, kept: &mut Kept) {
    let me = session.user_id().to_owned();
    let server_id = session.server_id().to_owned();
    let (done_tx, mut done_rx) = mpsc::channel::<Done>(64);
    let ctx = Ctx {
        handle: session.handle(),
        cfg: cfg.clone(),
        me: me.clone(),
        bot_name: state.me.name.clone(),
        server_name: state.server.name.clone(),
        pacer: kept.pacer.clone(),
        spent: kept.spent.clone(),
        content_max: state.server.limits.content,
        done: done_tx,
    };
    let mut answers = Answers::default();
    loop {
        let event = tokio::select! {
            event = session.next() => match event {
                Some(event) => event,
                None => return,
            },
            Some(done) = done_rx.recv() => {
                match done {
                    Done::Free { id } => {
                        if let Some(r) = answers.by_id.get_mut(&id) {
                            r.free = true;
                        }
                        answers.queue.retain(|q| *q != id);
                    }
                    Done::Gone { id } => {
                        answers.by_id.remove(&id);
                        answers.queue.retain(|q| *q != id);
                    }
                }
                answers.dispatch(cfg.answer.at_once).await;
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
        match &frame {
            // What the bot reads it asks for itself; logs are not kept.
            Frame::Message { .. }
            | Frame::History { .. }
            | Frame::Messages { .. }
            | Frame::Edited { .. } => {}
            _ => {
                state.apply(&frame);
            }
        }
        match frame {
            Frame::Message { m } if m.author == me => {
                if let Some(r) = answers.by_id.get(&m.id) {
                    let _ = r.tx.send(To::Stored).await;
                }
            }
            Frame::Message { m } => {
                if let Some(job) = question(&state, &me, &server_id, &m) {
                    take(&ctx, &cfg, kept, &mut answers, &state, job, m).await;
                }
            }
            Frame::History {
                channel,
                messages,
                more,
                ..
            } => {
                // Asked for by the answer writing in that place, the only
                // one there.
                let running = answers
                    .by_id
                    .values()
                    .find(|r| r.place == channel && r.started && !r.free);
                if let Some(r) = running {
                    let lines = messages
                        .iter()
                        .filter(|m| m.channel == channel)
                        .filter_map(|m| Line::of(m, state.name_of(&m.author)))
                        .collect();
                    let _ = r.tx.send(To::Page { lines, more }).await;
                }
            }
            Frame::Press {
                channel,
                msg,
                button,
                from,
                ..
            } => match answers.by_id.get(&msg) {
                Some(r) if r.place == channel => {
                    let name = state.name_of(&from);
                    let _ = r.tx.send(To::Press { from, name, button }).await;
                }
                _ => eprintln!("a press for an answer that is over, or not ours"),
            },
            Frame::Error {
                code,
                message,
                reference,
            } => {
                if code == "daily_limit" {
                    let day = answer::now_ms().div_euclid(86_400_000);
                    kept.full_until_day = Some(day);
                    eprintln!("the server's text budget of the bot is spent for today");
                }
                if message == "Only a bot sends a panel." {
                    eprintln!("{NOT_A_BOT}");
                }
                match reference.and_then(|id| answers.by_id.get(&id)) {
                    Some(r) => {
                        let _ = r.tx.send(To::Refused { code, message }).await;
                    }
                    None => eprintln!("the server refused ({code}): {message}"),
                }
            }
            _ => {}
        }
    }
}

/// What to make of a message from someone else: a question, if it is one
/// for this bot. A question is a message its author signed, from someone
/// not marked a bot, that names this bot in a text channel the bot can
/// read, or that is written in a conversation with it.
fn question(state: &State, me: &str, server_id: &str, m: &Message) -> Option<Asked> {
    if !m.verified || m.author == me || state.is_bot(&m.author) {
        return None;
    }
    let dm = m.channel == schatter_proto::dm_channel_id(server_id, me, &m.author);
    let place_name = if dm {
        "this conversation".to_owned()
    } else {
        let channel = state.channel(&m.channel)?;
        if channel.kind != schatter_core::wire::ChannelKind::Text || !named(m, me) {
            return None;
        }
        format!("#{}", text::plain(&channel.name, 48))
    };
    Some(Asked { dm, place_name })
}

struct Asked {
    dm: bool,
    place_name: String,
}

/// Whether `m` lists `me` among whom it mentions.
fn named(m: &Message, me: &str) -> bool {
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

/// Whether the question asks for `help`: the word alone, besides
/// mentions and punctuation.
fn asks_help(content: &str) -> bool {
    let words: Vec<String> = content
        .split_whitespace()
        .filter(|w| !w.starts_with('@'))
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect();
    words.len() == 1 && words.first().is_some_and(|w| w == "help")
}

/// Takes a question: help, a refusal, or an answer that starts or waits.
async fn take(
    ctx: &Ctx,
    cfg: &Arc<Config>,
    kept: &mut Kept,
    answers: &mut Answers,
    state: &State,
    asked: Asked,
    m: Message,
) {
    let now = Instant::now();
    let asker_name = state.name_of(&m.author);
    let reply = |text: String, failed: bool| {
        let ctx = ctx.clone();
        let (place, re) = (m.channel.clone(), m.id.clone());
        tokio::spawn(async move { say(&ctx, &place, &re, &text, failed).await })
    };
    if asks_help(&m.content) {
        if kept.told.may(&m.author, now) {
            reply(answer::about(cfg, &ctx.bot_name, asked.dm), false);
        }
        return;
    }
    if cfg.model.is_none() {
        if kept.told.may(&m.author, now) {
            reply(
                "No model is set up for me yet, so I cannot answer: whoever runs me has to name \
                 one in my configuration."
                    .to_owned(),
                true,
            );
        }
        return;
    }
    let today = answer::now_ms().div_euclid(86_400_000);
    if kept.full_until_day.is_some_and(|day| day >= today) {
        // Nothing can be written today, a refusal neither.
        eprintln!("a question left unanswered: the day's text is spent");
        return;
    }
    let busy = answers.busy(&m.channel) || answers.writing() >= cfg.answer.at_once;
    if busy
        && (answers.waiting_in(&m.channel) >= cfg.answer.queue_per_place
            || answers.queue.len() >= cfg.answer.queue_total)
    {
        if kept.told.may(&m.author, now) {
            reply(
                format!(
                    "{}, too many questions wait here already: ask again once the answers \
                     above are done.",
                    text::plain(&asker_name, 40)
                ),
                true,
            );
        }
        return;
    }
    if let Err(refused) = kept.hourly.take(&m.author, now) {
        if kept.told.may(&m.author, now) {
            let text = match refused {
                Refused::Person(after) => format!(
                    "{}, you asked {} questions in the last hour, as many as I answer for one \
                     person. Ask again in {}.",
                    text::plain(&asker_name, 40),
                    cfg.answer.per_person_per_hour,
                    minutes(after)
                ),
                Refused::Everyone(after) => format!(
                    "I answered as many questions in the last hour as I may. Ask again in {}.",
                    minutes(after)
                ),
            };
            reply(text, true);
        }
        return;
    }
    let id = match schatter_core::new_id() {
        Ok(id) => id,
        Err(why) => {
            eprintln!("could not make an id: {why}");
            return;
        }
    };
    let job = Job {
        id: id.clone(),
        place: m.channel.clone(),
        place_name: asked.place_name,
        dm: asked.dm,
        asker: m.author.clone(),
        asker_name,
        question: m,
        waiting: busy,
    };
    let (tx, rx) = mpsc::channel(32);
    answers.by_id.insert(
        id.clone(),
        Running {
            place: job.place.clone(),
            tx,
            started: !busy,
            free: false,
        },
    );
    if busy {
        answers.queue.push_back(id);
    }
    tokio::spawn(answer::run(ctx.clone(), job, rx));
}

/// "12 minutes", rounded up; at least one.
fn minutes(d: Duration) -> String {
    let m = d.as_secs().div_ceil(60).max(1);
    if m == 1 {
        "a minute".to_owned()
    } else {
        format!("{m} minutes")
    }
}

/// A reply of the bot's own to `re` in `place`: help, or a refusal with a
/// panel that says it failed.
async fn say(ctx: &Ctx, place: &str, re: &str, text: &str, failed: bool) {
    let mut meta = json!({"re": re});
    if failed {
        let status = text::plain(text, 120);
        if let Ok(ui) = Panel::new().status(Status::Failed, status).to_value() {
            meta["ui"] = ui;
        }
    }
    let meta = meta.to_string();
    let at = ctx.pacer.reserve(Instant::now());
    tokio::time::sleep_until(at).await;
    ctx.spent.count(text, &meta, answer::now_ms());
    if let Err(why) = ctx.handle.say(place, text, Some(&meta)).await {
        eprintln!("could not reply: {why}");
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn help_is_the_word_alone() {
        assert!(asks_help("@Wren help"));
        assert!(asks_help("help?"));
        assert!(asks_help("@Wren   Help!"));
        assert!(!asks_help("@Wren help me with the garden"));
        assert!(!asks_help("@Wren"));
    }

    #[test]
    fn minutes_are_rounded_up() {
        assert_eq!(minutes(Duration::from_secs(1)), "a minute");
        assert_eq!(minutes(Duration::from_secs(61)), "2 minutes");
    }
}
