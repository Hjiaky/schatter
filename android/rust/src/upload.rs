//! Files on their way to a server, for a message or for a channel's files.
//!
//! After `client/src/lib/server.svelte.ts` (`upload`, `transfer`, `pieces`)
//! and `native/src/fetch.rs`: the server gives a ticket over the
//! connection, the bytes go to it in pieces over plain HTTP, each answered
//! with how to go on. What a phone adds: a file is never held whole, only a
//! piece of it at a time, and a connection lost on the way is waited for.
//!
//! Each upload is a task of its own, so that none holds up the engine. At
//! most [`MAX_UPLOADS`] are known at once, of which [`SERVER_AT_ONCE`] of a
//! server's and [`AT_ONCE`] of all run: a slow server holds up its own. What
//! a server answers has an end: every wait has a time, a piece is sent again
//! a few times at most, and a ticket's address is only ever taken for a
//! place on the server the file is meant for.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use schatter_core::http::{self, Limits};
use schatter_core::wire::{Frame, Request};
use schatter_core::{Handle, new_id};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::{Semaphore, oneshot, watch};

use crate::engine::{self, Out, Worker};
use crate::strip::{PNG, strip_jpeg, strip_png};

/// Uploads known at once, running or waiting for their turn.
pub const MAX_UPLOADS: usize = 256;
/// Running at once, of one server: each holds one of the four tickets a
/// member has there.
const SERVER_AT_ONCE: usize = 2;
/// And of all servers.
const AT_ONCE: usize = 6;
/// How long the server has to hand out a ticket.
const TICKET_WITHIN: Duration = Duration::from_secs(15);
/// How long one piece may take, its answer included; the server's time for it
/// is the same.
const PIECE_WITHIN: Duration = Duration::from_secs(120);
/// How often a piece that failed is sent again.
const TRIES: u32 = 5;
/// How long a lost connection is waited for before the upload is given up,
/// and how often one is begun anew for it.
const BACK_WITHIN: Duration = Duration::from_secs(45);
const ANEW: u32 = 3;
/// The largest thumbnail the server keeps.
const THUMB_BYTES: u64 = 64 * 1024;
/// What a server says when it refuses is shown up to here.
const MAX_SAID: usize = 300;

#[derive(Debug, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Cmd {
    /// Sends the file at `path`, a copy of the app's own that stays there
    /// until the upload has ended.
    Start {
        server: String,
        channel: String,
        /// The app's own name for this upload, which every word about it
        /// carries.
        id: String,
        path: String,
        /// A small picture of it (WebP or JPEG), sent before it.
        #[serde(default)]
        thumb: Option<String>,
        /// Take out of a photo where it was taken.
        #[serde(default)]
        strip: bool,
    },
    Cancel {
        id: String,
    },
}

#[derive(Debug, Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Update {
    /// The thumbnail counts in both.
    Progress { id: String, sent: u64, size: u64 },
    /// The server has it: what a message names it by.
    Done {
        id: String,
        hash: String,
        /// Of what was sent, which is less than the file where a photo lost
        /// where it was taken.
        size: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        thumb: Option<String>,
    },
    /// `why` is a key of `client/src/locales`, with `values` to fill in, or
    /// what the server said. Nothing is told of an upload that was cancelled.
    Failed {
        id: String,
        why: String,
        #[serde(skip_serializing_if = "BTreeMap::is_empty")]
        values: BTreeMap<&'static str, String>,
    },
}

/// Why an upload ended without the file being there.
#[derive(Debug)]
enum Fail {
    /// For good.
    No {
        why: String,
        values: BTreeMap<&'static str, String>,
    },
    /// The connection broke, or the server no longer knows the upload, as
    /// when it lost the connection of who sends it: it may be begun anew
    /// once there is another connection. The key says so if there is none.
    Lost(&'static str),
}

impl Fail {
    fn no(why: &str) -> Self {
        Fail::No {
            why: why.to_owned(),
            values: BTreeMap::new(),
        }
    }

    fn with(why: &str, name: &'static str, value: String) -> Self {
        Fail::No {
            why: why.to_owned(),
            values: BTreeMap::from([(name, value)]),
        }
    }
}

/// The connection to a server as an upload sees it: which one it is, counted
/// up, and its handle while there is one.
type Line = (u64, Option<Handle>);
/// Who waits for a ticket, by server and the id it was asked for with. The
/// server is part of it: none can answer for another.
type Tickets = Arc<Mutex<BTreeMap<(String, String), oneshot::Sender<Result<String, String>>>>>;
/// Uploads that are known, by their id. Letting go of the sender ends one.
type Running = Arc<Mutex<BTreeMap<String, (String, oneshot::Sender<()>)>>>;

fn locked<T>(it: &Mutex<T>) -> MutexGuard<'_, T> {
    it.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) struct Uploads {
    out: Out,
    running: Running,
    tickets: Tickets,
    gate: Arc<Semaphore>,
    /// By server, for as long as it is in the list.
    servers: BTreeMap<String, (Arc<Semaphore>, watch::Sender<Line>)>,
}

impl Uploads {
    pub(crate) fn new(out: Out) -> Self {
        Self {
            out,
            running: Running::default(),
            tickets: Tickets::default(),
            gate: Arc::new(Semaphore::new(AT_ONCE)),
            servers: BTreeMap::new(),
        }
    }

    /// The connection of a server came up (`Some`) or was lost.
    pub(crate) fn line(&mut self, server: &str, handle: Option<Handle>) {
        let (_, line) = self.servers.entry(server.to_owned()).or_insert_with(|| {
            (
                Arc::new(Semaphore::new(SERVER_AT_ONCE)),
                watch::Sender::new((0, None)),
            )
        });
        line.send_modify(|line| {
            if handle.is_some() {
                line.0 += 1;
            }
            line.1 = handle;
        });
    }

    /// The server is no longer in the list: what was on its way there ends.
    pub(crate) fn forget(&mut self, server: &str) {
        self.servers.remove(server);
        locked(&self.running).retain(|_, (to, _)| to != server);
    }

    /// Whether a frame is the answer to an upload: then nobody else is told.
    pub(crate) fn answer(&self, server: &str, frame: &Frame) -> bool {
        let (id, said) = match frame {
            Frame::FileTicket { id, url } => (id, Ok(url.clone())),
            Frame::Error {
                code,
                message,
                reference: Some(id),
                ..
            } => {
                let said = if message.is_empty() { code } else { message };
                (id, Err(said.chars().take(MAX_SAID).collect()))
            }
            _ => return false,
        };
        let waiting = locked(&self.tickets).remove(&(server.to_owned(), id.clone()));
        let known = waiting.is_some();
        if let Some(waiting) = waiting {
            let _ = waiting.send(said);
        }
        known
    }
}

impl Worker {
    pub(crate) async fn upload_command(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Start {
                server,
                channel,
                id,
                path,
                thumb,
                strip,
            } => {
                let limits = self
                    .conns
                    .get(&server)
                    .and_then(|c| c.state.as_ref())
                    .filter(|s| s.server.has("files"))
                    .map(|s| s.server.limits);
                let uploads = &self.uploads;
                let refused = match (&limits, uploads.servers.get(&server)) {
                    (None, _) | (_, None) => Some("core.conn.notConnected"),
                    (Some(limits), _) if limits.upload == 0 => Some("core.file.noUploads"),
                    _ if locked(&uploads.running).len() >= MAX_UPLOADS => {
                        Some("chat.upload.failed")
                    }
                    _ => None,
                };
                let (None, Some(limits), Some((turn, line))) =
                    (refused, limits, uploads.servers.get(&server))
                else {
                    let why = refused.unwrap_or("chat.upload.failed");
                    tell(&uploads.out, failed(id, Fail::no(why))).await;
                    return;
                };
                let (stop, stopped) = oneshot::channel();
                {
                    let mut running = locked(&uploads.running);
                    // The app names each attempt anew; one that is under way
                    // is not started twice.
                    if running.contains_key(&id) {
                        return;
                    }
                    running.insert(id.clone(), (server.clone(), stop));
                }
                let job = Job {
                    out: uploads.out.clone(),
                    tickets: uploads.tickets.clone(),
                    turns: [turn.clone(), uploads.gate.clone()],
                    line: line.subscribe(),
                    server,
                    channel,
                    id: id.clone(),
                    path: path.into(),
                    thumb: thumb.map(Into::into),
                    strip,
                    max: limits.upload,
                    // What the server names is held to what a phone has room for.
                    chunk: limits.upload_chunk.clamp(16 * 1024, 1024 * 1024),
                    open: Mutex::new(None),
                };
                let running = uploads.running.clone();
                tokio::spawn(async move {
                    job.run(stopped).await;
                    locked(&running).remove(&id);
                });
            }
            Cmd::Cancel { id } => {
                locked(&self.uploads.running).remove(&id);
            }
        }
    }
}

async fn tell(out: &Out, update: Update) {
    out.tell(engine::Update::Upload(update)).await;
}

fn failed(id: String, fail: Fail) -> Update {
    let (why, values) = match fail {
        Fail::No { why, values } => (why, values),
        Fail::Lost(why) => (why.to_owned(), BTreeMap::new()),
    };
    Update::Failed { id, why, values }
}

/// One upload.
struct Job {
    out: Out,
    tickets: Tickets,
    turns: [Arc<Semaphore>; 2],
    line: watch::Receiver<Line>,
    server: String,
    channel: String,
    id: String,
    path: PathBuf,
    thumb: Option<PathBuf>,
    strip: bool,
    max: u64,
    chunk: usize,
    /// The `file_begin` that has a ticket or waits for one, and whom it was
    /// asked of: to be taken back if it comes to nothing.
    open: Mutex<Option<(String, Handle)>>,
}

impl Job {
    async fn run(self, stopped: oneshot::Receiver<()>) {
        let done = tokio::select! {
            biased;
            _ = stopped => None,
            done = self.go() => Some(done),
        };
        // The ticket would hold one of the member's four places for half an
        // hour. Frames are dealt with in order, so this also ends one that
        // is still on its way.
        self.take_back().await;
        match done {
            None => {}
            Some(Ok(update)) => tell(&self.out, update).await,
            Some(Err(fail)) => tell(&self.out, failed(self.id.clone(), fail)).await,
        }
    }

    async fn take_back(&self) {
        let open = locked(&self.open).take();
        if let Some((id, handle)) = open {
            locked(&self.tickets).remove(&(self.server.clone(), id.clone()));
            let cancel = handle.request(Request::FileCancel { id });
            let _ = tokio::time::timeout(TICKET_WITHIN, cancel).await;
        }
    }

    async fn go(&self) -> Result<Update, Fail> {
        let broken = |_| Fail::no("chat.upload.failed");
        // This server's turn first: while one waits for it, it holds none of
        // the turns of the others.
        let _its = self.turns[0].acquire().await.map_err(broken)?;
        let _turn = self.turns[1].acquire().await.map_err(broken)?;
        let (path, thumb, strip, max) =
            (self.path.clone(), self.thumb.clone(), self.strip, self.max);
        let ready = tokio::task::spawn_blocking(move || prepare(&path, thumb, strip, max))
            .await
            .map_err(|_| Fail::no("chat.upload.failed"))??;
        let lead = ready.thumb.as_ref().map_or(0, |t| t.size);
        let size = lead + ready.file.size;
        if let Some(thumb) = &ready.thumb {
            self.send(thumb, 0, size).await?;
        }
        self.send(&ready.file, lead, size).await?;
        Ok(Update::Done {
            id: self.id.clone(),
            hash: ready.file.hash.clone(),
            size: ready.file.size,
            thumb: ready.thumb.as_ref().map(|t| t.hash.clone()),
        })
    }

    /// Sends one part to its end, over as many connections as that takes.
    async fn send(&self, part: &Part, lead: u64, size: u64) -> Result<(), Fail> {
        let mut line = self.line.clone();
        let mut anew = 0;
        loop {
            let (which, handle) = line.borrow_and_update().clone();
            let lost = match handle {
                None => "core.conn.notConnected",
                Some(handle) => match self.over(&handle, part, lead, size).await {
                    Err(Fail::Lost(why)) => why,
                    // Done, or no for good.
                    end => return end,
                },
            };
            self.take_back().await;
            anew += 1;
            if anew > ANEW {
                return Err(Fail::Lost(lost));
            }
            // The next connection, not the one that was lost: the server
            // drops what a member was sending when they go.
            let back = line.wait_for(|(now, handle)| *now > which && handle.is_some());
            match tokio::time::timeout(BACK_WITHIN, back).await {
                Ok(Ok(_)) => {}
                _ => return Err(Fail::Lost(lost)),
            }
        }
    }

    /// Sends one part over one connection: a ticket, then the pieces.
    async fn over(&self, handle: &Handle, part: &Part, lead: u64, size: u64) -> Result<(), Fail> {
        let url = self.ticket(handle, part).await?;
        // Whatever host the server names, the file goes to the server it is
        // meant for or nowhere.
        let path = ticket_path(&url).ok_or_else(|| Fail::no("core.file.notAccepted"))?;
        self.pieces(&path, part, lead, size).await?;
        // The server closed it with the last piece.
        locked(&self.open).take();
        Ok(())
    }

    async fn ticket(&self, handle: &Handle, part: &Part) -> Result<String, Fail> {
        let id = new_id().map_err(|_| Fail::no("chat.upload.failed"))?;
        let (tx, rx) = oneshot::channel();
        locked(&self.tickets).insert((self.server.clone(), id.clone()), tx);
        *locked(&self.open) = Some((id.clone(), handle.clone()));
        let asked = async {
            handle
                .request(Request::FileBegin {
                    id,
                    channel: self.channel.clone(),
                    size: part.size,
                    sha256: part.hash.clone(),
                })
                .await
                .map_err(|e| match e {
                    // Not at another time either, and not in the clear.
                    schatter_core::Error::Unsealed => Fail::no("encrypted.noFiles"),
                    _ => Fail::Lost("core.conn.notConnected"),
                })?;
            match rx.await {
                Ok(Ok(url)) => Ok(url),
                Ok(Err(said)) => Err(Fail::no(&said)),
                Err(_) => Err(Fail::Lost("core.conn.noResponse")),
            }
        };
        tokio::time::timeout(TICKET_WITHIN, asked)
            .await
            .unwrap_or(Err(Fail::Lost("core.conn.noResponse")))
    }

    /// Sends the pieces, going on from where the server says it is.
    async fn pieces(&self, path: &str, part: &Part, lead: u64, size: u64) -> Result<(), Fail> {
        let unreadable = |_: io::Error| Fail::no("chat.upload.failed");
        let mut file = tokio::fs::File::open(part.file.path())
            .await
            .map_err(unreadable)?;
        let limits = Limits::new(4096, PIECE_WITHIN);
        let chunk = self.chunk as u64;
        let mut piece = Vec::new();
        let (mut at, mut tries) = (0u64, 0u32);
        // Every piece twice and a few more: a server that sends the upload
        // back again and again does not keep it going.
        let most = (part.size / chunk).saturating_add(1).saturating_mul(2) + 8;
        for _ in 0..most {
            let end = at.saturating_add(chunk).min(part.size);
            if at >= end {
                return Err(Fail::no("core.file.notAccepted"));
            }
            piece.resize(usize::try_from(end - at).unwrap_or(0), 0);
            file.seek(io::SeekFrom::Start(at))
                .await
                .map_err(unreadable)?;
            file.read_exact(&mut piece).await.map_err(unreadable)?;
            let answer = http::put(
                &self.server,
                &format!("{path}?at={at}"),
                "application/octet-stream",
                &piece,
                &limits,
            )
            .await;
            let fail = match answer.as_ref().map(|r| r.status) {
                Ok(201) => {
                    self.progress(lead + part.size, size).await;
                    return Ok(());
                }
                Ok(204) => {
                    at = end;
                    tries = 0;
                    self.progress(lead + at, size).await;
                    continue;
                }
                Ok(409) => {
                    let said = answer.as_ref().ok().and_then(|r| place(&r.body));
                    if let Some(said) = said.filter(|said| *said < part.size) {
                        at = said;
                    }
                    // Without a place the piece before is still being taken
                    // in, as when its connection broke: a little later.
                    Fail::no("core.file.disagree")
                }
                Ok(404) => return Err(Fail::Lost("core.file.interrupted")),
                Ok(422) => return Err(Fail::no("core.file.damaged")),
                Ok(status) => Fail::with("core.file.refusedStatus", "status", status.to_string()),
                Err(_) => Fail::Lost("core.conn.brokeOff"),
            };
            tries += 1;
            if tries >= TRIES {
                return Err(fail);
            }
            tokio::time::sleep(Duration::from_millis(500) * tries).await;
        }
        Err(Fail::no("core.file.disagree"))
    }

    async fn progress(&self, sent: u64, size: u64) {
        let id = self.id.clone();
        tell(&self.out, Update::Progress { id, sent, size }).await;
    }
}

/// Where the server says an upload is.
fn place(body: &[u8]) -> Option<u64> {
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()?
        .get("at")?
        .as_u64()
}

/// The path of an upload ticket, on the server it was asked of whatever host
/// it names; as the native client reads it.
fn ticket_path(url: &str) -> Option<String> {
    let path = match url.find("://") {
        Some(at) => {
            let rest = &url[at + 3..];
            &rest[rest.find('/')?..]
        }
        None => url,
    };
    let ticket = path.strip_prefix("/api/upload/")?;
    let sound = !ticket.is_empty()
        && ticket.len() <= 128
        && ticket
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    sound.then(|| path.to_owned())
}

// ------------------------------------------------------------ the file

/// A file to read: the app's copy, or one made here that goes with this.
enum Source {
    Kept(PathBuf),
    Made(PathBuf),
}

impl Source {
    fn path(&self) -> &Path {
        match self {
            Source::Kept(path) | Source::Made(path) => path,
        }
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        if let Source::Made(path) = self {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// What is sent with one ticket.
struct Part {
    file: Source,
    size: u64,
    hash: String,
}

struct Prepared {
    file: Part,
    thumb: Option<Part>,
}

/// Reads the file through: without its place where that is wished, its size
/// held to what the server takes, and its hash.
fn prepare(path: &Path, thumb: Option<PathBuf>, strip: bool, max: u64) -> Result<Prepared, Fail> {
    let unreadable = |_: io::Error| Fail::no("chat.upload.failed");
    let file = match strip.then(|| stripped(path)).transpose() {
        Ok(Some(Some(made))) => made,
        Ok(_) => Source::Kept(path.to_owned()),
        // Not sent with its place because there was no room to take it out.
        Err(e) => return Err(unreadable(e)),
    };
    let file = part(file).map_err(unreadable)?;
    if file.size == 0 {
        return Err(Fail::no("core.file.empty"));
    }
    if file.size > max {
        let mb = max.saturating_add(500_000) / 1_000_000;
        return Err(Fail::with("core.file.tooLarge", "limit", mb.to_string()));
    }
    // A thumbnail that cannot be had is none: the file goes without.
    let thumb = thumb
        .and_then(|path| part(Source::Kept(path)).ok())
        .filter(|t| (1..=THUMB_BYTES).contains(&t.size) && t.hash != file.hash);
    Ok(Prepared { file, thumb })
}

fn part(file: Source) -> io::Result<Part> {
    let mut hasher = Sha256::new();
    let mut from = File::open(file.path())?;
    let mut size = 0;
    let mut buf = vec![0; 64 * 1024];
    loop {
        let n = from.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        size += n as u64;
    }
    let hash = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok(Part { file, size, hash })
}

/// A copy of a photo without where it was taken; `None` for what is no JPEG
/// or PNG, or does not read as one, which is sent as it is, as the web client
/// does.
fn stripped(path: &Path) -> io::Result<Option<Source>> {
    let mut from = BufReader::new(File::open(path)?);
    let strip: fn(&mut BufReader<File>, &mut BufWriter<File>) -> io::Result<bool> =
        match from.fill_buf()? {
            b if b.starts_with(b"\xff\xd8") => strip_jpeg,
            b if b.starts_with(PNG) => strip_png,
            _ => return Ok(None),
        };
    let mut name = path.as_os_str().to_owned();
    name.push(".plain");
    let made = Source::Made(name.into());
    let mut to = BufWriter::new(File::create(made.path())?);
    match strip(&mut from, &mut to) {
        Ok(true) => {
            to.flush()?;
            Ok(Some(made))
        }
        Ok(false) => Ok(None),
        // It ends before it should: not a picture that is understood.
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ticket_leads_nowhere_else() {
        assert_eq!(
            ticket_path("/api/upload/ab1").as_deref(),
            Some("/api/upload/ab1")
        );
        let elsewhere = ticket_path("https://evil.example/api/upload/ab1");
        assert_eq!(elsewhere.as_deref(), Some("/api/upload/ab1"));
        for bad in [
            "",
            "/",
            "/api/upload/",
            "/api/upload/a/b",
            "/api/upload/a?x",
            "/f/a",
            "x://y",
        ] {
            assert_eq!(ticket_path(bad), None, "{bad}");
        }
    }
}
