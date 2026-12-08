//! A Schatter bot that plays music into a voice channel: files of this
//! server, decoded here (symphonia, rubato) and sent as Opus. People add
//! music by attaching a file where they name the bot, or by naming a file
//! the channel has; it plays in the voice channel they are in, shows what
//! plays in one panel it edits, and pauses, skips and stops for whoever may
//! speak there. See `README.md`.

mod bot;
mod track;
mod words;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use schatter_core::{Error, Identity, Options, Session, State};

/// How long to wait before connecting again when the connection is lost.
const AGAIN_AFTER: Duration = Duration::from_secs(5);

#[derive(Parser)]
#[command(
    version,
    about = "A Schatter bot that plays music files into a voice channel"
)]
struct Args {
    /// The server, as people open it: `https://chat.example.org`.
    #[arg(long, env = "SCHATTER_BOT_SERVER")]
    server: String,
    /// The bot's key: made here if the file is not there, and kept. Next
    /// to it, in `<key>.server`, the key of the server it first met.
    #[arg(long, env = "SCHATTER_BOT_KEY", default_value = "music-bot.key")]
    key: PathBuf,
    /// An invite, to join the server the first time. Not needed after.
    #[arg(long, env = "SCHATTER_BOT_INVITE")]
    invite: Option<String>,
    /// The name it joins under when its key is made.
    #[arg(long, env = "SCHATTER_BOT_NAME", default_value = "Tuner")]
    name: String,
    /// The largest file it takes, in MB.
    #[arg(long, env = "SCHATTER_MUSIC_MAX_FILE_MB", default_value_t = 50)]
    max_file_mb: u64,
    /// The longest track it takes, in minutes.
    #[arg(long, env = "SCHATTER_MUSIC_MAX_TRACK_MIN", default_value_t = 20)]
    max_track_min: u64,
    /// Tracks that may wait in the queue.
    #[arg(long, env = "SCHATTER_MUSIC_QUEUE", default_value_t = 30)]
    queue: usize,
    /// How long all waiting tracks may be together, in minutes.
    #[arg(long, env = "SCHATTER_MUSIC_QUEUE_MIN", default_value_t = 180)]
    queue_min: u64,
    /// How large all waiting tracks may be together, in MB (they are kept
    /// in memory).
    #[arg(long, env = "SCHATTER_MUSIC_QUEUE_MB", default_value_t = 400)]
    queue_mb: u64,
    /// Opus bit rate, in kbit/s (32 to 256).
    #[arg(long, env = "SCHATTER_MUSIC_KBIT", default_value_t = 128)]
    kbit: u32,
    /// How long it stays in a voice channel with nothing to play, in seconds.
    #[arg(long, env = "SCHATTER_MUSIC_IDLE_SECS", default_value_t = 120)]
    idle_secs: u64,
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

fn config(args: &Args) -> bot::Config {
    const MB: u64 = 1 << 20;
    bot::Config {
        server: args.server.clone(),
        max_file: args.max_file_mb.saturating_mul(MB),
        queue_len: args.queue.max(1),
        queue_time: Duration::from_secs(args.queue_min.saturating_mul(60)),
        queue_bytes: args.queue_mb.saturating_mul(MB),
        max_track: Duration::from_secs(args.max_track_min.saturating_mul(60)),
        kbit: args.kbit,
        idle: Duration::from_secs(args.idle_secs),
    }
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
                if !ready.me.bot {
                    eprintln!(
                        "this member is not marked a bot: until an admin marks it (in its menu \
                         in the member list), the server refuses its panel"
                    );
                }
                let handle = session.handle();
                bot::Bot::new(handle, State::new(ready), config(args))
                    .run(session)
                    .await;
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
