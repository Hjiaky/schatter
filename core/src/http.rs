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
    /// `Content-Range: bytes first-last/total`, when it says that in that
    /// form; anything else there is `None`.
    pub content_range: Option<(u64, u64, u64)>,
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
    request(address, "GET", path, None, None, limits).await
}

/// A piece of a file the server sends in pieces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub data: Vec<u8>,
    /// How large the whole file is, as the server says.
    pub total: u64,
    /// The `Content-Type`, as in [`Response`].
    pub content_type: Option<String>,
}

/// `GET` the `len` bytes of a path from byte `from` on (`Range: bytes=…`),
/// for a file too large to take in one answer. `Ok(Err(status))` when the
/// server answers with something else than a piece (`404`, `416`, …).
///
/// A piece is taken only when it is what was asked for: `206` with a
/// `Content-Range` that starts at `from`, ends no later than asked, within
/// a total it names, and a body exactly that long; shorter than `len` only
/// where it ends the file. A whole file (`200`) is taken only for a piece
/// from 0 that it fits in. Anything else is a broken answer: a server that
/// sends other bytes than asked for could make a file of pieces that do not
/// fit together.
pub async fn get_range(
    address: &str,
    path: &str,
    from: u64,
    len: usize,
    limits: &Limits,
) -> Result<std::result::Result<Piece, u16>> {
    if len == 0 {
        return Err(Error::Invalid("an empty range"));
    }
    let last = from
        .checked_add(len as u64 - 1)
        .ok_or(Error::Invalid("a range past the end of numbers"))?;
    let limits = Limits {
        max_body: len,
        ..limits.clone()
    };
    let answer = request(address, "GET", path, None, Some((from, last)), &limits).await?;
    piece(answer, from, len)
}

/// Whether `answer` is the piece `from`, `len` long, that was asked for.
fn piece(answer: Response, from: u64, len: usize) -> Result<std::result::Result<Piece, u16>> {
    let broken = |why: &str| Err(Error::Protocol(why.to_owned()));
    match answer.status {
        206 => {
            let Some((first, last, total)) = answer.content_range else {
                return broken("a piece that does not say which");
            };
            let got = answer.body.len() as u64;
            let asked_last = from.saturating_add(len as u64 - 1);
            if first != from
                || last < first
                || last > asked_last
                || last >= total
                || last - first + 1 != got
                || (last != asked_last && last + 1 != total)
            {
                return broken("a piece that is not the one asked for");
            }
            Ok(Ok(Piece {
                data: answer.body,
                total,
                content_type: answer.content_type,
            }))
        }
        200 if from == 0 => {
            let total = answer.body.len() as u64;
            Ok(Ok(Piece {
                data: answer.body,
                total,
                content_type: answer.content_type,
            }))
        }
        200 => broken("a whole file where a piece was asked for"),
        status => Ok(Err(status)),
    }
}

/// `PUT` a body to a path of the server at `address`.
pub async fn put(
    address: &str,
    path: &str,
    content_type: &str,
    body: &[u8],
    limits: &Limits,
) -> Result<Response> {
    request(
        address,
        "PUT",
        path,
        Some((content_type, body)),
        None,
        limits,
    )
    .await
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
    range: Option<(u64, u64)>,
    limits: &Limits,
) -> Result<Response> {
    let address = Address::parse(address)?;
    check_path(path)?;
    if let Some((content_type, _)) = body
        && (content_type.is_empty() || !content_type.bytes().all(|b| (0x20..0x7f).contains(&b)))
    {
        return Err(Error::Invalid("not a content type"));
    }
    let go = async {
        let net = |e: std::io::Error| Error::Network(brief(&e.to_string(), 200));
        let tcp = TcpStream::connect((address.host.as_str(), address.port))
            .await
            .map_err(net)?;
        let _ = tcp.set_nodelay(true);
        if address.tls {
            let tls = crate::tls::connect(tcp, &address.host, &limits.extra_roots).await?;
            exchange(tls, &address, method, path, body, range, limits.max_body).await
        } else {
            exchange(tcp, &address, method, path, body, range, limits.max_body).await
        }
    };
    tokio::time::timeout(limits.within, go)
        .await
        .map_err(|_| Error::Timeout("the request"))?
}

async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(
    mut io: S,
    address: &Address,
    method: &str,
    path: &str,
    body: Option<(&str, &[u8])>,
    range: Option<(u64, u64)>,
    max_body: usize,
) -> Result<Response> {
    let net = |e: std::io::Error| Error::Network(brief(&e.to_string(), 200));
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {}\r\nUser-Agent: schatter\r\nAccept-Encoding: identity\r\nConnection: close\r\n",
        address.host_header()
    );
    if let Some((first, last)) = range {
        head.push_str(&format!("Range: bytes={first}-{last}\r\n"));
    }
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
    read_response(&mut io, method == "HEAD", max_body).await
}

/// Reads one answer: its head, then as much body as it says it has.
async fn read_response<S: AsyncRead + Unpin>(
    io: &mut S,
    no_body: bool,
    max_body: usize,
) -> Result<Response> {
    let net = |e: std::io::Error| Error::Network(brief(&e.to_string(), 200));
    let protocol = |why: &str| Error::Protocol(why.to_owned());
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
            let n = io.read(&mut chunk).await.map_err(net)?;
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
    let mut content_range = None;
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
            "content-range" => {
                // Said twice, it says nothing.
                content_range = match content_range {
                    None => Some(range_of(value)),
                    Some(_) => Some(None),
                };
            }
            _ => {}
        }
    }
    if encoded && length.is_some() {
        return Err(protocol("a length and a transfer encoding"));
    }
    let mut rest = buf.split_off(end + 4);
    let too_large = || protocol("a body larger than was asked for");
    let body = if no_body || status == 204 || status == 304 {
        Vec::new()
    } else if chunked {
        read_chunked(io, rest, max_body).await?
    } else if let Some(length) = length {
        if length > max_body {
            return Err(too_large());
        }
        while rest.len() < length {
            let mut chunk = vec![0u8; (length - rest.len()).min(64 * 1024)];
            let n = io.read(&mut chunk).await.map_err(net)?;
            if n == 0 {
                return Err(protocol("a body shorter than it said"));
            }
            rest.extend_from_slice(&chunk[..n]);
        }
        rest.truncate(length);
        rest
    } else {
        // Until the connection ends, which it does after one answer.
        loop {
            if rest.len() > max_body {
                return Err(too_large());
            }
            let mut chunk = [0u8; 16 * 1024];
            let n = io.read(&mut chunk).await.map_err(net)?;
            if n == 0 {
                break rest;
            }
            rest.extend_from_slice(&chunk[..n]);
        }
    };
    Ok(Response {
        status,
        content_type,
        content_range: content_range.flatten(),
        body,
    })
}

/// `bytes first-last/total`, in plain digits, as numbers.
fn range_of(value: &str) -> Option<(u64, u64, u64)> {
    let rest = value.strip_prefix("bytes ")?;
    let (span, total) = rest.split_once('/')?;
    let (first, last) = span.split_once('-')?;
    let number = |s: &str| {
        (!s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse::<u64>().ok())
            .flatten()
    };
    Some((number(first)?, number(last)?, number(total)?))
}

async fn read_chunked<S: AsyncRead + Unpin>(
    io: &mut S,
    mut pending: Vec<u8>,
    max_body: usize,
) -> Result<Vec<u8>> {
    let net = |e: std::io::Error| Error::Network(brief(&e.to_string(), 200));
    let protocol = |why: &str| Error::Protocol(why.to_owned());
    let mut body = Vec::new();
    // Makes sure `pending` holds at least `n` bytes.
    async fn fill<S: AsyncRead + Unpin>(
        io: &mut S,
        pending: &mut Vec<u8>,
        n: usize,
    ) -> std::result::Result<bool, std::io::Error> {
        while pending.len() < n {
            let mut chunk = [0u8; 16 * 1024];
            let got = io.read(&mut chunk).await?;
            if got == 0 {
                return Ok(false);
            }
            pending.extend_from_slice(&chunk[..got]);
        }
        Ok(true)
    }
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
            if !fill(io, &mut pending, want).await.map_err(net)? {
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
            return Ok(body);
        }
        if body.len().saturating_add(size) > max_body {
            return Err(protocol("a body larger than was asked for"));
        }
        // The chunk and the line break after it. No number a server
        // names is added to without looking: a limit near the largest
        // number there is would let this one run over.
        let Some(with_end) = size.checked_add(2) else {
            return Err(protocol("a body larger than was asked for"));
        };
        if !fill(io, &mut pending, with_end).await.map_err(net)? {
            return Err(protocol("a body shorter than it said"));
        }
        body.extend_from_slice(&pending[..size]);
        if &pending[size..with_end] != b"\r\n" {
            return Err(protocol("a chunk that does not end"));
        }
        pending.drain(..with_end);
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

    fn ranged(status: u16, range: Option<(u64, u64, u64)>, body: &[u8]) -> Response {
        Response {
            status,
            content_type: None,
            content_range: range,
            body: body.to_vec(),
        }
    }

    #[test]
    fn a_piece_is_only_what_was_asked_for() {
        let ok = |r: Response, from, len| piece(r, from, len).unwrap().unwrap();
        assert_eq!(
            ok(ranged(206, Some((10, 13, 100)), b"abcd"), 10, 4).total,
            100
        );
        // The last piece of a file may be shorter.
        assert_eq!(
            ok(ranged(206, Some((98, 99, 100)), b"yz"), 98, 4).data,
            b"yz"
        );
        // A small file whole, for a piece from the start.
        assert_eq!(ok(ranged(200, None, b"abc"), 0, 4).total, 3);
        // Something else than a piece is a status, not an error.
        assert_eq!(piece(ranged(404, None, b""), 0, 4).unwrap(), Err(404));
        for (r, from) in [
            (ranged(206, None, b"abcd"), 10),
            (ranged(206, Some((11, 14, 100)), b"abcd"), 10),
            (ranged(206, Some((10, 14, 100)), b"abcde"), 10),
            (ranged(206, Some((10, 13, 100)), b"abc"), 10),
            (ranged(206, Some((10, 11, 100)), b"ab"), 10),
            (ranged(206, Some((10, 13, 13)), b"abcd"), 10),
            (ranged(206, Some((13, 10, 100)), b""), 13),
            (ranged(200, None, b"abcd"), 10),
        ] {
            assert!(piece(r.clone(), from, 4).is_err(), "{r:?}");
        }
        assert_eq!(range_of("bytes 0-9/10"), Some((0, 9, 10)));
        for bad in [
            "bytes 0-9/*",
            "bytes */10",
            "items 0-9/10",
            "bytes +1-9/10",
            "bytes 0-99999999999999999999999/1",
        ] {
            assert_eq!(range_of(bad), None, "{bad}");
        }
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
