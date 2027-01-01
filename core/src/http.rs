//! Plain HTTP/1.1 to a server, for what does not travel on the WebSocket:
//! pictures of members, files and their thumbnails, sounds, and the pieces
//! of an upload. One request per connection, no redirects followed, no
//! cookies.
//!
//! A server is held to what it is asked for: the head of an answer is at
//! most 16 kB, its body at most what the caller allows, and the whole of it
//! arrives within the time the caller gives or not at all.

use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::address::Address;
use crate::error::{Error, Result, brief};

/// The longest head of an answer read: status line and headers.
const MAX_HEAD: usize = 16 * 1024;
/// Interim answers (`100 Continue` and the like) skipped before the one
/// that counts.
const MAX_INTERIM: usize = 4;
/// The longest line of a chunked body's sizes.
const MAX_CHUNK_LINE: usize = 1024;

/// What a server answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    /// The `Content-Type`, without parameters, lowercase.
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// How a request may go.
#[derive(Debug, Clone)]
pub struct Limits {
    /// The largest body taken.
    pub max_body: usize,
    /// For all of it: connecting, sending, the whole answer.
    pub within: Duration,
    /// Certificates to trust besides the usual authorities (DER).
    pub extra_roots: Vec<Vec<u8>>,
}

impl Limits {
    pub fn new(max_body: usize, within: Duration) -> Self {
        Self {
            max_body,
            within,
            extra_roots: Vec::new(),
        }
    }
}

/// `GET` a path of the server at `address`.
pub async fn get(address: &str, path: &str, limits: &Limits) -> Result<Response> {
    request(address, "GET", path, None, limits).await
}

/// `PUT` a body to a path of the server at `address`.
pub async fn put(
    address: &str,
    path: &str,
    content_type: &str,
    body: &[u8],
    limits: &Limits,
) -> Result<Response> {
    request(address, "PUT", path, Some((content_type, body)), limits).await
}

/// `GET` a path of the server at `address` and hand its body to `sink`
/// as it arrives, for what is too large to hold: nothing of it is kept
/// here. The body of an answer that is not a success (2xx) is not read;
/// its status is returned all the same. Besides `limits` (the whole body
/// at most `max_body`, all of it within `within`), the server may be
/// silent for at most `idle` at a time. An error from `sink` ends the
/// request with that error.
pub async fn get_to(
    address: &str,
    path: &str,
    limits: &Limits,
    idle: Duration,
    sink: &mut (dyn FnMut(&[u8]) -> Result<()> + Send),
) -> Result<u16> {
    let how = How {
        max_body: limits.max_body,
        idle: Some(idle),
        failure_body: false,
        keep: false,
    };
    let head = call(address, "GET", path, None, limits, how, sink).await?;
    Ok(head.status)
}

/// A piece of a path, with everything that is not plainly safe in a path
/// written as `%XX`.
pub fn encode(piece: &str) -> String {
    let mut out = String::with_capacity(piece.len());
    for b in piece.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// How an answer is read.
#[derive(Clone, Copy)]
struct How {
    max_body: usize,
    /// The longest silence between two reads; `None`: only the whole
    /// request's time counts.
    idle: Option<Duration>,
    /// Whether the body of an answer that is not a success is read.
    failure_body: bool,
    /// Whether the connection is used again after the answer.
    keep: bool,
}

/// Whether `path` may be asked for: absolute, printable ASCII, nothing
/// that ends the request line or names another host.
fn check_path(path: &str) -> Result<()> {
    let printable = path.bytes().all(|b| (0x21..0x7f).contains(&b));
    if !path.starts_with('/') || path.starts_with("//") || !printable || path.len() > 2048 {
        return Err(Error::Invalid("not a path"));
    }
    Ok(())
}

async fn request(
    address: &str,
    method: &str,
    path: &str,
    body: Option<(&str, &[u8])>,
    limits: &Limits,
) -> Result<Response> {
    let how = How {
        max_body: limits.max_body,
        idle: None,
        failure_body: true,
        keep: false,
    };
    let mut kept = Vec::new();
    let head = {
        let mut sink = |data: &[u8]| {
            kept.extend_from_slice(data);
            Ok(())
        };
        call(address, method, path, body, limits, how, &mut sink).await?
    };
    Ok(Response {
        status: head.status,
        content_type: head.content_type,
        body: kept,
    })
}

async fn call(
    address: &str,
    method: &str,
    path: &str,
    body: Option<(&str, &[u8])>,
    limits: &Limits,
    how: How,
    sink: &mut (dyn FnMut(&[u8]) -> Result<()> + Send),
) -> Result<Head> {
    let address = Address::parse(address)?;
    check_path(path)?;
    if let Some((content_type, _)) = body
        && (content_type.is_empty() || !content_type.bytes().all(|b| (0x20..0x7f).contains(&b)))
    {
        return Err(Error::Invalid("not a content type"));
    }
    let go = async {
        let net = |e: std::io::Error| Error::Network(brief(&e.to_string(), 200));
        let mut tcp = TcpStream::connect((address.host.as_str(), address.port))
            .await
            .map_err(net)?;
        let _ = tcp.set_nodelay(true);
        if address.tls {
            let known = crate::tls::Trust::known(&address);
            let (mut tls, _) =
                crate::tls::connect(tcp, &address, &limits.extra_roots, &known).await?;
            exchange(&mut tls, &address, method, path, body, how, sink).await
        } else {
            exchange(&mut tcp, &address, method, path, body, how, sink).await
        }
    };
    tokio::time::timeout(limits.within, go)
        .await
        .map_err(|_| Error::Timeout("the request"))?
}

/// `GET` a path over a connection that goes on to be used: the first thing
/// asked on it. The answer is at most `max_body` long.
pub(crate) async fn ask<S: AsyncRead + AsyncWrite + Unpin>(
    io: &mut S,
    address: &Address,
    path: &str,
    max_body: usize,
) -> Result<Response> {
    let how = How {
        max_body,
        idle: None,
        failure_body: true,
        keep: true,
    };
    let mut body = Vec::new();
    let mut sink = |data: &[u8]| {
        body.extend_from_slice(data);
        Ok(())
    };
    let head = exchange(io, address, "GET", path, None, how, &mut sink).await?;
    Ok(Response {
        status: head.status,
        content_type: head.content_type,
        body,
    })
}

async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(
    io: &mut S,
    address: &Address,
    method: &str,
    path: &str,
    body: Option<(&str, &[u8])>,
    how: How,
    sink: &mut (dyn FnMut(&[u8]) -> Result<()> + Send),
) -> Result<Head> {
    let net = |e: std::io::Error| Error::Network(brief(&e.to_string(), 200));
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {}\r\nUser-Agent: schatter\r\nAccept-Encoding: identity\r\nConnection: {}\r\n",
        address.host_header(),
        if how.keep { "keep-alive" } else { "close" }
    );
    if let Some((content_type, data)) = body {
        head.push_str(&format!(
            "Content-Type: {content_type}\r\nContent-Length: {}\r\n",
            data.len()
        ));
    }
    head.push_str("\r\n");
    io.write_all(head.as_bytes()).await.map_err(net)?;
    if let Some((_, data)) = body {
        io.write_all(data).await.map_err(net)?;
    }
    io.flush().await.map_err(net)?;
    read_answer(io, method == "HEAD", how, sink).await
}

/// The head of an answer, as far as it matters here.
struct Head {
    status: u16,
    /// The `Content-Type`, without parameters, lowercase.
    content_type: Option<String>,
}

/// One read, which waits no longer than `idle` where that is given.
async fn read_some<S: AsyncRead + Unpin>(
    io: &mut S,
    buf: &mut [u8],
    idle: Option<Duration>,
) -> Result<usize> {
    let net = |e: std::io::Error| Error::Network(brief(&e.to_string(), 200));
    match idle {
        None => io.read(buf).await.map_err(net),
        Some(idle) => tokio::time::timeout(idle, io.read(buf))
            .await
            .map_err(|_| Error::Timeout("a server that went silent"))?
            .map_err(net),
    }
}

/// Reads one answer into memory: its head, then as much body as it says
/// it has, at most `max_body`.
#[cfg(test)]
async fn read_response<S: AsyncRead + Unpin>(
    io: &mut S,
    no_body: bool,
    max_body: usize,
) -> Result<Response> {
    let how = How {
        max_body,
        idle: None,
        failure_body: true,
        keep: false,
    };
    let mut kept = Vec::new();
    let head = {
        let mut sink = |data: &[u8]| {
            kept.extend_from_slice(data);
            Ok(())
        };
        read_answer(io, no_body, how, &mut sink).await?
    };
    Ok(Response {
        status: head.status,
        content_type: head.content_type,
        body: kept,
    })
}

/// Reads one answer: its head, then as much body as it says it has,
/// handed to `sink` as it arrives.
async fn read_answer<S: AsyncRead + Unpin>(
    io: &mut S,
    no_body: bool,
    how: How,
    sink: &mut (dyn FnMut(&[u8]) -> Result<()> + Send),
) -> Result<Head> {
    let protocol = |why: &str| Error::Protocol(why.to_owned());
    let max_body = how.max_body;
    let mut buf = Vec::with_capacity(4096);
    let mut interim = 0;
    // An interim answer (1xx) is not the answer: the one that counts
    // follows it.
    let (end, status, lines) = loop {
        let end = loop {
            if let Some(at) = find(&buf, b"\r\n\r\n") {
                break at;
            }
            if buf.len() > MAX_HEAD {
                return Err(protocol("an answer's head that does not end"));
            }
            let mut chunk = [0u8; 4096];
            let n = read_some(io, &mut chunk, how.idle).await?;
            if n == 0 {
                return Err(protocol("an answer that ends in its head"));
            }
            buf.extend_from_slice(&chunk[..n]);
        };
        let head = std::str::from_utf8(&buf[..end])
            .map_err(|_| protocol("an answer's head that is not text"))?;
        let mut lines = head.split("\r\n");
        let status_line = lines.next().unwrap_or("");
        let mut words = status_line.splitn(3, ' ');
        let version = words.next().unwrap_or("");
        let status = words
            .next()
            .filter(|s| s.len() == 3 && s.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|s| s.parse::<u16>().ok())
            .ok_or_else(|| protocol("an answer without a status"))?;
        if !version.starts_with("HTTP/1.") {
            return Err(protocol("an answer that is not HTTP/1"));
        }
        if !(100..200).contains(&status) {
            let lines: Vec<String> = lines.map(str::to_owned).collect();
            break (end, status, lines);
        }
        interim += 1;
        if interim > MAX_INTERIM {
            return Err(protocol("an answer that never comes"));
        }
        buf.drain(..end + 4);
    };
    let mut length: Option<usize> = None;
    let mut chunked = false;
    let mut encoded = false;
    let mut content_type = None;
    for line in &lines {
        let Some((name, value)) = line.split_once(':') else {
            return Err(protocol("a header that is not one"));
        };
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "content-length" => {
                let n = value
                    .parse::<usize>()
                    .map_err(|_| protocol("a length that is not a number"))?;
                if length.is_some_and(|l| l != n) {
                    return Err(protocol("two lengths"));
                }
                length = Some(n);
            }
            "transfer-encoding" => {
                // Said twice, or with a length too, two readers could read
                // two different bodies: what is said is said once.
                if encoded {
                    return Err(protocol("two transfer encodings"));
                }
                encoded = true;
                chunked = value
                    .to_ascii_lowercase()
                    .split(',')
                    .any(|v| v.trim() == "chunked");
            }
            "content-type" => {
                let base = value
                    .split(';')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                content_type = Some(brief(&base, 128));
            }
            _ => {}
        }
    }
    if encoded && length.is_some() {
        return Err(protocol("a length and a transfer encoding"));
    }
    let head = Head {
        status,
        content_type,
    };
    let success = (200..300).contains(&status);
    if no_body || status == 204 || status == 304 || (!success && !how.failure_body) {
        return Ok(head);
    }
    let rest = buf.split_off(end + 4);
    let too_large = || protocol("a body larger than was asked for");
    if chunked {
        read_chunked(io, rest, how, sink).await?;
    } else if let Some(length) = length {
        if length > max_body {
            return Err(too_large());
        }
        let first = rest.len().min(length);
        sink(&rest[..first])?;
        let mut left = length - first;
        let mut chunk = vec![0u8; left.min(64 * 1024)];
        while left > 0 {
            let want = left.min(chunk.len());
            let n = read_some(io, &mut chunk[..want], how.idle).await?;
            if n == 0 {
                return Err(protocol("a body shorter than it said"));
            }
            sink(&chunk[..n])?;
            left -= n;
        }
    } else {
        // Until the connection ends, which it does after one answer.
        if rest.len() > max_body {
            return Err(too_large());
        }
        sink(&rest)?;
        let mut got = rest.len();
        let mut chunk = [0u8; 16 * 1024];
        loop {
            let n = read_some(io, &mut chunk, how.idle).await?;
            if n == 0 {
                break;
            }
            got += n;
            if got > max_body {
                return Err(too_large());
            }
            sink(&chunk[..n])?;
        }
    }
    Ok(head)
}

/// Makes sure `pending` holds at least `n` bytes; false if the answer
/// ended before.
async fn fill<S: AsyncRead + Unpin>(
    io: &mut S,
    pending: &mut Vec<u8>,
    n: usize,
    idle: Option<Duration>,
) -> Result<bool> {
    while pending.len() < n {
        let mut chunk = [0u8; 16 * 1024];
        let got = read_some(io, &mut chunk, idle).await?;
        if got == 0 {
            return Ok(false);
        }
        pending.extend_from_slice(&chunk[..got]);
    }
    Ok(true)
}

/// A chunked body, handed on piece by piece: a chunk is never held
/// whole, whatever size it names.
async fn read_chunked<S: AsyncRead + Unpin>(
    io: &mut S,
    mut pending: Vec<u8>,
    how: How,
    sink: &mut (dyn FnMut(&[u8]) -> Result<()> + Send),
) -> Result<()> {
    let protocol = |why: &str| Error::Protocol(why.to_owned());
    let mut got = 0usize;
    loop {
        // The size line.
        let line_end = loop {
            if let Some(at) = find(&pending, b"\r\n") {
                break at;
            }
            if pending.len() > MAX_CHUNK_LINE {
                return Err(protocol("a chunk size that does not end"));
            }
            let want = pending.len() + 1;
            if !fill(io, &mut pending, want, how.idle).await? {
                return Err(protocol("a body that ends in a chunk size"));
            }
        };
        let line = std::str::from_utf8(&pending[..line_end])
            .map_err(|_| protocol("a chunk size that is not text"))?;
        let hex = line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(hex, 16)
            .map_err(|_| protocol("a chunk size that is not a number"))?;
        pending.drain(..line_end + 2);
        if size == 0 {
            return Ok(());
        }
        // No number a server names is added to without looking: a limit
        // near the largest number there is would let this one run over.
        got = got
            .checked_add(size)
            .filter(|&g| g <= how.max_body)
            .ok_or_else(|| protocol("a body larger than was asked for"))?;
        // The chunk: what is here, then as it comes.
        let mut left = size;
        let first = pending.len().min(left);
        sink(&pending[..first])?;
        pending.drain(..first);
        left -= first;
        let mut chunk = [0u8; 16 * 1024];
        while left > 0 {
            let n = read_some(io, &mut chunk, how.idle).await?;
            if n == 0 {
                return Err(protocol("a body shorter than it said"));
            }
            let mine = n.min(left);
            sink(&chunk[..mine])?;
            // What came after the chunk is the next size line's.
            pending.extend_from_slice(&chunk[mine..n]);
            left -= mine;
        }
        // The line break after it.
        if !fill(io, &mut pending, 2, how.idle).await? {
            return Err(protocol("a body shorter than it said"));
        }
        if &pending[..2] != b"\r\n" {
            return Err(protocol("a chunk that does not end"));
        }
        pending.drain(..2);
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn answer(raw: &[u8], max: usize) -> Result<Response> {
        let mut io = raw;
        read_response(&mut io, false, max).await
    }

    #[tokio::test]
    async fn answers_are_read() {
        let r = answer(
            b"HTTP/1.1 200 OK\r\nContent-Type: image/png; x=y\r\nContent-Length: 3\r\n\r\nabcdef",
            10,
        )
        .await
        .unwrap();
        assert_eq!(
            (r.status, r.content_type.as_deref(), &r.body[..]),
            (200, Some("image/png"), &b"abc"[..])
        );
        let r = answer(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2;x\r\nde\r\n0\r\n\r\n", 10)
            .await
            .unwrap();
        assert_eq!(r.body, b"abcde");
        let r = answer(b"HTTP/1.0 404 Not Found\r\n\r\ngone", 10)
            .await
            .unwrap();
        assert_eq!((r.status, &r.body[..]), (404, &b"gone"[..]));
        let r = answer(b"HTTP/1.1 204 No Content\r\n\r\n", 10)
            .await
            .unwrap();
        assert!(r.body.is_empty() && r.ok());
    }

    #[tokio::test]
    async fn what_a_server_should_not_send_is_refused() {
        for raw in [
            &b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\nabc"[..],
            b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Length: x\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab",
            b"HTTP/1.1 OK\r\n\r\n",
            b"SSH-2.0 x\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nbad header\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffffffff\r\n",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n100\r\nabc",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabcXX0\r\n\r\n",
            b"HTTP/1.1 200 OK\r\n\r\n0123456789abcdef",
            b"HTTP/1.1 200",
        ] {
            assert!(
                answer(raw, 10).await.is_err(),
                "{}",
                String::from_utf8_lossy(raw)
            );
        }
        let endless = vec![b'a'; MAX_HEAD * 2];
        assert!(answer(&endless, 10).await.is_err());
    }

    // fix-06: headers said twice, interim answers
    #[tokio::test]
    async fn a_body_is_framed_one_way_only() {
        for raw in [
            &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nTransfer-Encoding: identity\r\n\r\n3\r\nabc\r\n0\r\n\r\n"[..],
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 3\r\n\r\n3\r\nabc\r\n0\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nTransfer-Encoding: chunked\r\n\r\nabc",
        ] {
            assert!(
                answer(raw, 100).await.is_err(),
                "{}",
                String::from_utf8_lossy(raw)
            );
        }
    }

    #[tokio::test]
    async fn an_interim_answer_is_not_the_answer() {
        let r = answer(
            b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 103 Early Hints\r\nLink: x\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabc",
            10,
        )
        .await
        .unwrap();
        assert_eq!((r.status, &r.body[..]), (200, &b"abc"[..]));
        // Only so many: a server that only ever continues does not answer.
        let mut endless = b"HTTP/1.1 100 Continue\r\n\r\n".repeat(MAX_INTERIM + 1);
        endless.extend_from_slice(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
        assert!(answer(&endless, 10).await.is_err());
        // An interim answer alone is no answer.
        assert!(answer(b"HTTP/1.1 100 Continue\r\n\r\n", 10).await.is_err());
    }

    #[test]
    fn paths_and_pieces() {
        assert_eq!(encode("a b/ü.png"), "a%20b%2F%C3%BC.png");
        assert!(check_path("/f/abc/x.png?k=1").is_ok());
        for bad in ["f/x", "//evil.org/x", "/a b", "/a\r\nHost: x", "/ü", ""] {
            assert!(check_path(bad).is_err(), "{bad:?}");
        }
    }
}
