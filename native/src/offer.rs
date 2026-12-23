//! A newer version of this program that a server hands out
//! (`docs/ARCHITECTURE.md` → "Desktop app download"), as the desktop app
//! notices one: only an `n.n.n` release, a package for this system, at a
//! `/desktop/` address of that very server, newer than this build and than
//! what was noticed there already, and signed with the release key: a
//! server passes packages on and is trusted with none, so one that key did
//! not sign is no offer. It is shown with the server's host, not the name
//! it gives itself. What loads it is `update.rs`.

/// The public half of the key that signs releases, the one the desktop app
/// has (`RELEASE_KEY` in `desktop/update.js`; a test holds them equal).
pub const RELEASE_KEY: &str = "aaa0ef7fe730e6167d933a6f13a5e3dbc4d679bee6f00372d992e516a6f38753";

/// The key offers are held against. A debug build takes another one from
/// `SCHATTER_TEST_RELEASE_KEY`, so that tests can sign packages; a release
/// build does not look.
fn release_key() -> String {
    #[cfg(debug_assertions)]
    if let Ok(key) = std::env::var("SCHATTER_TEST_RELEASE_KEY") {
        return key;
    }
    RELEASE_KEY.to_owned()
}

/// What the release key signs for one package (`desktop/sign.mjs`). The
/// name says for which system it is, name and version that an old package
/// is not a new one, and the first line that it is not the desktop app.
pub fn signed_text(file: &str, version: &str, size: u64, sha256: &str) -> String {
    format!("schatter-native-v1\n{file}\n{version}\n{size}\n{sha256}")
}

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
/// if it says nothing odd and the release key signed it. `address` is the
/// server's.
pub fn offer(native: Option<&serde_json::Value>, address: &str) -> Option<Offer> {
    offer_by(&release_key(), native, address)
}

fn offer_by(key: &str, native: Option<&serde_json::Value>, address: &str) -> Option<Offer> {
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
    let sha256 = sha256.to_ascii_lowercase();
    let sig = package.get("sig")?.as_str()?;
    if file != crate::update::file_name(v)
        || !schatter_proto::verify(key, &signed_text(file, v, size, &sha256), sig)
    {
        return None;
    }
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
        sha256,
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

    use schatter_core::Identity;

    fn identity() -> Identity {
        Identity::generate("a key").unwrap()
    }

    /// What a server lists for this system, signed by `key`.
    fn info(key: &Identity, version: &str, url: &str) -> serde_json::Value {
        let sha = "ab".repeat(32);
        let file = url.rsplit('/').next().unwrap_or_default();
        let sig = key.sign(&signed_text(file, version, 3, &sha));
        let package = json!({"url": url, "sha256": sha, "size": 3, "sig": sig});
        json!({"version": version, "linux": package, "windows": package})
    }

    fn url(version: &str) -> String {
        format!("/desktop/{}", crate::update::file_name(version))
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
        let key = identity();
        let by =
            |info: &serde_json::Value| offer_by(key.id(), Some(info), "https://chat.example.org/");
        let o = by(&info(&key, "0.2.0", &url("0.2.0"))).unwrap();
        assert_eq!(o.host, "chat.example.org");
        assert_eq!(o.href, format!("https://chat.example.org{}", url("0.2.0")));
        for odd in [
            "https://evil.example/x.AppImage",
            "//evil.example/x",
            "/desktop/../schatter.db",
            "/desktop/a/b",
            "/desktop/",
            "/elsewhere/x",
            "/desktop/something-else.AppImage",
            &url("0.1.9"),
        ] {
            assert!(by(&info(&key, "0.2.0", odd)).is_none(), "{odd}");
        }
        assert!(by(&info(&key, "0.3.0-rc.1", &url("0.3.0-rc.1"))).is_none());
        let mut bad = info(&key, "0.2.0", &url("0.2.0"));
        bad["linux"]["sha256"] = json!("nothex");
        bad["windows"]["sha256"] = json!("nothex");
        assert!(by(&bad).is_none());
        assert!(by(&json!("nonsense")).is_none());
        assert!(offer_by(key.id(), None, "https://chat.example.org").is_none());
    }

    #[test]
    fn only_what_the_release_key_signed_is_an_offer() {
        let (key, other) = (identity(), identity());
        let good = info(&key, "0.2.0", &url("0.2.0"));
        let by =
            |info: &serde_json::Value| offer_by(key.id(), Some(info), "https://chat.example.org");
        assert!(by(&good).is_some());
        // Signed by whoever runs the server; by nobody; with a word that is
        // no signature.
        assert!(by(&info(&other, "0.2.0", &url("0.2.0"))).is_none());
        for sig in [
            json!(null),
            json!(""),
            json!(7),
            json!("ab".repeat(64)),
            json!("zz"),
        ] {
            let mut bad = good.clone();
            for system in ["linux", "windows"] {
                bad[system]["sig"] = sig.clone();
            }
            assert!(by(&bad).is_none(), "{sig}");
        }
        // The signature of one package is none for another: not for another
        // file, another size, or an old one under a newer number.
        let old = &good["linux"];
        for (what, value) in [("sha256", json!("cd".repeat(32))), ("size", json!(4))] {
            let mut bad = good.clone();
            for system in ["linux", "windows"] {
                bad[system][what] = value.clone();
            }
            assert!(by(&bad).is_none(), "{what}");
        }
        let mut newer = old.clone();
        newer["url"] = json!(url("0.9.0"));
        let relabelled = json!({"version": "0.9.0", "linux": newer, "windows": newer});
        assert!(by(&relabelled).is_none());
    }

    #[test]
    fn the_release_key_is_the_desktop_apps() {
        let update = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop/update.js"),
        )
        .unwrap();
        assert!(update.contains(&format!("export const RELEASE_KEY = '{RELEASE_KEY}';")));
    }

    #[test]
    fn an_offer_without_https_is_shown_only_from_a_network_of_ones_own() {
        let key = identity();
        let info = info(&key, "0.2.0", &url("0.2.0"));
        for own in ["http://127.0.0.1:4747", "http://nas.local", "http://[::1]"] {
            let o = offer_by(key.id(), Some(&info), own).expect(own);
            assert_eq!(o.href, format!("{own}{}", url("0.2.0")));
        }
        for other in [
            "http://chat.example.org",
            "http://8.8.8.8:4747",
            "http://127.0.0.1.example.org",
            "ftp://chat.example.org",
            "",
        ] {
            assert!(offer_by(key.id(), Some(&info), other).is_none(), "{other}");
        }
    }
}
