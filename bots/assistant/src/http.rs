//! HTTP/1.1 to a model's endpoint: one `POST` per connection, its answer
//! read as it arrives. Nothing here believes the endpoint: the head of an
//! answer is at most [`MAX_HEAD`] bytes, a chunk's size line at most
//! [`MAX_CHUNK_LINE`], the whole body at most what the caller allows, and
//! every read has a time to arrive in. What breaks a bound is an error,
//! never a panic and never a buffer that grows without end. No redirect is
//! followed, nothing is kept between requests.

use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::Instant;
use tokio_rustls::TlsConnector;

/// The longest head of an answer: status line and headers.
pub const MAX_HEAD: usize = 16 * 1024;
/// Interim answers (`100 Continue`) skipped before the one that counts.
const MAX_INTERIM: usize = 4;
/// The longest line of a chunked body's sizes (with its extensions).
pub const MAX_CHUNK_LINE: usize = 1024;
/// What is read from the socket at once.
const READ: usize = 16 * 1024;

/// What went wrong, in words fit for a log. None of them holds a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The address could not be reached, or TLS failed.
    Connect(String),
    /// Nothing arrived in time.
    Timeout,
    /// The endpoint sent what HTTP is not, or more than allowed.
    Broken(&'static str),
    /// The connection ended before the answer did.
    Cut,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Connect(why) => write!(f, "could not connect: {why}"),
            Error::Timeout => f.write_str("no answer in time"),
            Error::Broken(why) => write!(f, "a broken answer: {why}"),
            Error::Cut => f.write_str("the connection ended early"),
        }
    }
}

/// Where requests go: `http(s)://host[:port][/path]`, without user, query
/// or fragment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    pub tls: bool,
    /// As written, without brackets around an IPv6 address.
    pub host: String,
    pub port: u16,
    /// Without a slash at the end; empty for the root.
    pub path: String,
}

impl Url {
    pub fn parse(text: &str) -> Result<Url, &'static str> {
        let (tls, rest) = if let Some(rest) = text.strip_prefix("https://") {
            (true, rest)
        } else if let Some(rest) = text.strip_prefix("http://") {
            (false, rest)
        } else {
            return Err("an address starts with https:// or http://");
        };
        if text.len() > 2048 || text.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err("an address of one line, without spaces");
        }
        if rest.contains(['?', '#', '@']) {
            return Err("an address without user, query or fragment");
        }
        let (authority, path) = match rest.find('/') {
            Some(at) => rest.split_at(at),
            None => (rest, ""),
        };
        let (host, port) = if let Some(inner) = authority.strip_prefix('[') {
            let (host, after) = inner.split_once(']').ok_or("an IPv6 address in brackets")?;
            let port = match after {
                "" => None,
                p => Some(p.strip_prefix(':').ok_or("a port after a colon")?),
            };
            if host.parse::<std::net::Ipv6Addr>().is_err() {
                return Err("an IPv6 address in brackets");
            }
            (host, port)
        } else {
            match authority.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            }
        };
        let host_ok = !host.is_empty()
            && host.len() <= 253
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'));
        if !host_ok {
            return Err("a host name of letters, digits, dots and hyphens");
        }
        let port = match port {
            None => {
                if tls {
                    443
                } else {
                    80
                }
            }
            Some(p) => p
                .parse::<u16>()
                .ok()
                .filter(|p| *p != 0)
                .ok_or("a port from 1 to 65535")?,
        };
        let path = path.trim_end_matches('/');
        if !path.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("a path of plain characters");
        }
        Ok(Url {
            tls,
            host: host.to_ascii_lowercase(),
            port,
            path: path.to_owned(),
        })
    }

    /// Whether the host is this machine: a loopback address or `localhost`.
    pub fn is_loopback(&self) -> bool {
        self.host == "localhost"
            || self
                .host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    }

    /// Whether the host is an address of a private network (or this
    /// machine): where plain HTTP does not cross the internet.
    pub fn is_private(&self) -> bool {
        if self.is_loopback() {
            return true;
        }
        match self.host.parse::<std::net::IpAddr>() {
            Ok(std::net::IpAddr::V4(ip)) => ip.is_private() || ip.is_link_local(),
            Ok(std::net::IpAddr::V6(ip)) => {
                let first = ip.segments().first().copied().unwrap_or(0);
                // fc00::/7 (unique local) and fe80::/10 (link local).
                (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
            }
            Err(_) => false,
        }
    }

    /// The `Host` header.
    fn authority(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        let default = if self.tls { 443 } else { 80 };
        if self.port == default {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }
}

/// How long the parts of a request may take.
#[derive(Debug, Clone, Copy)]
pub struct Times {
    /// For TCP and TLS to come up.
    pub connect: Duration,
    /// For the head of the answer, after the request is sent: a model may
    /// think a while before its first word.
    pub head: Duration,
    /// Between two reads of the body.
    pub idle: Duration,
    /// For all of it, from the first byte sent to the last read.
    pub total: Duration,
}

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

/// An answer whose head has been read; its body is read with
/// [`Response::chunk`].
pub struct Response {
    pub status: u16,
    /// The `Content-Type`, without parameters, lowercase.
    pub content_type: Option<String>,
    io: Box<dyn Io>,
    body: Body,
    /// Read from the socket and not yet handed on.
    raw: Vec<u8>,
    /// Body bytes handed on so far.
    taken: usize,
    max_body: usize,
    idle: Duration,
    deadline: Instant,
    done: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Body {
    /// So many bytes still to come.
    Length(usize),
    /// Chunked: so many bytes of the current chunk still to come, and
    /// whether its CRLF is still to be read.
    Chunked { left: usize, crlf: bool },
    /// Until the connection ends.
    Close,
}

/// Sends `body` to `path` of `url` with `headers`, and reads the head of
/// the answer. The body of the answer is bounded by `max_body`.
pub async fn post(
    url: &Url,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    times: Times,
    max_body: usize,
) -> Result<Response, Error> {
    let deadline = Instant::now() + times.total;
    let mut io = tokio::time::timeout(times.connect, connect(url))
        .await
        .map_err(|_| Error::Timeout)??;
    let mut head = format!(
        "POST {}{} HTTP/1.1\r\nHost: {}\r\nUser-Agent: schatter-assistant\r\n\
         Content-Type: application/json\r\nAccept: text/event-stream\r\n\
         Content-Length: {}\r\nConnection: close\r\n",
        url.path,
        path,
        url.authority(),
        body.len()
    );
    for (name, value) in headers {
        // Checked when the configuration was read; a line break here would
        // be a header of the endpoint's choosing.
        if name.contains(['\r', '\n', ':']) || value.contains(['\r', '\n']) {
            return Err(Error::Broken("a header with a line break"));
        }
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    let send = async {
        io.write_all(head.as_bytes()).await?;
        io.write_all(body).await?;
        io.flush().await
    };
    tokio::time::timeout_at(deadline, send)
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(|_| Error::Cut)?;

    let head_by = deadline.min(Instant::now() + times.head);
    let mut raw = Vec::new();
    for _ in 0..=MAX_INTERIM {
        let end = tokio::time::timeout_at(head_by, read_head(&mut io, &mut raw))
            .await
            .map_err(|_| Error::Timeout)??;
        let (status, content_type, body) = parse_head(raw.get(..end).unwrap_or_default())?;
        raw.drain(..end);
        if (100..200).contains(&status) {
            continue;
        }
        let body = if status == 204 || status == 304 {
            Body::Length(0)
        } else {
            body
        };
        return Ok(Response {
            status,
            content_type,
            io,
            body,
            raw,
            taken: 0,
            max_body,
            idle: times.idle,
            deadline,
            done: false,
        });
    }
    Err(Error::Broken("too many interim answers"))
}

async fn connect(url: &Url) -> Result<Box<dyn Io>, Error> {
    let tcp = TcpStream::connect((url.host.as_str(), url.port))
        .await
        .map_err(|e| Error::Connect(e.kind().to_string()))?;
    let _ = tcp.set_nodelay(true);
    if !url.tls {
        return Ok(Box::new(tcp));
    }
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .map_err(|e| Error::Connect(format!("TLS: {e}")))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name =
        ServerName::try_from(url.host.clone()).map_err(|e| Error::Connect(format!("TLS: {e}")))?;
    let tls = TlsConnector::from(Arc::new(config))
        .connect(name, tcp)
        .await
        .map_err(|e| Error::Connect(format!("TLS: {e}")))?;
    Ok(Box::new(tls))
}

/// Reads into `raw` until it holds a whole head; returns where the head
/// ends (after its empty line).
async fn read_head(io: &mut Box<dyn Io>, raw: &mut Vec<u8>) -> Result<usize, Error> {
    loop {
        if let Some(end) = head_end(raw) {
            return Ok(end);
        }
        if raw.len() >= MAX_HEAD {
            return Err(Error::Broken("a head too long"));
        }
        let mut buf = vec![0u8; READ.min(MAX_HEAD.saturating_sub(raw.len()).max(1))];
        let n = io.read(&mut buf).await.map_err(|_| Error::Cut)?;
        if n == 0 {
            return Err(Error::Cut);
        }
        raw.extend_from_slice(buf.get(..n).unwrap_or_default());
    }
}

fn head_end(raw: &[u8]) -> Option<usize> {
    raw.windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|at| at.saturating_add(4))
        .filter(|end| *end <= MAX_HEAD)
}

/// The status, the content type and how the body is framed.
fn parse_head(head: &[u8]) -> Result<(u16, Option<String>, Body), Error> {
    let head = std::str::from_utf8(head).map_err(|_| Error::Broken("a head that is not text"))?;
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or_default();
    let mut parts = status_line.splitn(3, ' ');
    let version = parts.next().unwrap_or_default();
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Err(Error::Broken("not HTTP/1"));
    }
    let status = parts
        .next()
        .filter(|s| s.len() == 3)
        .and_then(|s| s.parse::<u16>().ok())
        .filter(|s| (100..600).contains(s))
        .ok_or(Error::Broken("a status that is none"))?;
    let mut content_type = None;
    let mut length = None;
    let mut chunked = false;
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let (name, value) = line
            .split_once(':')
            .ok_or(Error::Broken("a header without a colon"))?;
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "content-type" => {
                let kind = value.split(';').next().unwrap_or_default().trim();
                content_type = Some(kind.to_ascii_lowercase());
            }
            "content-length" => {
                let n = value
                    .parse::<usize>()
                    .map_err(|_| Error::Broken("a length that is none"))?;
                if length.is_some_and(|l| l != n) {
                    return Err(Error::Broken("two lengths"));
                }
                length = Some(n);
            }
            "transfer-encoding" => {
                let last = value.rsplit(',').next().unwrap_or_default().trim();
                if last.eq_ignore_ascii_case("chunked") {
                    chunked = true;
                } else {
                    return Err(Error::Broken("an encoding that is not chunked"));
                }
            }
            _ => {}
        }
    }
    let body = if chunked {
        Body::Chunked {
            left: 0,
            crlf: false,
        }
    } else if let Some(n) = length {
        Body::Length(n)
    } else {
        Body::Close
    };
    Ok((status, content_type, body))
}

impl Response {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The next bytes of the body, as they come; `None` at its end. An
    /// error ends the answer: what came before it stands.
    pub async fn chunk(&mut self) -> Result<Option<Vec<u8>>, Error> {
        loop {
            if self.done {
                return Ok(None);
            }
            if let Some(out) = self.decode()? {
                self.taken = self.taken.saturating_add(out.len());
                if self.taken > self.max_body {
                    self.done = true;
                    return Err(Error::Broken("a body longer than allowed"));
                }
                return Ok(Some(out));
            }
            if self.done {
                return Ok(None);
            }
            let by = self.deadline.min(Instant::now() + self.idle);
            let mut buf = vec![0u8; READ];
            let n = tokio::time::timeout_at(by, self.io.read(&mut buf))
                .await
                .map_err(|_| Error::Timeout)?
                .map_err(|_| Error::Cut)?;
            if n == 0 {
                self.done = true;
                return match self.body {
                    Body::Close => Ok(None),
                    Body::Length(0) => Ok(None),
                    _ => Err(Error::Cut),
                };
            }
            self.raw.extend_from_slice(buf.get(..n).unwrap_or_default());
        }
    }

    /// Takes what `raw` holds of the body: `Some` with bytes, or `None`
    /// when more has to be read (or the body is done).
    fn decode(&mut self) -> Result<Option<Vec<u8>>, Error> {
        match self.body {
            Body::Close => {
                if self.raw.is_empty() {
                    return Ok(None);
                }
                Ok(Some(std::mem::take(&mut self.raw)))
            }
            Body::Length(left) => {
                if left == 0 {
                    self.done = true;
                    return Ok(None);
                }
                if self.raw.is_empty() {
                    return Ok(None);
                }
                let n = left.min(self.raw.len());
                let out: Vec<u8> = self.raw.drain(..n).collect();
                self.body = Body::Length(left.saturating_sub(n));
                if left == n {
                    self.done = true;
                }
                Ok(Some(out))
            }
            Body::Chunked { left, crlf } => {
                if left > 0 {
                    if self.raw.is_empty() {
                        return Ok(None);
                    }
                    let n = left.min(self.raw.len());
                    let out: Vec<u8> = self.raw.drain(..n).collect();
                    self.body = Body::Chunked {
                        left: left.saturating_sub(n),
                        crlf,
                    };
                    return Ok(Some(out));
                }
                if crlf {
                    if self.raw.len() < 2 {
                        return Ok(None);
                    }
                    if self.raw.get(..2) != Some(b"\r\n") {
                        return Err(Error::Broken("a chunk without its line end"));
                    }
                    self.raw.drain(..2);
                    self.body = Body::Chunked {
                        left: 0,
                        crlf: false,
                    };
                }
                // The size line of the next chunk.
                let Some(at) = self.raw.windows(2).position(|w| w == b"\r\n") else {
                    if self.raw.len() > MAX_CHUNK_LINE {
                        return Err(Error::Broken("a chunk size line too long"));
                    }
                    return Ok(None);
                };
                if at > MAX_CHUNK_LINE {
                    return Err(Error::Broken("a chunk size line too long"));
                }
                let line = self.raw.get(..at).unwrap_or_default();
                let size = std::str::from_utf8(line)
                    .ok()
                    .and_then(|l| l.split(';').next())
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.len() <= 15)
                    .and_then(|s| usize::from_str_radix(s, 16).ok())
                    .ok_or(Error::Broken("a chunk size that is none"))?;
                self.raw.drain(..at.saturating_add(2));
                if size == 0 {
                    // Trailers, if any, are not read: the answer is whole.
                    self.done = true;
                    return Ok(None);
                }
                self.body = Body::Chunked {
                    left: size,
                    crlf: true,
                };
                // Bytes of the new chunk may be there already.
                self.decode()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;

    #[test]
    fn addresses_are_read_and_held_to_their_form() {
        let u = Url::parse("http://127.0.0.1:8080/v1/").unwrap();
        assert_eq!(
            (u.tls, u.host.as_str(), u.port, u.path.as_str()),
            (false, "127.0.0.1", 8080, "/v1")
        );
        assert!(u.is_loopback() && u.is_private());
        let u = Url::parse("https://API.anthropic.com").unwrap();
        assert_eq!(
            (u.tls, u.host.as_str(), u.port, u.path.as_str()),
            (true, "api.anthropic.com", 443, "")
        );
        assert!(!u.is_private());
        let u = Url::parse("http://[::1]:11434/v1").unwrap();
        assert_eq!(u.host, "::1");
        assert_eq!(u.authority(), "[::1]:11434");
        assert!(u.is_loopback());
        assert!(
            Url::parse("http://192.168.1.9:8000/v1")
                .unwrap()
                .is_private()
        );
        assert!(!Url::parse("http://gpu.example:8000").unwrap().is_private());
        for bad in [
            "ftp://x",
            "http://",
            "http://user@host",
            "http://host/?q",
            "http://host:0",
            "http://host:99999",
            "http://ho st",
            "http://host\r\nX: y",
            "http://[zz]:1",
            "http://host/päth",
        ] {
            assert!(Url::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn heads_are_read_and_bounded() {
        let (s, t, b) =
            parse_head(b"HTTP/1.1 200 OK\r\nContent-Type: Text/Event-Stream; charset=utf-8\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
        assert_eq!(s, 200);
        assert_eq!(t.as_deref(), Some("text/event-stream"));
        assert_eq!(
            b,
            Body::Chunked {
                left: 0,
                crlf: false
            }
        );
        let (_, _, b) = parse_head(b"HTTP/1.0 200 OK\r\nContent-Length: 5\r\n\r\n").unwrap();
        assert_eq!(b, Body::Length(5));
        for bad in [
            &b"HTTP/2 200 OK\r\n\r\n"[..],
            b"HTTP/1.1 2000 OK\r\n\r\n",
            b"HTTP/1.1 099 x\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nno colon\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Length: -1\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip\r\n\r\n",
            b"HTTP/1.1 200 \xff\r\n\r\n",
        ] {
            assert!(
                parse_head(bad).is_err(),
                "{:?}",
                String::from_utf8_lossy(bad)
            );
        }
    }

    /// Serves `answer` once to whoever connects, written in the pieces
    /// given, and returns the address.
    async fn serve(pieces: Vec<Vec<u8>>, pause: Duration) -> Url {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 65536];
            let _ = s.read(&mut buf).await;
            for p in pieces {
                if s.write_all(&p).await.is_err() {
                    return;
                }
                let _ = s.flush().await;
                tokio::time::sleep(pause).await;
            }
        });
        Url::parse(&format!("http://{addr}")).unwrap()
    }

    fn times() -> Times {
        Times {
            connect: Duration::from_secs(2),
            head: Duration::from_secs(2),
            idle: Duration::from_millis(500),
            total: Duration::from_secs(5),
        }
    }

    async fn body_of(url: &Url, max: usize) -> Result<Vec<u8>, Error> {
        let mut r = post(
            url,
            "/x",
            &[("Authorization", "Bearer k")],
            b"{}",
            times(),
            max,
        )
        .await?;
        let mut all = Vec::new();
        while let Some(c) = r.chunk().await? {
            all.extend(c);
        }
        Ok(all)
    }

    #[tokio::test]
    async fn a_chunked_body_split_anywhere_is_read_whole() {
        let whole = b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5;x=y\r\nhello\r\n1\r\n \r\n5\r\nworld\r\n0\r\n\r\n".to_vec();
        // One byte at a time: every boundary falls somewhere.
        let pieces = whole.iter().map(|b| vec![*b]).collect();
        let url = serve(pieces, Duration::from_millis(0)).await;
        assert_eq!(body_of(&url, 100).await.unwrap(), b"hello world");
    }

    #[tokio::test]
    async fn bodies_are_bounded_and_broken_ones_end_in_an_error() {
        let url = serve(
            vec![b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n0123456789".to_vec()],
            Duration::ZERO,
        )
        .await;
        assert_eq!(
            body_of(&url, 5).await,
            Err(Error::Broken("a body longer than allowed"))
        );
        // Shorter than it said.
        let url = serve(
            vec![b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n01234".to_vec()],
            Duration::ZERO,
        )
        .await;
        assert_eq!(body_of(&url, 100).await, Err(Error::Cut));
        // A chunk size that is no number, and one far too large a line.
        let url = serve(
            vec![b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n".to_vec()],
            Duration::ZERO,
        )
        .await;
        assert!(matches!(body_of(&url, 100).await, Err(Error::Broken(_))));
        let mut long = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
        long.extend(std::iter::repeat_n(b'0', 4000));
        let url = serve(vec![long], Duration::ZERO).await;
        assert!(matches!(body_of(&url, 100).await, Err(Error::Broken(_))));
        // A chunk claiming more than a usize: refused, not wrapped.
        let url = serve(
            vec![
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffffffff\r\n"
                    .to_vec(),
            ],
            Duration::ZERO,
        )
        .await;
        assert!(matches!(body_of(&url, 100).await, Err(Error::Broken(_))));
        // A head that never ends.
        let url = serve(vec![vec![b'a'; MAX_HEAD + 10]], Duration::ZERO).await;
        assert!(matches!(
            body_of(&url, 100).await,
            Err(Error::Broken(_)) | Err(Error::Cut)
        ));
        // Silence after the head.
        let url = serve(
            vec![
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec(),
                b"1\r\na\r\n".to_vec(),
            ],
            Duration::from_secs(3),
        )
        .await;
        assert_eq!(body_of(&url, 100).await, Err(Error::Timeout));
        // Read to the end of the connection.
        let url = serve(
            vec![b"HTTP/1.1 200 OK\r\n\r\nall of it".to_vec()],
            Duration::ZERO,
        )
        .await;
        assert_eq!(body_of(&url, 100).await.unwrap(), b"all of it");
    }

    #[tokio::test]
    async fn nobody_there_is_an_error() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let url = Url::parse(&format!("http://{addr}")).unwrap();
        assert!(matches!(body_of(&url, 10).await, Err(Error::Connect(_))));
    }
}
