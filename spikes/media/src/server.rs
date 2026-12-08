//! A real server on a port of its own (the binary `cargo build` makes, started
//! as `e2e/common.mjs` starts it), and the people the spike needs on it: the
//! owner, the bot (marked one) and whoever listens.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use schatter_core::wire::{Action, ChannelKind, Frame, Ready};
use schatter_core::{Event, Identity, Options, Session};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

pub struct Server {
    pub url: String,
    pub child: Child,
    pub dir: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The server binary: `SCHATTER_BIN`, else the release build, else the debug one.
fn binary() -> Result<PathBuf> {
    if let Ok(bin) = std::env::var("SCHATTER_BIN") {
        return Ok(bin.into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target");
    for kind in ["release", "debug"] {
        let bin = root.join(kind).join("schatter");
        if bin.exists() {
            return Ok(bin);
        }
    }
    bail!("no server binary: run `cargo build --release -p schatter-server` at the repository root")
}

/// Starts a server and returns it with its claim token.
pub async fn start(extra: &[String]) -> Result<(Server, String)> {
    let port = 20000 + (std::process::id() % 20000) as u16;
    let dir = std::env::temp_dir().join(format!("schatter-media-spike-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let mut child = Command::new(binary()?)
        .arg(format!("--listen=127.0.0.1:{port}"))
        .arg(format!("--data-dir={}", dir.display()))
        .arg("--voice-ip=127.0.0.1")
        .args(extra)
        .env("NO_COLOR", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .context("starting the server")?;
    let out = child.stdout.take().ok_or(anyhow!("no stdout"))?;
    let err = child.stderr.take().ok_or(anyhow!("no stderr"))?;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    for stream in [
        Box::new(out) as Box<dyn tokio::io::AsyncRead + Unpin + Send>,
        Box::new(err),
    ] {
        let tx = tx.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stream).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if std::env::var("SPIKE_SERVER_LOG").is_ok() {
                    eprintln!("[server] {line}");
                }
                let _ = tx.send(line);
            }
        });
    }
    let claim = tokio::time::timeout(Duration::from_secs(20), async {
        while let Some(line) = rx.recv().await {
            if let Some(at) = line.find("#claim=") {
                return Some(line[at + 7..].trim().to_owned());
            }
        }
        None
    })
    .await
    .ok()
    .flatten()
    .ok_or(anyhow!("the server printed no claim link"))?;
    // Keep draining what it says.
    tokio::spawn(async move { while rx.recv().await.is_some() {} });
    Ok((
        Server {
            url: format!("http://127.0.0.1:{port}"),
            child,
            dir,
        },
        claim,
    ))
}

/// The first frame for which `pick` gives something; other frames are dropped.
pub async fn wait<T>(
    session: &mut Session,
    mut pick: impl FnMut(&Frame) -> Option<T>,
) -> Result<T> {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match session.next().await {
                Some(Event::Frame(frame)) => {
                    if let Some(found) = pick(&frame) {
                        return Ok(found);
                    }
                }
                Some(Event::Closed(why)) => return Err(anyhow!("closed: {why:?}")),
                None => return Err(anyhow!("session ended")),
                Some(_) => {}
            }
        }
    })
    .await
    .map_err(|_| anyhow!("timed out waiting for a frame"))?
}

pub struct People {
    pub server: Server,
    pub owner: Session,
    pub lounge: String,
    pub bot: Session,
    pub listener: Session,
}

pub async fn invite(owner: &mut Session) -> Result<String> {
    owner
        .act(&Action::InviteCreate {
            max_uses: None,
            expires_in: None,
        })
        .await?;
    wait(owner, |f| match f {
        Frame::Invite { code } => Some(code.clone()),
        _ => None,
    })
    .await
}

async fn member(url: &str, owner: &mut Session, name: &str) -> Result<(Session, Ready)> {
    let code = invite(owner).await?;
    let identity = Identity::generate(name)?;
    let mut options = Options::new(url);
    options.invite = Some(code);
    Ok(Session::connect(&identity, &options).await?)
}

/// A server with its owner, a bot marked as one by the owner, and a listener.
pub async fn people(extra: &[String]) -> Result<People> {
    let (server, claim) = start(extra).await?;
    let olivia = Identity::generate("Olivia")?;
    let mut options = Options::new(&server.url);
    options.claim = Some(claim);
    let (mut owner, ready) = Session::connect(&olivia, &options).await?;
    let lounge = ready
        .channels
        .iter()
        .find(|c| c.kind == ChannelKind::Voice)
        .ok_or(anyhow!("no voice channel"))?
        .id
        .clone();
    let (bot, _) = member(&server.url, &mut owner, "Jukebox").await?;
    // The mark: the owner states that this member is a program.
    owner
        .act(&Action::Bot {
            user: bot.user_id().to_owned(),
            on: true,
        })
        .await?;
    let (listener, _) = member(&server.url, &mut owner, "Mo").await?;
    Ok(People {
        server,
        owner,
        lounge,
        bot,
        listener,
    })
}
