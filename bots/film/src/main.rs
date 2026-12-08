//! A Schatter bot that shows a film of this server in a voice channel, as a
//! screen share with sound: ffmpeg decodes it, OpenH264 and libopus encode
//! it. People start one by attaching it where they name the bot, or by
//! naming a file the channel has; it shows it in the voice channel they are
//! in, with one panel it edits, and pauses, goes back and on 30 s and stops
//! for whoever may speak there. See `README.md`.

mod bot;
mod decode;
mod words;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use schatter_core::{Error, Identity, Options, Session, State};

/// How long to wait before connecting again when the connection is lost.
const AGAIN_AFTER: Duration = Duration::from_secs(5);

#[derive(Parser)]
#[command(version, about = "A Schatter bot that shows a film in a voice channel")]
struct Args {
    /// The server, as people open it: `https://chat.example.org`.
    #[arg(long, env = "SCHATTER_BOT_SERVER")]
    server: String,
    /// The bot's key: made here if the file is not there, and kept. Next
    /// to it, in `<key>.server`, the key of the server it first met.
    #[arg(long, env = "SCHATTER_BOT_KEY", default_value = "film-bot.key")]
    key: PathBuf,
    /// An invite, to join the server the first time. Not needed after.
    #[arg(long, env = "SCHATTER_BOT_INVITE")]
    invite: Option<String>,
    /// The name it joins under when its key is made.
    #[arg(long, env = "SCHATTER_BOT_NAME", default_value = "Reel")]
    name: String,
    /// The largest film it takes, in MB.
    #[arg(long, env = "SCHATTER_FILM_MAX_FILE_MB", default_value_t = 4096)]
    max_file_mb: u64,
    /// Where a film is kept while it is shown (one at a time).
    #[arg(long, env = "SCHATTER_FILM_CACHE", default_value = "film-cache")]
    cache: PathBuf,
    /// The ffmpeg to decode with (`ffprobe` is looked for beside it).
    #[arg(long, env = "SCHATTER_FILM_FFMPEG", default_value = "ffmpeg")]
    ffmpeg: PathBuf,
    /// The picture sent: width and height (even), frames a second.
    #[arg(long, env = "SCHATTER_FILM_WIDTH", default_value_t = 1280)]
    width: u32,
    #[arg(long, env = "SCHATTER_FILM_HEIGHT", default_value_t = 720)]
    height: u32,
    #[arg(long, env = "SCHATTER_FILM_FPS", default_value_t = 30)]
    fps: u32,
    /// Its bit rate in kbit/s, held below what the server passes on.
    #[arg(long, env = "SCHATTER_FILM_KBIT", default_value_t = 2500)]
    kbit: u32,
    /// How long it stays in a voice channel after a film, in seconds.
    #[arg(long, env = "SCHATTER_FILM_IDLE_SECS", default_value_t = 120)]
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
    if let Err(why) = cache(&args.cache) {
        eprintln!("the cache {}: {why}", args.cache.display());
        return ExitCode::FAILURE;
    }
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
    let even = |n: u32| (n.clamp(64, 3840) / 2) * 2;
    bot::Config {
        server: args.server.clone(),
        max_file: args.max_file_mb.saturating_mul(1 << 20),
        cache: args.cache.clone(),
        ffmpeg: args.ffmpeg.clone(),
        width: even(args.width),
        height: even(args.height),
        fps: args.fps.clamp(1, 60),
        kbit: args.kbit.clamp(200, 20_000),
        idle: Duration::from_secs(args.idle_secs),
    }
}

/// The cache, made if need be, without what an earlier run left in it.
fn cache(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for entry in std::fs::read_dir(dir)?.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("film-") && name.ends_with(".part") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(())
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
