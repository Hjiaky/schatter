use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use clap::Parser;

/// Schatter server: text chat, voice and the web client in one binary.
#[derive(Parser, Debug, Clone)]
#[command(name = "schatter", version, about)]
pub struct Config {
    /// Address for HTTP and WebSocket connections.
    #[arg(long, env = "SCHATTER_LISTEN", default_value = "0.0.0.0:4747")]
    pub listen: SocketAddr,

    /// Directory holding the database.
    #[arg(long, env = "SCHATTER_DATA", default_value = "data")]
    pub data_dir: PathBuf,

    /// Name of the server on first start (can be changed in the app later).
    #[arg(long, env = "SCHATTER_NAME")]
    pub name: Option<String>,

    /// Public base URL, e.g. https://chat.example.org. Used for invite links
    /// and to bind logins to this host.
    #[arg(long, env = "SCHATTER_PUBLIC_URL")]
    pub public_url: Option<String>,

    /// UDP port for voice. Defaults to the same number as the HTTP port.
    #[arg(long, env = "SCHATTER_VOICE_PORT")]
    pub voice_port: Option<u16>,

    /// IP address(es) clients reach the voice port on. Set this to the public
    /// IP when the server is behind NAT. Defaults to all local interfaces.
    #[arg(long, env = "SCHATTER_VOICE_IP", value_delimiter = ',')]
    pub voice_ip: Vec<IpAddr>,

    /// Let anyone join without an invite.
    #[arg(long, env = "SCHATTER_OPEN")]
    pub open: bool,
}

impl Config {
    /// Base URL to show to humans, without a trailing slash.
    pub fn base_url(&self, bound: SocketAddr) -> String {
        match &self.public_url {
            Some(url) => url.trim_end_matches('/').to_owned(),
            None => format!("http://localhost:{}", bound.port()),
        }
    }

    /// `host[:port]` of the public URL, if configured.
    pub fn public_host(&self) -> Option<&str> {
        let url = self.public_url.as_deref()?;
        let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
        let host = rest.split('/').next().unwrap_or(rest);
        (!host.is_empty()).then_some(host)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(public_url: Option<&str>) -> Config {
        let mut cfg = Config::parse_from(["schatter"]);
        cfg.public_url = public_url.map(str::to_owned);
        cfg
    }

    #[test]
    fn public_host_is_extracted() {
        assert_eq!(cfg(None).public_host(), None);
        assert_eq!(
            cfg(Some("https://chat.example.org/")).public_host(),
            Some("chat.example.org")
        );
        assert_eq!(
            cfg(Some("http://10.0.0.2:4747")).public_host(),
            Some("10.0.0.2:4747")
        );
    }

    #[test]
    fn base_url_falls_back_to_localhost() {
        let bound: SocketAddr = "0.0.0.0:4747".parse().unwrap();
        assert_eq!(cfg(None).base_url(bound), "http://localhost:4747");
        assert_eq!(
            cfg(Some("https://chat.example.org/")).base_url(bound),
            "https://chat.example.org"
        );
    }
}
