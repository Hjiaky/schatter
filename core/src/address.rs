//! Where a server is. A server is a key; an address is only a way to reach
//! it, given by a person, so it is read with care.

use crate::error::{Error, Result};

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

impl Address {
    /// Reads `https://host`, `http://host:port`, `wss://…` or `ws://…`; a
    /// path is ignored. Without a scheme it is `https`.
    pub fn parse(text: &str) -> Result<Self> {
        let text = text.trim();
        if text.len() > MAX_LEN {
            return Err(Error::Address("too long".into()));
        }
        let (scheme, rest) = match text.split_once("://") {
            Some((scheme, rest)) => (scheme.to_ascii_lowercase(), rest),
            None => ("https".to_owned(), text),
        };
        let tls = match scheme.as_str() {
            "https" | "wss" => true,
            "http" | "ws" => false,
            _ => return Err(Error::Address(format!("scheme {scheme:?}"))),
        };
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        if authority.contains('@') {
            return Err(Error::Address("names a user".into()));
        }
        let default_port = if tls { 443 } else { 80 };
        let (host, port, ipv6) = if let Some(inner) = authority.strip_prefix('[') {
            let (host, after) = inner
                .split_once(']')
                .ok_or_else(|| Error::Address("unclosed bracket".into()))?;
            let port = match after.strip_prefix(':') {
                Some(port) => parse_port(port)?,
                None if after.is_empty() => default_port,
                None => return Err(Error::Address("text after the address".into())),
            };
            if host.parse::<std::net::Ipv6Addr>().is_err() {
                return Err(Error::Address("not an IPv6 address".into()));
            }
            (host, port, true)
        } else {
            match authority.rsplit_once(':') {
                Some((host, port)) => (host, parse_port(port)?, false),
                None => (authority, default_port, false),
            }
        };
        let host = host.to_ascii_lowercase();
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
