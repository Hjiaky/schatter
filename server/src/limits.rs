//! Connection limits for the HTTP(S) port.
//!
//! Anyone on the internet can open TCP connections to the server, so before
//! any request is read we cap how many connections exist in total and per
//! client address, and how long a TLS handshake may take. Without this a
//! single machine can hold every file descriptor the process has.

use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::net::IpAddr;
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

/// A connection the client sends nothing on for this long is closed. Live
/// WebSockets answer a ping every 25 seconds, so only dead or parked
/// connections ever reach it.
const IDLE_TIMEOUT: Duration = Duration::from_secs(60);

pub struct Limits {
    total: Arc<Semaphore>,
    /// `None`: no per-address limit (behind a reverse proxy every
    /// connection comes from the proxy's address).
    per_ip: Option<u32>,
    by_ip: Mutex<HashMap<IpAddr, u32>>,
}

impl Limits {
    pub fn new(total: usize, per_ip: Option<u32>) -> Arc<Self> {
        Arc::new(Self {
            total: Arc::new(Semaphore::new(total)),
            per_ip,
            by_ip: Mutex::new(HashMap::new()),
        })
    }

    pub fn admit(self: &Arc<Self>, ip: IpAddr) -> Option<Admission> {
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
                    idle: Box::pin(tokio::time::sleep(IDLE_TIMEOUT)),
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
        if matches!(wrote, Poll::Ready(Ok(n)) if n > 0) {
            this.idle.as_mut().reset(Instant::now() + IDLE_TIMEOUT);
        }
        wrote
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
        if matches!(wrote, Poll::Ready(Ok(n)) if n > 0) {
            this.idle.as_mut().reset(Instant::now() + IDLE_TIMEOUT);
        }
        wrote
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
        let limits = Limits::new(1, None);
        Guarded {
            inner: stream,
            idle: Box::pin(tokio::time::sleep(IDLE_TIMEOUT)),
            _admission: limits.admit("10.0.0.1".parse().unwrap()).unwrap(),
        }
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
    async fn a_silent_connection_is_closed() {
        let (ours, _theirs) = duplex(64);
        let mut conn = guarded(ours).await;
        let mut byte = [0];
        let err = conn.read(&mut byte).await.unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn slots_are_limited_and_returned() {
        let limits = Limits::new(3, Some(2));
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
    fn per_address_limit_can_be_off() {
        let limits = Limits::new(100, None);
        let a: IpAddr = "10.0.0.1".parse().unwrap();
        let held: Vec<_> = (0..50).map(|_| limits.admit(a).unwrap()).collect();
        assert_eq!(held.len(), 50);
    }
}
