//! Connection limits for the HTTP(S) port.
//!
//! Anyone on the internet can open TCP connections to the server, so before
//! any request is read we cap how many connections exist in total and per
//! client address, and how long a TLS handshake may take. Without this a
//! single machine can hold every file descriptor the process has.

use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::net::{IpAddr, Ipv6Addr};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use axum_server::accept::Accept;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::{Instant, Sleep};

/// Time allowed for whatever the inner acceptor does (the TLS handshake).
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// A connection that was just accepted has this long to send something.
/// Until then it is nobody's and holds one of its address's places.
const FIRST_BYTE: Duration = Duration::from_secs(10);

/// A connection the client sends nothing on for this long is closed. Live
/// WebSockets answer a ping every 25 seconds, so only dead or parked
/// connections ever reach it.
const IDLE_TIMEOUT: Duration = Duration::from_secs(60);

/// How an HTTP/2 connection starts (`PRI * HTTP/2.0…`). HTTP/1.1 has no
/// method `PRI`, so these four bytes at the start are HTTP/2 and nothing
/// else. The server speaks HTTP/1.1 only, and the builder's own switch for
/// that does not hold where upgrades (the WebSocket) are served: a
/// connection that starts like this is closed here instead.
const HTTP2_START: &[u8; 4] = b"PRI ";
/// [`Guarded::start`] once the connection is known not to be HTTP/2.
const NOT_HTTP2: u8 = u8::MAX;

pub struct Limits {
    total: Arc<Semaphore>,
    /// `None`: no per-address limit (behind a reverse proxy every
    /// connection comes from the proxy's address).
    per_ip: Option<u32>,
    by_ip: Mutex<HashMap<IpAddr, u32>>,
    /// How often one address may connect, if that is limited.
    arrivals: Option<Mutex<Arrivals>>,
}

/// Whose connections are counted together: an IPv4 address, or the /64
/// network of an IPv6 address. A /64 is what one subscriber is given, and
/// whoever has one has more addresses in it than could ever be counted.
pub fn group(ip: IpAddr) -> IpAddr {
    // An IPv4 address written as IPv6 is that IPv4 address.
    match ip.to_canonical() {
        IpAddr::V6(v6) => {
            let s = v6.segments();
            IpAddr::V6(Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
        }
        v4 => v4,
    }
}

/// New connections per address over time: opening and dropping them in a
/// loop costs the server a handshake each, however few are open at once.
struct Arrivals {
    per_minute: f64,
    /// What each address has left and when that was counted. An address
    /// that has everything left is not kept.
    left: HashMap<IpAddr, (f64, std::time::Instant)>,
    swept: std::time::Instant,
}

impl Arrivals {
    fn new(per_minute: u32, now: std::time::Instant) -> Self {
        Self {
            per_minute: f64::from(per_minute),
            left: HashMap::new(),
            swept: now,
        }
    }

    fn refilled(&self, (left, at): (f64, std::time::Instant), now: std::time::Instant) -> f64 {
        let since = now.saturating_duration_since(at).as_secs_f64();
        (left + since * self.per_minute / 60.0).min(self.per_minute)
    }

    /// Whether `from` may connect once more now; counts it if so.
    fn allow(&mut self, from: IpAddr, now: std::time::Instant) -> bool {
        // Forget whoever has everything left again, so that the map holds
        // the addresses of the last minute and not of all time.
        if now.saturating_duration_since(self.swept) >= Duration::from_secs(10) {
            self.swept = now;
            let entries = std::mem::take(&mut self.left);
            self.left = entries
                .into_iter()
                .filter(|(_, entry)| self.refilled(*entry, now) < self.per_minute)
                .collect();
        }
        let entry = self.left.get(&from).copied();
        let left = entry.map_or(self.per_minute, |entry| self.refilled(entry, now));
        if left < 1.0 {
            return false;
        }
        self.left.insert(from, (left - 1.0, now));
        true
    }
}

/// Requests over HTTP one address may make: this many at once, and as
/// many again over each minute. A page that loads asks for a picture of
/// every member it shows, and a file goes up in pieces, so it is a great
/// many; it is still an end, where one connection that is kept open could
/// otherwise ask without one, each time for a read of the database.
pub const HTTP_PER_MINUTE: u32 = 1200;

/// What addresses have asked for over HTTP lately, see [`HTTP_PER_MINUTE`].
pub struct Requests(Mutex<Arrivals>);

impl Requests {
    pub fn new(per_minute: u32) -> Self {
        Self(Mutex::new(Arrivals::new(
            per_minute,
            std::time::Instant::now(),
        )))
    }

    /// Whether `from` may ask once more now; counts it if so.
    pub fn allow(&self, from: IpAddr) -> bool {
        let mut requests = self.0.lock().unwrap_or_else(|e| e.into_inner());
        requests.allow(group(from), std::time::Instant::now())
    }
}

impl Limits {
    /// `per_minute`: new connections one address may open in a minute.
    pub fn new(total: usize, per_ip: Option<u32>, per_minute: Option<u32>) -> Arc<Self> {
        Arc::new(Self {
            total: Arc::new(Semaphore::new(total.min(Semaphore::MAX_PERMITS))),
            per_ip,
            by_ip: Mutex::new(HashMap::new()),
            arrivals: per_minute.map(|n| Mutex::new(Arrivals::new(n, std::time::Instant::now()))),
        })
    }

    pub fn admit(self: &Arc<Self>, ip: IpAddr) -> Option<Admission> {
        let ip = group(ip);
        if let Some(arrivals) = &self.arrivals {
            let mut arrivals = arrivals.lock().unwrap_or_else(|e| e.into_inner());
            if !arrivals.allow(ip, std::time::Instant::now()) {
                return None;
            }
        }
        let permit = self.total.clone().try_acquire_owned().ok()?;
        let mut by_ip = self.by_ip.lock().unwrap_or_else(|e| e.into_inner());
        let count = by_ip.entry(ip).or_insert(0);
        if self.per_ip.is_some_and(|max| *count >= max) {
            return None;
        }
        *count += 1;
        Some(Admission {
            limits: self.clone(),
            ip,
            _permit: permit,
        })
    }
}

/// Held for as long as a connection lives; frees its slots when dropped.
pub struct Admission {
    limits: Arc<Limits>,
    ip: IpAddr,
    _permit: OwnedSemaphorePermit,
}

impl Drop for Admission {
    fn drop(&mut self) {
        let mut by_ip = self.limits.by_ip.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(count) = by_ip.get_mut(&self.ip) {
            *count -= 1;
            if *count == 0 {
                by_ip.remove(&self.ip);
            }
        }
    }
}

/// Wraps another acceptor (plain, TLS or ACME) with the limits.
#[derive(Clone)]
pub struct Limited<A> {
    inner: A,
    limits: Arc<Limits>,
}

impl<A> Limited<A> {
    pub fn new(inner: A, limits: Arc<Limits>) -> Self {
        Self { inner, limits }
    }
}

impl<A, S> Accept<TcpStream, S> for Limited<A>
where
    A: Accept<TcpStream, S>,
    A::Future: Send + 'static,
    A::Stream: Unpin,
{
    type Stream = Guarded<A::Stream>;
    type Service = A::Service;
    type Future = Pin<Box<dyn Future<Output = io::Result<(Self::Stream, Self::Service)>> + Send>>;

    fn accept(&self, stream: TcpStream, service: S) -> Self::Future {
        let admission = stream
            .peer_addr()
            .ok()
            .and_then(|addr| self.limits.admit(addr.ip().to_canonical()));
        // Small frames go out when they are written. Left to gather, an
        // answer waits tens of milliseconds for the client to acknowledge
        // the one before, which is the whole delay of joining a call.
        let _ = stream.set_nodelay(true);
        // Not admitted: the stream is dropped right here, closing the socket.
        let accepting = admission.map(|admission| (admission, self.inner.accept(stream, service)));
        Box::pin(async move {
            let Some((admission, accepting)) = accepting else {
                return Err(io::Error::other("connection limit reached"));
            };
            let (stream, service) = tokio::time::timeout(HANDSHAKE_TIMEOUT, accepting)
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "handshake timed out"))??;
            Ok((
                Guarded {
                    inner: stream,
                    idle: Box::pin(tokio::time::sleep(FIRST_BYTE)),
                    start: 0,
                    _admission: admission,
                },
                service,
            ))
        })
    }
}

/// A connection that gives its slots back when it is closed, and that is
/// closed when the client goes silent.
pub struct Guarded<T> {
    inner: T,
    idle: Pin<Box<Sleep>>,
    /// How many bytes of [`HTTP2_START`] the connection began with so far.
    start: u8,
    _admission: Admission,
}

impl<T: AsyncRead + Unpin> AsyncRead for Guarded<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = &mut *self;
        let before = buf.filled().len();
        match Pin::new(&mut this.inner).poll_read(cx, buf) {
            Poll::Ready(Ok(())) => {
                if buf.filled().len() > before {
                    this.idle.as_mut().reset(Instant::now() + IDLE_TIMEOUT);
                }
                for &byte in &buf.filled()[before..] {
                    let Some(&expected) = HTTP2_START.get(usize::from(this.start)) else {
                        break;
                    };
                    if byte != expected {
                        this.start = NOT_HTTP2;
                        break;
                    }
                    this.start += 1;
                    if usize::from(this.start) == HTTP2_START.len() {
                        return Poll::Ready(Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "HTTP/2 is not served",
                        )));
                    }
                }
                Poll::Ready(Ok(()))
            }
            Poll::Ready(Err(e)) => Poll::Ready(Err(e)),
            Poll::Pending => match this.idle.as_mut().poll(cx) {
                Poll::Ready(()) => Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "connection idle",
                ))),
                Poll::Pending => Poll::Pending,
            },
        }
    }
}

impl<T> Guarded<T> {
    /// After a write: progress is not idleness. No progress is watched by
    /// the same clock as reading, because a connection in the middle of a
    /// response may not be read from at all: a client that asks for a file
    /// and then takes none of it would otherwise hold its place for good.
    fn wrote(
        &mut self,
        wrote: Poll<io::Result<usize>>,
        cx: &mut Context<'_>,
    ) -> Poll<io::Result<usize>> {
        match wrote {
            Poll::Ready(Ok(n)) if n > 0 => {
                self.idle.as_mut().reset(Instant::now() + IDLE_TIMEOUT);
                Poll::Ready(Ok(n))
            }
            Poll::Pending => match self.idle.as_mut().poll(cx) {
                Poll::Ready(()) => Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "connection takes nothing",
                ))),
                Poll::Pending => Poll::Pending,
            },
            other => other,
        }
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for Guarded<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        // A client that takes what we send is not idle, so a long download
        // is not cut; one that takes nothing still is.
        let this = &mut *self;
        let wrote = Pin::new(&mut this.inner).poll_write(cx, buf);
        this.wrote(wrote, cx)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let this = &mut *self;
        let wrote = Pin::new(&mut this.inner).poll_write_vectored(cx, bufs);
        this.wrote(wrote, cx)
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};

    async fn guarded(stream: tokio::io::DuplexStream) -> Guarded<tokio::io::DuplexStream> {
        let limits = Limits::new(1, None, None);
        Guarded {
            inner: stream,
            idle: Box::pin(tokio::time::sleep(IDLE_TIMEOUT)),
            start: 0,
            _admission: limits.admit("10.0.0.1".parse().unwrap()).unwrap(),
        }
    }

    // fix-01: HTTP/1.1 only
    #[tokio::test]
    async fn a_connection_that_starts_as_http2_is_closed() {
        // In pieces, as a network may deliver it.
        let (ours, mut theirs) = duplex(256);
        let mut conn = guarded(ours).await;
        theirs.write_all(b"PR").await.unwrap();
        let mut buf = [0; 64];
        assert_eq!(conn.read(&mut buf).await.unwrap(), 2);
        theirs
            .write_all(b"I * HTTP/2.0\r\n\r\nSM\r\n\r\n")
            .await
            .unwrap();
        let err = conn.read(&mut buf).await.unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);

        // HTTP/1.1 goes through, whatever comes later in it.
        let (ours, mut theirs) = duplex(256);
        let mut conn = guarded(ours).await;
        let request = b"PUT /PRI HTTP/1.1\r\n\r\nPRI * HTTP/2.0";
        theirs.write_all(request).await.unwrap();
        let mut got = vec![0; request.len()];
        conn.read_exact(&mut got).await.unwrap();
        assert_eq!(&got, request);
    }

    #[tokio::test(start_paused = true)]
    async fn a_connection_that_only_writes_is_not_idle() {
        let (ours, mut theirs) = duplex(64);
        let mut conn = guarded(ours).await;
        // Writes for three times the timeout while the peer sends nothing
        // but keeps reading; then the read side still waits.
        // hyper flushes with vectored writes, so those must count too.
        for _ in 0..6 {
            tokio::time::sleep(IDLE_TIMEOUT / 2).await;
            let n = conn.write_vectored(&[io::IoSlice::new(b"data")]).await;
            assert_eq!(n.unwrap(), 4);
            theirs.read_exact(&mut [0; 4]).await.unwrap();
        }
        assert_still_open(&mut conn).await;
        for _ in 0..6 {
            tokio::time::sleep(IDLE_TIMEOUT / 2).await;
            conn.write_all(b"data").await.unwrap();
            theirs.read_exact(&mut [0; 4]).await.unwrap();
        }
        assert_still_open(&mut conn).await;
    }

    async fn assert_still_open(conn: &mut Guarded<tokio::io::DuplexStream>) {
        let read = tokio::time::timeout(Duration::from_secs(1), conn.read(&mut [0])).await;
        assert!(read.is_err(), "closed: {read:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_connection_that_takes_nothing_is_closed() {
        // The peer never reads: the pipe of 64 bytes fills, and the write
        // that then waits is given up after the timeout, read from or not.
        let (ours, _theirs) = duplex(64);
        let mut conn = guarded(ours).await;
        conn.write_all(&[0; 64]).await.unwrap();
        let err = conn.write_all(&[0; 64]).await.unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_connection_is_closed() {
        let (ours, _theirs) = duplex(64);
        let mut conn = guarded(ours).await;
        let mut byte = [0];
        let err = conn.read(&mut byte).await.unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn slots_are_limited_and_returned() {
        let limits = Limits::new(3, Some(2), None);
        let a: IpAddr = "10.0.0.1".parse().unwrap();
        let b: IpAddr = "10.0.0.2".parse().unwrap();

        let first = limits.admit(a).unwrap();
        let _second = limits.admit(a).unwrap();
        assert!(limits.admit(a).is_none(), "per-address limit");
        let _third = limits.admit(b).unwrap();
        assert!(limits.admit(b).is_none(), "total limit");

        drop(first);
        assert!(limits.admit(a).is_some(), "slot is returned on close");
    }

    #[test]
    fn an_address_connects_only_so_often() {
        let start = std::time::Instant::now();
        let mut arrivals = Arrivals::new(60, start);
        let a: IpAddr = "10.0.0.1".parse().unwrap();
        let b: IpAddr = "10.0.0.2".parse().unwrap();
        // Sixty at once, then one a second; another address has its own.
        for _ in 0..60 {
            assert!(arrivals.allow(a, start));
        }
        assert!(!arrivals.allow(a, start));
        assert!(arrivals.allow(b, start));
        assert!(!arrivals.allow(a, start + Duration::from_millis(900)));
        assert!(arrivals.allow(a, start + Duration::from_millis(1100)));
        assert!(!arrivals.allow(a, start + Duration::from_millis(1200)));
        // Who has everything left again is forgotten.
        assert!(arrivals.allow(b, start + Duration::from_secs(120)));
        assert_eq!(arrivals.left.len(), 1);
        for _ in 0..59 {
            assert!(arrivals.allow(a, start + Duration::from_secs(120)));
        }
        assert!(arrivals.allow(a, start + Duration::from_secs(120)));
        assert!(!arrivals.allow(a, start + Duration::from_secs(120)));
    }

    #[test]
    fn an_ipv6_network_counts_as_one_address() {
        let limits = Limits::new(100, Some(2), Some(3));
        let v6 = |s: &str| s.parse::<IpAddr>().unwrap();
        // IPv4 is itself, however it is written.
        assert_eq!(group(v6("::ffff:10.1.2.3")), v6("10.1.2.3"));
        assert_ne!(group(v6("::ffff:10.1.2.3")), group(v6("::ffff:10.1.2.4")));
        let first = limits.admit(v6("2001:db8:1:2::1")).unwrap();
        let _second = limits
            .admit(v6("2001:db8:1:2:ffff:ffff:ffff:ffff"))
            .unwrap();
        assert!(limits.admit(v6("2001:db8:1:2::3")).is_none(), "two at once");
        let _other = limits.admit(v6("2001:db8:1:3::1")).unwrap();
        // The third arrival was counted; a fourth within the minute is not
        // let in although a slot is free again.
        drop(first);
        assert!(
            limits.admit(v6("2001:db8:1:2::4")).is_none(),
            "three a minute"
        );
    }

    #[test]
    fn per_address_limit_can_be_off() {
        let limits = Limits::new(100, None, None);
        let a: IpAddr = "10.0.0.1".parse().unwrap();
        let held: Vec<_> = (0..50).map(|_| limits.admit(a).unwrap()).collect();
        assert_eq!(held.len(), 50);
    }
}
