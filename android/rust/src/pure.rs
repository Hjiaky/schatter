//! Questions with an answer and no connection. Every answer is JSON; what
//! went wrong is `{"error": "<key of client/src/locales>"}`.

use schatter_core::idfile::Problem;
use schatter_core::{Address, Identity, IdentityFile};
use serde_json::{Value, json};

use crate::markup::{Block, Inline, parse, target};

/// The longest link or address read.
const MAX_LINK: usize = 2048;

fn error(key: &str) -> Value {
    json!({ "error": key })
}

/// A new identity, made on this device.
pub fn identity_new(name: &str) -> Value {
    match Identity::generate(name) {
        Ok(identity) => described(&identity),
        Err(_) => error("core.identity.damaged"),
    }
}

/// Who a secret (64 hex digits) is.
pub fn identity_of(secret: &str, name: &str) -> Value {
    match Identity::from_secret_hex(secret, name) {
        Ok(identity) => described(&identity),
        Err(_) => error("core.identity.damaged"),
    }
}

/// The identity in a file the web client, or this app, exported; or, for one
/// under a password, that it is `locked` and what it says of whose it is.
pub fn identity_import(file: &str) -> Value {
    match IdentityFile::read(file) {
        Ok(IdentityFile::Open(identity)) => described(&identity),
        Ok(IdentityFile::Locked(file)) if file.keyring().is_none() => {
            json!({ "locked": true, "id": file.id(), "name": file.name() })
        }
        // Sealed by another client, for its own computer.
        Ok(IdentityFile::Locked(_)) => error(Problem::Keyring.words()),
        Err(why) => error(why.words()),
    }
}

/// The identity in a file under a password. Takes as long as the file costs:
/// not on the thread that draws.
pub fn identity_unlock(file: &str, password: &str) -> Value {
    let opened = match IdentityFile::read(file) {
        Ok(IdentityFile::Open(identity)) => Ok(identity),
        Ok(IdentityFile::Locked(file)) => file.open(password),
        Err(why) => Err(why),
    };
    match opened {
        Ok(identity) => described(&identity),
        Err(why) => error(why.words()),
    }
}

/// The file to keep an identity in, readable by every client.
pub fn identity_export(secret: &str, name: &str) -> Value {
    match Identity::from_secret_hex(secret, name) {
        Ok(identity) => json!({ "file": identity.export() }),
        Err(_) => error("core.identity.damaged"),
    }
}

/// The same under a password, which takes as long as opening it. `own` is
/// what [`described`] says of an identity.
pub fn identity_lock(own: &str, password: &str) -> Value {
    #[derive(serde::Deserialize)]
    struct Own {
        secret: String,
        name: String,
    }
    let Ok(own) = serde_json::from_str::<Own>(own) else {
        return error("core.identity.damaged");
    };
    match Identity::from_secret_hex(&own.secret, &own.name) {
        Ok(identity) => match identity.export_locked(password) {
            Ok(file) => json!({ "file": file }),
            Err(why) => error(why.words()),
        },
        Err(_) => error("core.identity.damaged"),
    }
}

fn described(identity: &Identity) -> Value {
    json!({ "id": identity.id(), "secret": identity.secret_hex(), "name": identity.name })
}

/// One spelling for one server: `https://host[:port]`.
pub fn canonical(address: &str) -> Result<String, schatter_core::Error> {
    let parsed = Address::parse(address)?;
    let scheme = if parsed.tls { "https" } else { "http" };
    Ok(format!("{scheme}://{}", parsed.host_header()))
}

/// What someone typed or pasted to get to a server: an address, or a link
/// with an invite or a claim after the `#`, as the web client reads it.
pub fn link(text: &str) -> Value {
    let text = text.trim();
    if text.is_empty() || text.len() > MAX_LINK {
        return error("core.add.notAddress");
    }
    let (address, rest) = text.split_once('#').unwrap_or((text, ""));
    // Only the server's own place is taken, never a path or a question.
    let after = address.find("://").map_or(0, |at| at + 3);
    let end = address[after..]
        .find(['/', '?'])
        .map_or(address.len(), |at| after + at);
    let address = match canonical(&address[..end]) {
        Ok(address) => address,
        Err(_) if Address::plain_http_refused(&address[..end]) => {
            return error("core.add.httpsOnlyApp");
        }
        Err(_) => return error("core.add.notAddress"),
    };
    let mut out = json!({ "address": address });
    for part in rest.trim_start_matches('/').split('&') {
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        let sound = !value.is_empty()
            && value.len() <= 128
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.~".contains(&b));
        if sound && matches!(key, "invite" | "claim") {
            out[key] = json!(value);
        }
    }
    out
}

/// A text as the tree it is drawn from. `t` names the kind of each part:
/// blocks `p`, `quote` (both with `c`), `pre` (`text`); inside them `text`,
/// `link`, `code` (`text`), `mention` (`id`), `b`, `i`, `spoiler` (`c`). A
/// link's `text` shows its host for what it is, and `href` is what it opens.
pub fn markup(text: &str) -> Value {
    parse(text)
        .iter()
        .map(|block| match block {
            Block::Paragraph(c) => json!({ "t": "p", "c": inline(c) }),
            Block::Quote(c) => json!({ "t": "quote", "c": inline(c) }),
            Block::Pre(text) => json!({ "t": "pre", "text": text }),
        })
        .collect()
}

fn inline(parts: &[Inline]) -> Value {
    parts
        .iter()
        .map(|part| match part {
            Inline::Text(text) => json!({ "t": "text", "text": text }),
            Inline::Link(text) => json!({ "t": "link", "text": text, "href": target(text) }),
            Inline::Code(text) => json!({ "t": "code", "text": text }),
            Inline::Mention(id) => json!({ "t": "mention", "id": id }),
            Inline::Bold(c) => json!({ "t": "b", "c": inline(c) }),
            Inline::Italic(c) => json!({ "t": "i", "c": inline(c) }),
            Inline::Spoiler(c) => json!({ "t": "spoiler", "c": inline(c) }),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_is_taken_apart() {
        let l = link(" https://Chat.example:8443/some/path?x=1#invite=abc_-1 ");
        assert_eq!(l["address"], "https://chat.example:8443");
        assert_eq!(l["invite"], "abc_-1");
        assert_eq!(link("chat.example")["address"], "https://chat.example");
        assert_eq!(link("http://192.168.1.5:4747/#claim=t")["claim"], "t");
        assert_eq!(
            link("http://chat.example")["error"],
            "core.add.httpsOnlyApp"
        );
        for bad in ["", "  ", "#invite=x", "ftp://x", "https://"] {
            assert_eq!(link(bad)["error"], "core.add.notAddress", "{bad}");
        }
        assert!(link(&"x".repeat(5000))["error"].is_string());
        // Nothing that could end up anywhere but in the invite's own field.
        assert!(link("https://a.example#invite=a%0Ab")["invite"].is_null());
    }

    #[test]
    fn an_identity_goes_out_and_comes_back() {
        let made = identity_new("Olivia");
        let secret = made["secret"].as_str().unwrap();
        let file = identity_export(secret, "Olivia");
        let again = identity_import(file["file"].as_str().unwrap());
        assert_eq!(made, again);
        assert_eq!(identity_of(secret, "Olivia"), made);
        assert_eq!(identity_import("{}")["error"], "core.identity.notFile");
        assert_eq!(
            identity_import(r#"{"type":"schatter-identity","v":1,"secret":"12","name":""}"#)["error"],
            "core.identity.damaged"
        );
        assert_eq!(identity_of("zz", "")["error"], "core.identity.damaged");
    }

    #[test]
    fn a_file_under_a_password_says_whose_it_is_and_opens_with_it() {
        let made = identity_new("Olivia");
        let locked = identity_lock(&made.to_string(), "a password of mine");
        let file = locked["file"].as_str().unwrap();
        assert!(!file.contains(made["secret"].as_str().unwrap()));
        let seen = json!({ "locked": true, "id": made["id"], "name": "Olivia" });
        assert_eq!(identity_import(file), seen);
        assert_eq!(identity_unlock(file, "a password of mine"), made);
        for (said, why) in [
            (identity_unlock(file, "another one"), "wrongPassword"),
            (identity_unlock("{}", "x"), "notFile"),
            (identity_lock(&made.to_string(), "short"), "passwordShort"),
            (identity_lock("{}", "a password of mine"), "damaged"),
            (
                identity_import(&file.replace("\"v\": 2", "\"v\": 3")),
                "newer",
            ),
        ] {
            assert_eq!(said["error"], format!("core.identity.{why}"));
        }
    }

    #[test]
    fn a_text_is_a_tree() {
        let tree = markup("**a** `b`");
        assert_eq!(tree[0]["t"], "p");
        assert_eq!(tree[0]["c"][0]["c"][0]["text"], "a");
        assert_eq!(tree[0]["c"][2]["text"], "b");
        let link = &markup("https://\u{430}pple.com/a|b")[0]["c"][0];
        assert_eq!(link["text"], "https://xn--pple-43d.com/a|b");
        assert_eq!(link["href"], "https://xn--pple-43d.com/a%7Cb");
    }
}
