//! Where a server is. A server is a key; an address is only a way to reach
//! it, given by a person, so it is read with care.

use std::net::SocketAddr;
use std::time::Duration;

use futures_util::stream::{FuturesUnordered, StreamExt as _};
use tokio::net::TcpStream;

use crate::error::{Error, Result, brief};

/// A server's address, taken apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub tls: bool,
    /// Host name or IP address, lowercase, an IPv6 address without brackets.
    pub host: String,
    pub port: u16,
    ipv6: bool,
}

/// Longest address read.
const MAX_LEN: usize = 300;
/// Longest host name: no longer one resolves.
const MAX_HOST: usize = 253;

/// What is said of an address without HTTPS that is not one's own.
const PLAIN_HTTP: &str = "without HTTPS only this computer or a network of your own is \
    connected to; use an address that starts with https://";

/// Whether `host`, as [`Address::host`] holds it, is this computer or a
/// network of one's own: localhost, 127.0.0.0/8 and ::1; the private ranges
/// 10/8, 172.16/12, 192.168/16 and fc00::/7; what one link gives itself
/// (169.254/16, fe80::/10); the range providers and overlay networks hand
/// out (100.64/10); a name without a dot, which only a network of one's own
/// can answer for; and a name under `.localhost`, `.local`, `.lan`,
/// `.internal`, `.home.arpa` or `.fritz.box`, which nobody outside can own.
/// Read from the whole name: `10.example.org` and `127.0.0.1.example.org`
/// are names like any other.
///
/// A browser brings `2130706433`, `0x7f.1` and `127.1` into the form
/// `127.0.0.1` before the web client asks this; nothing here does, and what
/// a resolver makes of them differs by system. So a name whose last part is
/// a number is one's own only as four decimal numbers without leading
/// zeros, and any other such name is nobody's.
pub fn private_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    let host = host.strip_suffix('.').unwrap_or(&host);
    let host = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    if let Ok(v6) = host.parse::<std::net::Ipv6Addr>() {
        let s = v6.segments();
        if v6.is_loopback() || s[0] & 0xfe00 == 0xfc00 || s[0] & 0xffc0 == 0xfe80 {
            return true;
        }
        // An IPv4 address written as IPv6.
        return s[..5] == [0; 5]
            && s[5] == 0xffff
            && private_quad((s[6] >> 8) as u8, (s[6] & 255) as u8);
    }
    if let Ok(v4) = host.parse::<std::net::Ipv4Addr>() {
        let [a, b, _, _] = v4.octets();
        return private_quad(a, b);
    }
    let last = host.rsplit('.').next().unwrap_or("");
    let hex = last
        .strip_prefix("0x")
        .is_some_and(|h| h.bytes().all(|b| b.is_ascii_hexdigit()));
    if host.is_empty() || hex || last.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    if !host.contains('.') {
        return true;
    }
    [
        ".localhost",
        ".local",
        ".lan",
        ".internal",
        ".home.arpa",
        ".fritz.box",
    ]
    .iter()
    .any(|end| host.ends_with(end) || host == &end[1..])
}

fn private_quad(a: u8, b: u8) -> bool {
    a == 127
        || a == 10
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 168)
        || (a == 169 && b == 254)
        || (a == 100 && (64..=127).contains(&b))
}

impl Address {
    /// Reads `https://host`, `http://host:port`, `wss://…` or `ws://…`; a
    /// path is ignored. Without a scheme it is `https`, or `http` for this
    /// computer or a network of one's own, where there is often no
    /// certificate to be had. Without HTTPS only those are connected to
    /// ([`private_host`]): anyone on the way to another could read and
    /// change what is said.
    pub fn parse(text: &str) -> Result<Self> {
        let address = Self::read(text)?;
        if !address.tls && !private_host(&address.host) {
            return Err(Error::Address(PLAIN_HTTP.into()));
        }
        Ok(address)
    }

    /// Whether `text` is an address that is refused only for being without
    /// HTTPS: the one refusal a person mends by typing `https://`.
    pub fn plain_http_refused(text: &str) -> bool {
        Self::read(text).is_ok_and(|a| !a.tls && !private_host(&a.host))
    }

    /// The address as written, whoever's it is.
    fn read(text: &str) -> Result<Self> {
        let text = text.trim();
        if text.len() > MAX_LEN {
            return Err(Error::Address("too long".into()));
        }
        let (scheme, rest) = match text.split_once("://") {
            Some((scheme, rest)) => (Some(scheme.to_ascii_lowercase()), rest),
            None => (None, text),
        };
        let chosen = match scheme.as_deref() {
            Some("https" | "wss") => Some(true),
            Some("http" | "ws") => Some(false),
            Some(scheme) => return Err(Error::Address(format!("scheme {scheme:?}"))),
            None => None,
        };
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        if authority.contains('@') {
            return Err(Error::Address("names a user".into()));
        }
        let (host, port, ipv6) = if let Some(inner) = authority.strip_prefix('[') {
            let (host, after) = inner
                .split_once(']')
                .ok_or_else(|| Error::Address("unclosed bracket".into()))?;
            let port = match after.strip_prefix(':') {
                Some(port) => Some(parse_port(port)?),
                None if after.is_empty() => None,
                None => return Err(Error::Address("text after the address".into())),
            };
            if host.parse::<std::net::Ipv6Addr>().is_err() {
                return Err(Error::Address("not an IPv6 address".into()));
            }
            (host, port, true)
        } else {
            match authority.rsplit_once(':') {
                Some((host, port)) => (host, Some(parse_port(port)?), false),
                None => (authority, None, false),
            }
        };
        let host = host.to_ascii_lowercase();
        let tls = chosen.unwrap_or_else(|| !private_host(&host));
        let port = port.unwrap_or(if tls { 443 } else { 80 });
        let plain = !host.is_empty()
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
        if !ipv6 && !plain {
            return Err(Error::Address("not a host name".into()));
        }
        if host.len() > MAX_HOST {
            return Err(Error::Address("too long".into()));
        }
        Ok(Self {
            tls,
            host,
            port,
            ipv6,
        })
    }

    /// The host as a browser's `location.host` gives it, which is what the
    /// login is signed for: the port only where it is not the scheme's own.
    pub fn host_header(&self) -> String {
        let host = if self.ipv6 {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        let default_port = if self.tls { 443 } else { 80 };
        if self.port == default_port {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }

    pub(crate) fn ws_url(&self) -> String {
        let scheme = if self.tls { "wss" } else { "ws" };
        format!("{scheme}://{}/ws", self.host_header())
    }
}

fn parse_port(text: &str) -> Result<u16> {
    match text.parse::<u16>() {
        Ok(port) if port != 0 && text.bytes().all(|b| b.is_ascii_digit()) => Ok(port),
        _ => Err(Error::Address("not a port".into())),
    }
}

impl Address {
    /// A connection to the first of the host's addresses that answers. The
    /// next is tried beside the others a moment later: one that swallows
    /// what it is sent, as broken IPv6 does, must not take up all the time.
    pub(crate) async fn connect(&self) -> Result<TcpStream> {
        let net = |e: std::io::Error| Error::Network(brief(&e.to_string(), 200));
        let all: Vec<_> = tokio::net::lookup_host((self.host.as_str(), self.port))
            .await
            .map_err(net)?
            .take(MAX_TRIED)
            .collect();
        first_of(&all).await.map_err(net)
    }
}

/// Addresses of one name that are tried, and how long after each other
/// where the one before has not failed by then.
const MAX_TRIED: usize = 16;
const NEXT_AFTER: Duration = Duration::from_millis(250);

async fn first_of(all: &[SocketAddr]) -> std::io::Result<TcpStream> {
    let mut rest = all.iter();
    let mut tries = FuturesUnordered::new();
    let mut why = std::io::ErrorKind::NotFound.into();
    loop {
        if let Some(at) = rest.next() {
            tries.push(TcpStream::connect(*at));
        } else if tries.is_empty() {
            return Err(why);
        }
        tokio::select! {
            Some(done) = tries.next() => match done {
                Ok(tcp) => return Ok(tcp),
                // The next one at once.
                Err(e) => why = e,
            },
            () = tokio::time::sleep(NEXT_AFTER), if !rest.as_slice().is_empty() => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Linux lets a connection to a full queue wait: an address that
    /// swallows what it is sent.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn an_address_that_does_not_answer_does_not_hold_up_the_next() {
        let full = tokio::net::TcpSocket::new_v4().unwrap();
        full.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let full = full.listen(1).unwrap();
        let hole = full.local_addr().unwrap();
        let short = Duration::from_millis(200);
        let mut held = Vec::new();
        while let Ok(tcp) = tokio::time::timeout(short, TcpStream::connect(hole)).await {
            held.push(tcp.unwrap());
        }
        let good = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let good = good.local_addr().unwrap();
        let within = Duration::from_secs(3);
        let tcp = tokio::time::timeout(within, first_of(&[hole, good])).await;
        assert_eq!(tcp.unwrap().unwrap().peer_addr().unwrap(), good);
        assert!(first_of(&[]).await.is_err());
        // One that refuses is not waited for.
        let gone = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let shut = gone.local_addr().unwrap();
        drop(gone);
        let good = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let asked = std::time::Instant::now();
        let all = [shut, shut, good.local_addr().unwrap()];
        assert!(first_of(&all).await.is_ok());
        assert!(asked.elapsed() < NEXT_AFTER);
        assert!(first_of(&[shut, shut]).await.is_err());
    }

    #[test]
    fn addresses_are_read_as_a_browser_reads_them() {
        let host = |text: &str| Address::parse(text).unwrap().host_header();
        assert_eq!(host("https://Chat.Example.org"), "chat.example.org");
        assert_eq!(host("chat.example.org"), "chat.example.org");
        assert_eq!(
            host("https://chat.example.org:443/x?y#z"),
            "chat.example.org"
        );
        assert_eq!(
            host("https://chat.example.org:4747"),
            "chat.example.org:4747"
        );
        assert_eq!(host("http://127.0.0.1:80"), "127.0.0.1");
        assert_eq!(host("ws://127.0.0.1:8080/ws"), "127.0.0.1:8080");
        assert_eq!(host("http://[::1]:4747"), "[::1]:4747");
        assert_eq!(host("wss://[::1]"), "[::1]");
        let a = Address::parse("http://[::1]:4747").unwrap();
        assert_eq!((a.host.as_str(), a.port, a.tls), ("::1", 4747, false));
        assert_eq!(a.ws_url(), "ws://[::1]:4747/ws");
    }

    #[test]
    fn what_is_not_an_address_is_refused() {
        for bad in [
            "",
            "ftp://example.org",
            "https://",
            "https://user@example.org",
            "https://user:pw@example.org",
            "https://example.org:0",
            "https://example.org:99999",
            "https://example.org:+80",
            "https://example.org:",
            "https://exa mple.org",
            "https://exam\nple.org",
            "https://[::1",
            "https://[::1]x",
            "https://[zz]",
            "https://é.example",
        ] {
            assert!(Address::parse(bad).is_err(), "{bad:?}");
        }
        assert!(Address::parse(&format!("https://{}", "a".repeat(400))).is_err());
    }

    // fix-06: the host's own length
    #[test]
    fn a_host_is_as_long_as_a_host_may_be_with_a_scheme_or_without() {
        let longest = "a".repeat(253);
        assert!(Address::parse(&longest).is_ok());
        assert!(Address::parse(&format!("https://{longest}:4747/x")).is_ok());
        for bad in ["a".repeat(254), "a".repeat(296)] {
            assert!(Address::parse(&bad).is_err(), "{}", bad.len());
            assert!(Address::parse(&format!("http://{bad}")).is_err());
        }
    }

    /// The host of an address, whoever's it is.
    fn host(address: &str) -> String {
        Address::read(address).expect(address).host
    }

    // The lists of `client/scripts/desktop.check.mjs`, but for the three
    // spellings only a browser brings into one form.
    #[test]
    fn this_computer_and_networks_of_ones_own_are_told_from_the_whole_name() {
        for own in [
            "http://localhost",
            "http://LOCALHOST:8080",
            "http://localhost.",
            "http://dev.localhost",
            "http://127.0.0.1",
            "http://127.9.9.9",
            "http://[::1]:3000",
            "http://10.0.0.7",
            "http://172.16.0.1",
            "http://172.31.255.255",
            "http://192.168.178.20",
            "http://[fd12:3456:789a::1]",
            "http://[fc00::1]",
            "http://nas.local",
            "http://NAS.Local.",
            // A name without a dot, and the endings nobody outside can own.
            "http://nas:3000",
            "http://homeserver",
            "http://box.lan",
            "http://chat.internal",
            "http://pi.home.arpa",
            "http://fritz.box",
            "http://nas.fritz.box",
            // What a link gives itself, what an overlay network hands out,
            // and IPv4 written as IPv6.
            "http://169.254.1.1",
            "http://[fe80::1]",
            "http://[FEBF::1]",
            "http://100.64.0.1",
            "http://100.127.255.255",
            "http://[::ffff:10.0.0.1]",
            "http://[::ffff:7f00:1]",
        ] {
            assert!(private_host(&host(own)), "{own}");
            assert!(Address::parse(own).is_ok(), "{own}");
            assert!(!Address::plain_http_refused(own), "{own}");
        }
        for other in [
            "http://chat.example",
            "http://10.example.org",
            "http://127.0.0.1.example.org",
            "http://192.168.1.5.example.org",
            "http://localhost.example.org",
            "http://example.localx",
            "http://172.15.0.1",
            "http://172.32.0.1",
            "http://192.169.0.1",
            "http://11.0.0.1",
            "http://8.8.8.8",
            "http://[2001:db8::1]",
            "http://[fb00::1]",
            "http://[fec0::1]",
            "http://[::ffff:8.8.8.8]",
            "http://[::]",
            "http://0.0.0.0",
            "http://100.63.0.1",
            "http://100.128.0.1",
            "http://lan.example.org",
            "http://internal.example.org",
            "http://box.example",
            // Numbers a resolver may read as an address: 8.8.8.8 three
            // times, and 127.0.0.1 in the ways only a browser tidies.
            "http://134744072",
            "http://0x08080808",
            "http://010.010.010.010",
            "http://2130706433",
            "http://0x7f.1",
            "http://127.1",
            "http://nas.0x",
        ] {
            assert!(!private_host(&host(other)), "{other}");
            assert_eq!(
                Address::parse(other),
                Err(Error::Address(PLAIN_HTTP.into())),
                "{other}"
            );
            assert!(Address::plain_http_refused(other), "{other}");
        }
    }

    // As the web's `plainHttpRefused` for the desktop app, and its
    // `parseServerAddress` for an address typed without a scheme.
    #[test]
    fn without_https_only_ones_own_is_connected_to() {
        for refused in [
            "http://chat.example",
            "ws://chat.example:8080/ws",
            "http://10.example.org",
        ] {
            assert!(Address::parse(refused).is_err(), "{refused}");
        }
        for taken in [
            "http://192.168.1.5:8080",
            "http://localhost:8080",
            "ws://127.0.0.1:4747/ws",
            "https://chat.example",
            "wss://8.8.8.8",
        ] {
            assert!(Address::parse(taken).is_ok(), "{taken}");
            assert!(!Address::plain_http_refused(taken), "{taken}");
        }
        // What is no address is not refused for being without HTTPS.
        assert!(!Address::plain_http_refused("ftp://chat.example"));
        assert!(!Address::plain_http_refused("http://user@chat.example"));
        let read = |text: &str| {
            let a = Address::parse(text).unwrap();
            (a.tls, a.host_header())
        };
        assert_eq!(read("chat.example"), (true, "chat.example".into()));
        assert_eq!(read("localhost:8080"), (false, "localhost:8080".into()));
        assert_eq!(read("192.168.1.5"), (false, "192.168.1.5".into()));
        assert_eq!(read("[::1]:3000"), (false, "[::1]:3000".into()));
        assert_eq!(read("10.example.org"), (true, "10.example.org".into()));
        assert_eq!(
            read("127.0.0.1.example.org/#invite=abc"),
            (true, "127.0.0.1.example.org".into())
        );
        assert_eq!(read("8.8.8.8:4747"), (true, "8.8.8.8:4747".into()));
    }
}
