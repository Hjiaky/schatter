//! A real server on a random port, and helpers to talk to it.
#![allow(dead_code)]

use std::net::SocketAddr;
use std::time::Duration;

use clap::Parser;
use schatter_core::wire::{Action, Frame, Ready};
use schatter_core::{Event, Identity, Options, Session};
use schatter_server::Server;
use schatter_server::config::Config;

pub struct TestServer {
    pub addr: SocketAddr,
    pub claim: String,
    pub dir: std::path::PathBuf,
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

    pub fn options(&self) -> Options {
        Options::new(&self.url())
    }
}

pub async fn start() -> TestServer {
    start_with(&[]).await
}

pub async fn start_with(extra: &[&str]) -> TestServer {
    let dir = std::env::temp_dir().join(format!(
        "schatter-core-{}",
        hex::encode(schatter_server::auth::random_bytes::<8>())
    ));
    let args = [
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        format!("--data-dir={}", dir.display()),
        // Whoever joins sees the channels; a test about guests says so.
        "--guest-mode=off".to_owned(),
    ]
    .into_iter()
    .chain(extra.iter().map(|s| (*s).to_owned()));
    let server = Server::bind(Config::parse_from(args)).await.unwrap();
    let addr = server.addr;
    let claim = server.claim_token.clone().unwrap();
    tokio::spawn(server.serve(std::future::pending()));
    TestServer { addr, claim, dir }
}

/// A session and the frames it got that nobody asked about yet, so a test
/// does not depend on the order in which the server says things.
pub struct Client {
    pub session: Session,
    backlog: Vec<Frame>,
}

impl From<Session> for Client {
    fn from(session: Session) -> Self {
        Self {
            session,
            backlog: Vec::new(),
        }
    }
}

impl Client {
    /// Keeps a frame for a later [`wait`].
    pub fn keep(&mut self, frame: Frame) {
        self.backlog.push(frame);
    }

    /// Those that are kept.
    #[allow(dead_code)]
    pub fn kept(&self) -> &[Frame] {
        &self.backlog
    }
}

impl std::ops::Deref for Client {
    type Target = Session;
    fn deref(&self) -> &Session {
        &self.session
    }
}

impl std::ops::DerefMut for Client {
    fn deref_mut(&mut self) -> &mut Session {
        &mut self.session
    }
}

/// The first frame, among those not yet asked about and those still to
/// come, for which `pick` gives something. Fails on anything the core
/// could not read or called forged.
pub async fn wait<T>(client: &mut Client, mut pick: impl FnMut(&Frame) -> Option<T>) -> T {
    for at in 0..client.backlog.len() {
        if let Some(found) = pick(&client.backlog[at]) {
            client.backlog.remove(at);
            return found;
        }
    }
    let found = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match client.session.next().await.expect("session ended") {
                Event::Frame(frame) => {
                    if let Some(found) = pick(&frame) {
                        return found;
                    }
                    client.backlog.push(frame);
                }
                Event::Unreadable(why) => panic!("a frame of the real server was not read: {why}"),
                Event::Forged { what, .. } => panic!("the real server forged a {what}"),
                Event::Closed(why) => panic!("closed: {why:?}"),
            }
        }
    })
    .await;
    match found {
        Ok(found) => found,
        Err(_) => {
            // What did come, so the test says what it was waiting past.
            for frame in &client.backlog {
                let text = format!("{frame:?}");
                eprintln!("  got: {}", text.chars().take(300).collect::<String>());
            }
            panic!("timed out waiting for a frame");
        }
    }
}

/// A server with its owner logged in.
pub async fn with_owner() -> (TestServer, Identity, Client, Ready) {
    let server = start().await;
    let olivia = Identity::generate("Olivia").unwrap();
    let mut options = server.options();
    options.claim = Some(server.claim.clone());
    let (session, ready) = Session::connect(&olivia, &options).await.unwrap();
    (server, olivia, session.into(), ready)
}

/// An invite made by `owner`.
pub async fn invite(owner: &mut Client) -> String {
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

/// Someone new who joins with an invite of `owner`.
pub async fn join(
    server: &TestServer,
    owner: &mut Client,
    name: &str,
) -> (Identity, Client, Ready) {
    let code = invite(owner).await;
    let identity = Identity::generate(name).unwrap();
    let mut options = server.options();
    options.invite = Some(code);
    let (session, ready) = Session::connect(&identity, &options).await.unwrap();
    (identity, session.into(), ready)
}

pub fn channel(ready: &Ready, kind: schatter_core::wire::ChannelKind) -> String {
    ready
        .channels
        .iter()
        .find(|c| c.kind == kind)
        .expect("a channel of that kind")
        .id
        .clone()
}
