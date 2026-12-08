//! For the tests of bots that play: a real server in the test's process,
//! its owner, members let in by invites, a bot marked one, and files
//! uploaded as people upload them. Not for anything but tests (feature
//! `testing`); it unwraps what it does not expect.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use clap::Parser;
use schatter_core::wire::{Action, ChannelKind, Frame, Ready, Request};
use schatter_core::{Event, Identity, Options, Session};
use schatter_server::Server;
use schatter_server::config::Config;
use sha2::{Digest, Sha256};

pub struct TestServer {
    pub addr: SocketAddr,
    pub claim: String,
    pub dir: PathBuf,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl TestServer {
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

/// A server on a port of its own, with `extra` arguments.
pub async fn start(extra: &[&str]) -> TestServer {
    let dir = std::env::temp_dir().join(format!(
        "schatter-bot-media-{}",
        hex::encode(schatter_server::auth::random_bytes::<8>())
    ));
    let args = [
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        format!("--data-dir={}", dir.display()),
    ]
    .into_iter()
    .chain(extra.iter().map(|s| (*s).to_owned()));
    let server = Server::bind(Config::parse_from(args)).await.unwrap();
    let addr = server.addr;
    let claim = server.claim_token.clone().unwrap();
    tokio::spawn(server.serve(std::future::pending()));
    TestServer { addr, claim, dir }
}

/// The first frame for which `pick` finds something; others are dropped.
pub async fn wait<T>(session: &mut Session, mut pick: impl FnMut(&Frame) -> Option<T>) -> T {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            match session.next().await.expect("session ended") {
                Event::Frame(frame) => {
                    if let Some(found) = pick(&frame) {
                        return found;
                    }
                }
                Event::Closed(why) => panic!("closed: {why:?}"),
                _ => {}
            }
        }
    })
    .await
    .expect("timed out waiting for a frame")
}

/// The owner, signed in by the claim.
pub async fn owner(server: &TestServer) -> (Session, Ready) {
    let mut options = Options::new(&server.url());
    options.claim = Some(server.claim.clone());
    Session::connect(&Identity::generate("Olivia").unwrap(), &options)
        .await
        .unwrap()
}

pub async fn invite(owner: &mut Session) -> String {
    owner
        .act(&Action::InviteCreate {
            max_uses: None,
            expires_in: None,
        })
        .await
        .unwrap();
    wait(owner, |f| match f {
        Frame::Invite { code } => Some(code.clone()),
        _ => None,
    })
    .await
}

/// Someone let in by an invite of the owner's.
pub async fn member(
    server: &TestServer,
    owner: &mut Session,
    identity: &Identity,
) -> (Session, Ready) {
    let mut options = Options::new(&server.url());
    options.invite = Some(invite(owner).await);
    Session::connect(identity, &options).await.unwrap()
}

/// Marks `user` a bot, as an admin does.
pub async fn mark_bot(owner: &mut Session, user: &str) {
    owner
        .act(&Action::Bot {
            user: user.to_owned(),
            on: true,
        })
        .await
        .unwrap();
}

pub fn channel(ready: &Ready, kind: ChannelKind) -> String {
    ready
        .channels
        .iter()
        .find(|c| c.kind == kind)
        .unwrap()
        .id
        .clone()
}

/// Uploads `data` into `channel` as people do and returns the `meta` entry
/// of the file (`{"h","n","s","m"}`) to send with a message.
pub async fn upload(
    server: &TestServer,
    session: &mut Session,
    channel: &str,
    name: &str,
    mime: &str,
    data: &[u8],
) -> serde_json::Value {
    let hash = hex::encode(Sha256::digest(data));
    let id = schatter_core::new_id().unwrap();
    session
        .request(Request::FileBegin {
            id: id.clone(),
            channel: channel.to_owned(),
            size: data.len() as u64,
            sha256: hash.clone(),
        })
        .await
        .unwrap();
    let url = wait(session, |f| match f {
        Frame::FileTicket { id: i, url } if *i == id => Some(url.clone()),
        Frame::Error { message, .. } => panic!("upload refused: {message}"),
        _ => None,
    })
    .await;
    let path = url
        .find("/api/upload/")
        .map(|at| url[at..].to_owned())
        .unwrap();
    let limits = schatter_core::http::Limits::new(4096, Duration::from_secs(60));
    let mut at = 0usize;
    for piece in data.chunks(512 * 1024) {
        let answer = schatter_core::http::put(
            &server.url(),
            &format!("{path}?at={at}"),
            "application/octet-stream",
            piece,
            &limits,
        )
        .await
        .unwrap();
        assert!(answer.ok(), "piece at {at}: {}", answer.status);
        at += piece.len();
    }
    serde_json::json!({"h": hash, "n": name, "s": data.len(), "m": mime})
}
