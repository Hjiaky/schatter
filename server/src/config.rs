use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use clap::Parser;

/// Schatter server: text chat, voice and the web client in one binary.
#[derive(Parser, Debug, Clone)]
#[command(name = "schatter", version, about)]
pub struct Config {
    /// Address for HTTP(S) and WebSocket connections. Defaults to port 443
    /// with built-in HTTPS, otherwise 4747.
    #[arg(long, env = "SCHATTER_LISTEN")]
    pub listen: Option<SocketAddr>,

    /// Domain name(s) of this server, separated by commas. Enables built-in
    /// HTTPS with one certificate for all of them, obtained automatically
    /// from Let's Encrypt. Logins are taken through each of them; the links
    /// the server makes name the first, unless --public-url names another.
    #[arg(long, env = "SCHATTER_DOMAIN", value_delimiter = ',')]
    pub domain: Vec<String>,

    /// Contact address for the certificate authority (optional).
    #[arg(long, env = "SCHATTER_ACME_EMAIL")]
    pub acme_email: Option<String>,

    /// Use Let's Encrypt's staging environment (untrusted test certificates).
    #[arg(long, env = "SCHATTER_ACME_STAGING")]
    pub acme_staging: bool,

    /// Built-in HTTPS with a self-signed certificate (LAN use and testing).
    #[arg(long, env = "SCHATTER_TLS_SELF_SIGNED")]
    pub tls_self_signed: bool,

    /// Built-in HTTPS with your own certificate chain (PEM).
    #[arg(long, env = "SCHATTER_TLS_CERT", requires = "tls_key")]
    pub tls_cert: Option<PathBuf>,

    /// Private key for --tls-cert (PEM).
    #[arg(long, env = "SCHATTER_TLS_KEY", requires = "tls_cert")]
    pub tls_key: Option<PathBuf>,

    /// Directory holding the database.
    #[arg(long, env = "SCHATTER_DATA", default_value = "data")]
    pub data_dir: PathBuf,

    /// Name of the server on first start (can be changed in the app later).
    #[arg(long, env = "SCHATTER_NAME")]
    pub name: Option<String>,

    /// Public base URL, e.g. https://chat.example.org. Used for the links
    /// the server makes and to bind logins to this host. If it is none of
    /// the --domain names, logins through those are refused.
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

    /// Most simultaneous connections to the HTTP(S) port.
    #[arg(long, env = "SCHATTER_MAX_CONNECTIONS", default_value_t = 4096)]
    pub max_connections: usize,

    /// Most simultaneous connections from one address; 0 for no limit.
    /// Defaults to 64, or to no limit behind a reverse proxy (plain HTTP
    /// with --public-url), where every connection comes from the proxy.
    #[arg(long, env = "SCHATTER_MAX_CONNECTIONS_PER_IP")]
    pub max_connections_per_ip: Option<u32>,

    /// Most new connections one address may open per minute; 0 for no
    /// limit. An IPv6 address counts as its /64 network. Behind a reverse
    /// proxy it only applies with --trust-proxy, and then to logins.
    #[arg(long, env = "SCHATTER_MAX_CONNECTS_PER_MINUTE", default_value_t = 120)]
    pub max_connects_per_minute: u32,

    /// Take client addresses from the X-Forwarded-For header. Only behind a
    /// reverse proxy that sets it: without one, the header is whatever the
    /// client claims.
    #[arg(long, env = "SCHATTER_TRUST_PROXY")]
    pub trust_proxy: bool,

    /// On an --open server: most new people admitted per hour, in total.
    /// From one address, three per hour.
    #[arg(long, env = "SCHATTER_MAX_JOINS_PER_HOUR", default_value_t = 30)]
    pub max_joins_per_hour: u32,

    /// Write a new claim link for a server whose owner lost their key,
    /// print it and exit. Whoever opens it becomes the owner; the previous
    /// owner becomes an admin. Works while the server is running.
    #[arg(long)]
    pub reset_owner: bool,

    /// Highest bitrate accepted for one screen share, in Mbit/s.
    #[arg(long, env = "SCHATTER_SCREEN_MAX_MBIT", default_value_t = 20)]
    pub screen_max_mbit: u32,

    /// Highest bitrate accepted for one camera, in Mbit/s.
    #[arg(long, env = "SCHATTER_CAMERA_MAX_MBIT", default_value_t = 2.5)]
    pub camera_max_mbit: f64,

    /// Most screens and cameras that may be shown in one voice channel at a
    /// time, together. Each is sent on to everyone who watches it.
    #[arg(long, env = "SCHATTER_MAX_VIDEO_PUBLISHERS", default_value_t = 16)]
    pub max_video_publishers: u32,

    /// Largest file one upload may carry, in MB.
    #[arg(long, env = "SCHATTER_MAX_UPLOAD_MB", default_value_t = 25)]
    pub max_upload_mb: u64,

    /// Room for all uploaded files together, in GB.
    #[arg(long, env = "SCHATTER_STORAGE_QUOTA_GB", default_value_t = 5)]
    pub storage_quota_gb: u64,

    /// Room for the files of one member (what they uploaded and attached,
    /// and what they are uploading), in MB. Defaults to a tenth of
    /// --storage-quota-gb, and at least --max-upload-mb; 0 for no share,
    /// so that one member can fill the server's room for everyone.
    #[arg(long, env = "SCHATTER_STORAGE_MEMBER_MB")]
    pub storage_member_mb: Option<u64>,

    /// Most one member may start uploading per day (UTC), in MB.
    #[arg(long, env = "SCHATTER_UPLOAD_DAILY_MB", default_value_t = 500)]
    pub upload_daily_mb: u64,

    /// Most text one member may write per day (UTC), in kB: their messages
    /// and edits, with what is attached to them as data. 0 for no limit.
    #[arg(long, env = "SCHATTER_TEXT_DAILY_KB", default_value_t = 5000)]
    pub text_daily_kb: u64,

    /// Most bans in force at one time; 0 for no limit.
    #[arg(long, env = "SCHATTER_MAX_BANS", default_value_t = 10_000)]
    pub max_bans: usize,

    /// Refuse all file uploads.
    #[arg(long, env = "SCHATTER_NO_UPLOADS")]
    pub no_uploads: bool,

    /// Keep tables (the relay games are played through) off, whatever the
    /// server's setting says; nobody can switch them on while this is
    /// given.
    #[arg(long, env = "SCHATTER_NO_TABLES")]
    pub no_tables: bool,

    /// A trial: encrypted text channels, which this server cannot read. Not
    /// every client can open them yet, and nobody from outside has looked
    /// at them: for trying out, not for what must not be lost. Their keys take up to
    /// 16 MB a channel in the database, 0.8 GB for all 50, which
    /// --storage-quota-gb does not count. Without this nobody is told of
    /// those there are.
    #[arg(long, env = "SCHATTER_TRIAL_ENCRYPTED_CHANNELS")]
    // Not to be on for everyone before OpenMLS in the server was fuzzed
    // (docs/design/channel-encryption.md, §12): it reads what strangers send.
    pub trial_encrypted_channels: bool,

    /// Whether a new server starts in guest mode, with a lobby: whoever
    /// joins is a guest, sees only what is open to guests, and nothing
    /// from before they came, until a moderator makes them a member. Read
    /// when the data directory is new and never again: from then on it is
    /// the owner's setting. A server that exists is not changed by it.
    #[arg(
        long,
        env = "SCHATTER_GUEST_MODE",
        value_name = "on|off",
        default_value = "on",
        value_parser = clap::builder::BoolishValueParser::new(),
        action = clap::ArgAction::Set
    )]
    pub guest_mode: bool,

    /// For testing a client against an older server, and for nothing else:
    /// list only these of the server's features (separated by commas, or
    /// `none`), as a server from before the others would. It changes what
    /// the server says and nothing of what it does: every request is taken
    /// and checked as always, also one for a feature that is not listed,
    /// and the unsigned frames from before `act` stay refused. So this is
    /// not an older server, and it switches nothing off; whether a client
    /// keeps to the list is for the test to see, from what the client
    /// sends. Not in the help and not in the environment, so that no
    /// server runs like this by accident.
    #[arg(long, value_delimiter = ',', hide = true)]
    pub only_features: Option<Vec<String>>,
}

/// A public URL as it is used: scheme and host in lower case, the port
/// an IPv6 address in its short form, the port
/// left out where it is the scheme's own (a browser leaves it out of the
/// host it signs a login for, and the two have to be equal), no trailing
/// dot or slash. `None` for what is no such URL.
fn public_url(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let default_port = match scheme.as_str() {
        "https" => 443,
        "http" => 80,
        _ => return None,
    };
    let (authority, path) = match rest.find('/') {
        Some(at) => rest.split_at(at),
        None => (rest, ""),
    };
    let (host, port) = if let Some(inner) = authority.strip_prefix('[') {
        // An IPv6 address in brackets.
        let (address, after) = inner.split_once(']')?;
        // As a browser writes it, however it was typed: the two are compared.
        let address: std::net::Ipv6Addr = address.parse().ok()?;
        (format!("[{address}]"), after.strip_prefix(':'))
            .into_some_if(after.is_empty() || after.starts_with(':'))?
    } else {
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        };
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        let fine = !host.is_empty()
            && !host.starts_with('-')
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
        (host, port).into_some_if(fine)?
    };
    let port = match port {
        Some(port) => Some(port.parse::<u16>().ok().filter(|p| *p != 0)?),
        None => None,
    };
    let path = path.trim_end_matches('/');
    Some(match port.filter(|p| *p != default_port) {
        Some(port) => format!("{scheme}://{host}:{port}{path}"),
        None => format!("{scheme}://{host}{path}"),
    })
}

trait IntoSomeIf: Sized {
    fn into_some_if(self, condition: bool) -> Option<Self> {
        condition.then_some(self)
    }
}
impl<T> IntoSomeIf for T {}

/// Where the server's certificate comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TlsMode {
    Off,
    Files { cert: PathBuf, key: PathBuf },
    Acme,
    SelfSigned,
}

impl Config {
    /// The configuration as it is used: what was given empty counts as not
    /// given (an environment variable set to nothing is a common accident,
    /// and an empty public URL would read as "behind a proxy" and switch
    /// the limits per address off), and what cannot be right is refused
    /// now and not at the first login.
    pub fn checked(mut self) -> anyhow::Result<Self> {
        self.public_url = self
            .public_url
            .map(|url| url.trim().trim_end_matches('/').to_owned())
            .filter(|url| !url.is_empty());
        self.name = self
            .name
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty());
        self.domain = self
            .domain
            .iter()
            .map(|d| d.trim().to_owned())
            .filter(|d| !d.is_empty())
            .collect();
        if let Some(url) = self.public_url.take() {
            self.public_url = Some(public_url(&url).ok_or_else(|| {
                anyhow::anyhow!(
                    "--public-url must look like https://chat.example.org, optionally with a \
                     port, and an international name in its ASCII form (xn--…); not {url:?}"
                )
            })?);
        }
        let fine = |name: &str| {
            let dots = name.trim_end_matches('.');
            !dots.is_empty()
                && !dots.starts_with('-')
                && dots
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
        };
        if let Some(bad) = self.domain.iter().find(|d| !fine(d)) {
            anyhow::bail!("--domain must be a name like chat.example.org, not {bad:?}");
        }
        if let Some(only) = self.only_features.take() {
            let only: Vec<String> = only
                .iter()
                .map(|f| f.trim().to_owned())
                .filter(|f| !f.is_empty() && f != "none")
                .collect();
            // A name with a typing error would leave the test it was meant
            // for testing nothing.
            let known = |f: &str| crate::proto::FEATURES.contains(&f) || f == "desktop";
            if let Some(bad) = only.iter().find(|f| !known(f)) {
                anyhow::bail!("--only-features names a feature this server does not have: {bad:?}");
            }
            self.only_features = Some(only);
        }
        Ok(self)
    }

    /// Kilobits a second passed on of one camera: at least a small picture,
    /// at most a gigabit, and the default for what is no number.
    pub fn camera_kbit(&self) -> u32 {
        let kbit = self.camera_max_mbit * 1000.0;
        if kbit.is_finite() {
            kbit.clamp(100.0, 1_000_000.0) as u32
        } else {
            2500
        }
    }

    /// What whoever starts the server should know about the settings
    /// chosen: protections that are off because of them.
    pub fn warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.behind_proxy() && !self.trust_proxy {
            out.push(
                "plain HTTP with a public URL is taken to mean a reverse proxy in front: every \
                 connection then comes from the proxy, so the limits per address, bans of an \
                 address, the join limit per address and the HTTP request budget per \
                 address are off. If the proxy sets \
                 X-Forwarded-For, start with --trust-proxy; if there is no proxy, leave \
                 --public-url out or use --domain."
                    .to_owned(),
            );
        }
        if self.trust_proxy && self.tls_mode() != TlsMode::Off {
            out.push(
                "--trust-proxy with built-in HTTPS: clients that reach this port directly can \
                 name any address in X-Forwarded-For. Use it only where the proxy is the one \
                 way in."
                    .to_owned(),
            );
        }
        if self.open && self.max_joins_per_hour == 0 {
            out.push("--open with --max-joins-per-hour 0: nobody new can join.".to_owned());
        }
        // A protection that 0 switches off is said to be off.
        if self.max_connections_per_ip == Some(0) {
            out.push(
                "--max-connections-per-ip 0: one address may hold every connection the server \
                 takes."
                    .to_owned(),
            );
        }
        if self.max_connects_per_minute == 0 {
            out.push(
                "--max-connects-per-minute 0: one address may open connections, and logins, \
                 as fast as it likes."
                    .to_owned(),
            );
        }
        if self.text_daily_kb == 0 {
            out.push(
                "--text-daily-kb 0: what members write has no limit per day, and the database \
                 grows as fast as anyone writes."
                    .to_owned(),
            );
        }
        if self.max_bans == 0 {
            out.push("--max-bans 0: the list of bans has no end.".to_owned());
        }
        if self.storage_member_mb == Some(0) {
            out.push(
                "--storage-member-mb 0: one member may fill the room for files for everyone."
                    .to_owned(),
            );
        }
        if self.trial_encrypted_channels {
            out.push(
                "--trial-encrypted-channels: encrypted channels are a trial. Not every client \
                 can open them yet, and nobody from outside has looked at them. After a backup \
                 is put back, each waits for one of its keepers to begin it anew: look at who \
                 was removed since."
                    .to_owned(),
            );
        }
        if self.only_features.is_some() {
            out.push(
                "--only-features: this server tells clients it has fewer features than it has, \
                 so they offer less. That is for testing a client and switches nothing off."
                    .to_owned(),
            );
        }
        out
    }

    /// Whether the server tells clients that it has `feature`. Always,
    /// except under `--only-features`.
    pub fn lists(&self, feature: &str) -> bool {
        self.only_features
            .as_ref()
            .is_none_or(|only| only.iter().any(|f| f == feature))
    }

    /// Bytes of files one member may have stored, `None` for no share.
    pub fn member_storage(&self) -> Option<u64> {
        const MB: u64 = 1_000_000;
        let mb = match self.storage_member_mb {
            Some(0) => return None,
            Some(mb) => mb,
            None => self
                .storage_quota_gb
                .saturating_mul(100)
                .max(self.max_upload_mb),
        };
        Some(mb.saturating_mul(MB))
    }

    /// Most connections at once, within what the machinery can count.
    pub fn connection_cap(&self) -> usize {
        self.max_connections.clamp(16, 1_000_000)
    }

    pub fn tls_mode(&self) -> TlsMode {
        match (&self.tls_cert, &self.tls_key) {
            (Some(cert), Some(key)) => TlsMode::Files {
                cert: cert.clone(),
                key: key.clone(),
            },
            _ if self.tls_self_signed => TlsMode::SelfSigned,
            _ if !self.domain.is_empty() => TlsMode::Acme,
            _ => TlsMode::Off,
        }
    }

    /// Connections allowed per client address, `None` for unlimited.
    pub fn per_ip_limit(&self) -> Option<u32> {
        if self.trust_proxy {
            return None;
        }
        match self.max_connections_per_ip {
            Some(0) => None,
            Some(n) => Some(n),
            None => {
                let proxied = self.tls_mode() == TlsMode::Off && self.public_url.is_some();
                (!proxied).then_some(64)
            }
        }
    }

    /// New connections allowed per minute from one address where they are
    /// accepted, `None` for unlimited. Behind a proxy every connection comes
    /// from the proxy's address, so there is nothing to count there.
    pub fn per_ip_rate(&self) -> Option<u32> {
        (!self.behind_proxy() && self.max_connects_per_minute > 0)
            .then_some(self.max_connects_per_minute)
    }

    /// With --trust-proxy: logins allowed per minute from one forwarded
    /// client address.
    pub fn per_forwarded_ip_rate(&self) -> Option<u32> {
        (self.trust_proxy && self.max_connects_per_minute > 0)
            .then_some(self.max_connects_per_minute)
    }

    /// Whether requests over HTTP are counted by address: wherever the
    /// address is known, the client's own or the one a trusted proxy
    /// reports, unless the operator switched counting by address off.
    pub fn counts_http(&self) -> bool {
        (self.trust_proxy || !self.behind_proxy()) && self.max_connects_per_minute > 0
    }

    /// Whether a reverse proxy sits in front (plain HTTP with a public URL),
    /// so that the address a connection comes from is the proxy's.
    pub fn behind_proxy(&self) -> bool {
        self.trust_proxy || (self.tls_mode() == TlsMode::Off && self.public_url.is_some())
    }

    /// With --trust-proxy: connections allowed per forwarded client address,
    /// counted where the address is known, at the WebSocket.
    pub fn per_forwarded_ip_limit(&self) -> Option<u32> {
        if !self.trust_proxy {
            return None;
        }
        match self.max_connections_per_ip {
            Some(0) => None,
            Some(n) => Some(n),
            None => Some(64),
        }
    }

    pub fn listen_addr(&self) -> SocketAddr {
        self.listen.unwrap_or_else(|| {
            let port = if self.tls_mode() == TlsMode::Off {
                4747
            } else {
                443
            };
            SocketAddr::from(([0, 0, 0, 0], port))
        })
    }

    /// Base URL to show to humans, without a trailing slash.
    pub fn base_url(&self, bound: SocketAddr) -> String {
        if let Some(url) = &self.public_url {
            return url.trim_end_matches('/').to_owned();
        }
        let host = self.domain.first().map_or("localhost", String::as_str);
        match (self.tls_mode() != TlsMode::Off, bound.port()) {
            (true, 443) => format!("https://{host}"),
            (true, port) => format!("https://{host}:{port}"),
            (false, 80) => format!("http://{host}"),
            (false, port) => format!("http://{host}:{port}"),
        }
    }

    /// `host[:port]` of the public URL, if configured.
    pub fn public_host(&self) -> Option<&str> {
        let url = self.public_url.as_deref()?;
        let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
        let host = rest.split('/').next().unwrap_or(rest);
        (!host.is_empty()).then_some(host)
    }

    /// Whether `host` (`name[:port]`, the address a client says it signed
    /// its login for) is this server's own. Only asked where the server
    /// knows its address ([`Self::public_host`]).
    ///
    /// That is the public host. Where that is one of several `--domain`
    /// names, it is each of the others too, on the same port: the operator
    /// named them all as this server's, the certificate covers them, and
    /// a login made at one of them was made here. A public URL that is none
    /// of them stays the one address.
    pub fn is_own_host(&self, host: &str) -> bool {
        let Some(expected) = self.public_host() else {
            return false;
        };
        if host.eq_ignore_ascii_case(expected) {
            return true;
        }
        // An address in brackets ends in `]` unless a port follows.
        let (name, port) = match expected.rfind(':') {
            Some(at) if !expected.ends_with(']') => expected.split_at(at),
            _ => (expected, ""),
        };
        let same = |a: &str, b: &str| {
            a.trim_end_matches('.')
                .eq_ignore_ascii_case(b.trim_end_matches('.'))
        };
        let Some(asked) = host.strip_suffix(port) else {
            return false;
        };
        self.domain.iter().any(|d| same(d, name)) && self.domain.iter().any(|d| same(d, asked))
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

    #[test]
    fn a_domain_turns_on_https_on_the_standard_port() {
        let plain = Config::parse_from(["schatter"]);
        assert_eq!(plain.tls_mode(), TlsMode::Off);
        assert_eq!(plain.listen_addr().port(), 4747);

        let acme = Config::parse_from(["schatter", "--domain", "chat.example.org"]);
        assert_eq!(acme.tls_mode(), TlsMode::Acme);
        assert_eq!(acme.listen_addr().port(), 443);
        assert_eq!(
            acme.base_url(acme.listen_addr()),
            "https://chat.example.org"
        );

        let custom = Config::parse_from([
            "schatter",
            "--domain=chat.example.org",
            "--listen=0.0.0.0:8443",
        ]);
        assert_eq!(
            custom.base_url(custom.listen_addr()),
            "https://chat.example.org:8443"
        );

        // Directly exposed: per-address limit. Behind a proxy: none, unless asked.
        assert_eq!(plain.per_ip_limit(), Some(64));
        assert_eq!(acme.per_ip_limit(), Some(64));
        let proxied = Config::parse_from(["schatter", "--public-url=https://chat.example.org"]);
        assert_eq!(proxied.per_ip_limit(), None);
        let forced = Config::parse_from([
            "schatter",
            "--public-url=https://chat.example.org",
            "--max-connections-per-ip=500",
        ]);
        assert_eq!(forced.per_ip_limit(), Some(500));

        // Behind a proxy that says who connects, the limit is back.
        assert_eq!(proxied.per_forwarded_ip_limit(), None);
        let trusting = Config::parse_from([
            "schatter",
            "--public-url=https://chat.example.org",
            "--trust-proxy",
        ]);
        assert_eq!(trusting.per_ip_limit(), None);
        assert_eq!(trusting.per_forwarded_ip_limit(), Some(64));

        // The same for how often one address may connect.
        assert_eq!(plain.per_ip_rate(), Some(120));
        assert_eq!(plain.per_forwarded_ip_rate(), None);
        assert_eq!(proxied.per_ip_rate(), None);
        assert_eq!(proxied.per_forwarded_ip_rate(), None);
        assert_eq!(trusting.per_ip_rate(), None);
        assert_eq!(trusting.per_forwarded_ip_rate(), Some(120));
        let unlimited = Config::parse_from(["schatter", "--max-connects-per-minute=0"]);
        assert_eq!(unlimited.per_ip_rate(), None);
    }

    // fix-01: protections that are off
    #[test]
    fn a_protection_switched_off_by_0_is_said_to_be_off() {
        let parse = |args: &[&str]| {
            let mut all = vec!["schatter"];
            all.extend(args);
            Config::parse_from(all).checked().unwrap()
        };
        assert!(parse(&[]).warnings().is_empty());
        for (flag, name) in [
            ("--max-connections-per-ip=0", "--max-connections-per-ip"),
            ("--max-connects-per-minute=0", "--max-connects-per-minute"),
            ("--text-daily-kb=0", "--text-daily-kb"),
            ("--max-bans=0", "--max-bans"),
            ("--storage-member-mb=0", "--storage-member-mb"),
        ] {
            let warnings = parse(&[flag]).warnings();
            assert_eq!(warnings.len(), 1, "{flag}: {warnings:?}");
            assert!(warnings[0].contains(name), "{flag}: {warnings:?}");
        }
        // Set to something, nothing is off.
        assert!(
            parse(&["--max-connections-per-ip=3", "--max-bans=5"])
                .warnings()
                .is_empty()
        );
    }

    #[test]
    fn a_member_has_a_share_of_the_room_for_files() {
        let parse = |args: &[&str]| {
            let mut all = vec!["schatter"];
            all.extend(args);
            Config::parse_from(all).checked().unwrap()
        };
        assert_eq!(parse(&[]).member_storage(), Some(500_000_000));
        assert_eq!(
            parse(&["--storage-quota-gb=0"]).member_storage(),
            Some(25_000_000)
        );
        assert_eq!(
            parse(&["--storage-member-mb=7"]).member_storage(),
            Some(7_000_000)
        );
        assert_eq!(parse(&["--storage-member-mb=0"]).member_storage(), None);
        assert_eq!(
            parse(&["--storage-member-mb=18446744073709551615"]).member_storage(),
            Some(u64::MAX)
        );
    }

    #[test]
    fn settings_are_checked_and_their_price_is_said() {
        let parse = |args: &[&str]| {
            let mut all = vec!["schatter"];
            all.extend(args);
            Config::parse_from(all).checked()
        };
        // Given empty is not given: this must not read as "behind a proxy".
        let empty = parse(&["--public-url=", "--domain="]).unwrap();
        assert_eq!(empty.public_url, None);
        assert!(empty.domain.is_empty());
        assert_eq!(empty.tls_mode(), TlsMode::Off);
        assert_eq!(empty.per_ip_limit(), Some(64));
        assert!(empty.warnings().is_empty());

        assert_eq!(
            parse(&["--public-url=https://chat.example.org/"])
                .unwrap()
                .public_host(),
            Some("chat.example.org")
        );
        assert!(parse(&["--public-url=http://[2001:db8::1]:4747"]).is_ok());
        // As a browser names the host: no port that is the scheme's own,
        // lower case, no trailing dot. Otherwise no login would match.
        for (given, host) in [
            ("https://chat.example.org:443", "chat.example.org"),
            ("HTTPS://Chat.Example.org.", "chat.example.org"),
            ("http://chat.example.org:80/", "chat.example.org"),
            ("https://chat.example.org:8443", "chat.example.org:8443"),
            ("http://[::1]:80", "[::1]"),
        ] {
            let cfg = parse(&[&format!("--public-url={given}")]).unwrap();
            assert_eq!(cfg.public_host(), Some(host), "{given}");
        }
        assert!(parse(&["--domain=chat.example.org,"]).is_ok());
        assert!(parse(&["--domain=chat example.org"]).is_err());
        for bad in [
            "chat.example.org",
            "https://user:pw@chat.example.org",
            "ftp://chat.example.org",
            "https://",
            "https://chat example.org",
            "http://h:99999",
            "http://h:0",
            "https://[::1",
            "https://[nonsense]",
            "https://-",
            "https://:::",
            "https://bücher.example",
        ] {
            assert!(parse(&[&format!("--public-url={bad}")]).is_err(), "{bad}");
        }

        // Limits per address off, said out loud.
        let proxied = parse(&["--public-url=http://10.0.0.2:4747"]).unwrap();
        assert_eq!(proxied.per_ip_limit(), None);
        assert_eq!(proxied.warnings().len(), 1);
        let trusting = parse(&["--public-url=https://chat.example.org", "--trust-proxy"]).unwrap();
        assert!(trusting.warnings().is_empty());
        let direct = parse(&["--tls-self-signed", "--trust-proxy"]).unwrap();
        assert_eq!(direct.warnings().len(), 1);
        let shut = parse(&["--open", "--max-joins-per-hour=0"]).unwrap();
        assert_eq!(shut.warnings().len(), 1);

        // Numbers no machine has room for neither panic nor shut everyone out.
        assert_eq!(
            parse(&["--max-connections=18446744073709551615"])
                .unwrap()
                .connection_cap(),
            1_000_000
        );
        assert_eq!(
            parse(&["--max-connections=0"]).unwrap().connection_cap(),
            16
        );

        let own = Config::parse_from(["schatter", "--tls-self-signed"]);
        assert_eq!(own.tls_mode(), TlsMode::SelfSigned);
        assert_eq!(own.base_url(own.listen_addr()), "https://localhost");
    }

    #[test]
    fn a_login_is_taken_through_each_domain_and_through_nothing_else() {
        // As `Server::bind` leaves it: without a public URL, the first
        // domain and the port the server listens on make one.
        let with = |public_url: &str, domains: &str| {
            let mut cfg =
                Config::parse_from(["schatter", "--tls-self-signed", "--domain", domains])
                    .checked()
                    .unwrap();
            cfg.public_url = Some(public_url.to_owned());
            cfg
        };
        let cfg = with("https://one.example", "one.example,two.example");
        for own in ["one.example", "two.example", "TWO.example", "two.example."] {
            assert!(cfg.is_own_host(own), "{own}");
        }
        for other in [
            "three.example",
            "two.example:8443",
            "two.example.evil.example",
            "evil.example/two.example",
            "",
        ] {
            assert!(!cfg.is_own_host(other), "{other}");
        }
        // On another port, the other names are this server's on that port.
        let cfg = with("https://one.example:8443", "one.example,two.example");
        assert!(cfg.is_own_host("two.example:8443"));
        assert!(!cfg.is_own_host("two.example"));
        assert!(!cfg.is_own_host("two.example:8444"));
        // A public URL that is none of the domains is the one address.
        let cfg = with("https://chat.example", "one.example,two.example");
        assert!(cfg.is_own_host("chat.example"));
        assert!(!cfg.is_own_host("one.example"));
        assert!(!cfg.is_own_host("two.example"));
        // No domains: exactly the public host, an address in brackets too.
        let mut cfg = Config::parse_from(["schatter"]);
        cfg.public_url = Some("http://[::1]:4747".to_owned());
        assert!(cfg.is_own_host("[::1]:4747"));
        assert!(!cfg.is_own_host("[::1]"));
        cfg.public_url = None;
        assert!(!cfg.is_own_host("anything"));
    }

    #[test]
    fn an_ipv6_public_url_is_the_one_a_browser_signs_for() {
        let typed = "--public-url=https://[2001:0DB8:0:0::1]:8443";
        let cfg = Config::parse_from(["schatter", typed]).checked().unwrap();
        assert_eq!(cfg.public_host(), Some("[2001:db8::1]:8443"));
        assert!(cfg.is_own_host("[2001:db8::1]:8443"));
    }

    #[test]
    fn an_empty_name_is_none() {
        for (given, name) in [
            ("--name=", None),
            ("--name=  ", None),
            ("--name= A ", Some("A")),
        ] {
            let cfg = Config::parse_from(["schatter", given]).checked().unwrap();
            assert_eq!(cfg.name.as_deref(), name);
        }
    }
}
