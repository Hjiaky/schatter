//! A newer version of this program that a server hands out
//! (`docs/ARCHITECTURE.md` → "Desktop app download"), as the desktop app
//! notices one: only an `n.n.n` release, a package for this system, at a
//! `/desktop/` address of that very server, newer than this build and than
//! what was noticed there already. It is shown with the server's host, not
//! the name it gives itself, and never downloaded by this program: the
//! link goes to the browser.

/// What a server offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub version: String,
    /// Where to get it: the server's address and the package's path.
    pub href: String,
    /// The server's host, as the notice names it.
    pub host: String,
    pub sha256: String,
    pub size: u64,
}

/// `n.n.n`, and whether a pre-release follows (`0.1.0-rc.2`).
fn version(v: &str) -> Option<([u64; 3], bool)> {
    let (base, pre) = match v.split_once('-') {
        Some((base, pre)) if !pre.is_empty() && pre.len() <= 32 => (base, true),
        Some(_) => return None,
        None => (v, false),
    };
    let mut out = [0u64; 3];
    let mut parts = base.split('.');
    for slot in &mut out {
        let p = parts.next()?;
        if p.is_empty() || p.len() > 9 || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *slot = p.parse().ok()?;
    }
    parts.next().is_none().then_some((out, pre))
}

/// Whether `a` is newer than `b`; a release is newer than its own
/// pre-releases. What is not a version is never newer.
pub fn newer(a: &str, b: &str) -> bool {
    match (version(a), version(b)) {
        (Some((a, a_pre)), Some((b, b_pre))) => a > b || (a == b && !a_pre && b_pre),
        (Some(_), None) => true,
        _ => false,
    }
}

/// The package for this system that `native` (the server's info) lists,
/// if it says nothing odd. `address` is the server's.
pub fn offer(native: Option<&serde_json::Value>, address: &str) -> Option<Offer> {
    let native = native?;
    let v = native.get("version")?.as_str()?;
    // Only a release: a server hands out no pre-release as an update.
    if version(v)?.1 {
        return None;
    }
    let system = if cfg!(windows) { "windows" } else { "linux" };
    let package = native.get(system)?;
    let url = package.get("url")?.as_str()?;
    let file = url.strip_prefix("/desktop/")?;
    if file.is_empty()
        || file.len() > 128
        || !file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        || file.starts_with('.')
    {
        return None;
    }
    let sha256 = package.get("sha256")?.as_str()?;
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let size = package.get("size")?.as_u64()?;
    // Without HTTPS anyone on the way writes the offer: it is shown only
    // where the server is one the core would connect to, which without
    // HTTPS is this computer or a network of one's own.
    schatter_core::Address::parse(address).ok()?;
    let base = address.trim_end_matches('/');
    let rest = base
        .strip_prefix("https://")
        .or_else(|| base.strip_prefix("http://"))?;
    let host = rest.split('/').next()?;
    if host.is_empty() || host.len() > 255 {
        return None;
    }
    let origin = &base[..base.len() - rest.len() + host.len()];
    Some(Offer {
        version: v.to_owned(),
        href: format!("{origin}{url}"),
        host: host.to_owned(),
        sha256: sha256.to_ascii_lowercase(),
        size,
    })
}

/// Whether to tell of `offered`: newer than this build and than what was
/// noticed already at this server.
pub fn should_notice(offered: &str, own: &str, noticed: &str) -> bool {
    newer(offered, own) && (noticed.is_empty() || newer(offered, noticed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn info(url: &str) -> serde_json::Value {
        let package = json!({"url": url, "sha256": "ab".repeat(32), "size": 3});
        json!({"version": "0.2.0", "linux": package, "windows": package})
    }

    #[test]
    fn versions_are_compared_as_numbers_and_releases_win() {
        assert!(newer("0.10.0", "0.9.0"));
        assert!(newer("0.1.0", "0.1.0-rc.2"));
        assert!(!newer("0.1.0-rc.2", "0.1.0"));
        assert!(!newer("0.1.0", "0.1.0"));
        assert!(!newer("1.0", "0.1.0"));
        assert!(!newer("x", "0.1.0"));
        assert!(should_notice("0.2.0", "0.1.0-rc.2", ""));
        assert!(!should_notice("0.2.0", "0.1.0-rc.2", "0.2.0"));
        assert!(should_notice("0.3.0", "0.1.0", "0.2.0"));
    }

    #[test]
    fn an_offer_is_this_servers_own_and_says_nothing_odd() {
        let o = offer(
            Some(&info("/desktop/schatter-native-0.2.0-x86_64.AppImage")),
            "https://chat.example.org/",
        )
        .unwrap();
        assert_eq!(o.host, "chat.example.org");
        assert_eq!(
            o.href,
            "https://chat.example.org/desktop/schatter-native-0.2.0-x86_64.AppImage"
        );
        for url in [
            "https://evil.example/x.AppImage",
            "//evil.example/x",
            "/desktop/../schatter.db",
            "/desktop/a/b",
            "/desktop/",
            "/elsewhere/x",
        ] {
            assert!(
                offer(Some(&info(url)), "https://chat.example.org").is_none(),
                "{url}"
            );
        }
        let mut pre = info("/desktop/x");
        pre["version"] = json!("0.3.0-rc.1");
        assert!(offer(Some(&pre), "https://chat.example.org").is_none());
        let mut bad = info("/desktop/x");
        bad["linux"]["sha256"] = json!("nothex");
        bad["windows"]["sha256"] = json!("nothex");
        assert!(offer(Some(&bad), "https://chat.example.org").is_none());
        assert!(offer(Some(&json!("nonsense")), "https://chat.example.org").is_none());
        assert!(offer(None, "https://chat.example.org").is_none());
    }

    #[test]
    fn an_offer_without_https_is_shown_only_from_a_network_of_ones_own() {
        let info = info("/desktop/x.AppImage");
        for own in ["http://127.0.0.1:4747", "http://nas.local", "http://[::1]"] {
            let o = offer(Some(&info), own).expect(own);
            assert_eq!(o.href, format!("{own}/desktop/x.AppImage"));
        }
        for other in [
            "http://chat.example.org",
            "http://8.8.8.8:4747",
            "http://127.0.0.1.example.org",
            "ftp://chat.example.org",
            "",
        ] {
            assert!(offer(Some(&info), other).is_none(), "{other}");
        }
    }
}
