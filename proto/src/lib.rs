//! What the server and every client must agree on byte for byte.
//!
//! Users and servers are Ed25519 key pairs; an id is the lowercase hex public
//! key. Everything that is signed is a newline separated UTF-8 string with a
//! versioned domain prefix, so a signature made for one purpose can never be
//! replayed for another. The server and the Rust client both take these
//! strings from here, so neither can drift from the other.

use ed25519_dalek::{Signature, VerifyingKey};

pub const PROTOCOL_VERSION: u32 = 1;

/// The latest time anyone may name (unix ms): the last one a JavaScript
/// `Date` can hold, and well inside the integers a JSON number carries
/// exactly. Beyond it a browser would show no date, and would round the
/// number it then checks a signature over.
pub const MAX_TIME_MS: i64 = 8_640_000_000_000_000;

pub fn server_proof_payload(client_nonce: &str, server_nonce: &str) -> String {
    format!("schatter-server-v1\n{client_nonce}\n{server_nonce}")
}

pub fn auth_payload(server_id: &str, host: &str, server_nonce: &str) -> String {
    format!("schatter-auth-v1\n{server_id}\n{host}\n{server_nonce}")
}

/// `content` is last and may contain newlines; every other field is validated
/// to never contain one, so the encoding is unambiguous.
pub fn message_payload(server_id: &str, channel: &str, id: &str, ts: i64, content: &str) -> String {
    format!("schatter-msg-v1\n{server_id}\n{channel}\n{id}\n{ts}\n{content}")
}

/// A message that carries `meta`. `meta` is compact JSON and validated to
/// hold no newline, so `content` still starts at a known place.
pub fn message_payload_v2(
    server_id: &str,
    channel: &str,
    id: &str,
    ts: i64,
    meta: &str,
    content: &str,
) -> String {
    format!("schatter-msg-v2\n{server_id}\n{channel}\n{id}\n{ts}\n{meta}\n{content}")
}

/// An ephemeral message: passed on to whoever is connected and kept by
/// nobody. `ttl` is how many seconds its author wants it shown; `meta` is
/// empty when it carries no files, else compact JSON that lists them with
/// their SHA-256, so the files are as signed as the text.
pub fn ephemeral_payload(
    server_id: &str,
    channel: &str,
    id: &str,
    ts: i64,
    ttl: u32,
    meta: &str,
    content: &str,
) -> String {
    format!("schatter-eph-v1\n{server_id}\n{channel}\n{id}\n{ts}\n{ttl}\n{meta}\n{content}")
}

/// An edit replaces text and metadata; `meta` is empty when there is none.
pub fn edit_payload(
    server_id: &str,
    channel: &str,
    id: &str,
    ts: i64,
    meta: &str,
    content: &str,
) -> String {
    format!("schatter-edit-v1\n{server_id}\n{channel}\n{id}\n{ts}\n{meta}\n{content}")
}

/// Adding (`on`) or taking back a reaction to a message.
pub fn react_payload(
    server_id: &str,
    channel: &str,
    id: &str,
    ts: i64,
    on: bool,
    emoji: &str,
) -> String {
    let sign = if on { '+' } else { '-' };
    format!("schatter-react-v1\n{server_id}\n{channel}\n{id}\n{ts}\n{sign}\n{emoji}")
}

/// Whoever deletes a message (its author or a moderator) states so.
pub fn delete_payload(server_id: &str, channel: &str, id: &str, ts: i64) -> String {
    format!("schatter-del-v1\n{server_id}\n{channel}\n{id}\n{ts}")
}

/// An action (`act` frame): the actor states `act`, once, to this server.
pub fn act_payload(server_id: &str, id: &str, ts: i64, act: &str) -> String {
    format!("schatter-act-v1\n{server_id}\n{id}\n{ts}\n{act}")
}

/// A message of a game at a table (`docs/design/games-proposal.md`, R.3).
/// The client's game host signs it, never the game: the game hands over
/// bytes, and only their SHA-256 (`data_sha256`, hex) is in what is
/// signed, so no choice of bytes makes this read as anything else. `n`
/// counts the sender's messages at this table from 1.
pub fn game_payload(
    server_id: &str,
    table_id: &str,
    module_sha256: &str,
    n: u64,
    data_sha256: &str,
) -> String {
    format!("schatter-game-v1\n{server_id}\n{table_id}\n{module_sha256}\n{n}\n{data_sha256}")
}

/// A poke: the sender asks `to` for their attention, once, on this server,
/// with a line of text that may be empty. Naming `to` keeps a server from
/// handing one person's poke to another.
pub fn poke_payload(server_id: &str, to: &str, id: &str, ts: i64, text: &str) -> String {
    format!("schatter-poke-v1\n{server_id}\n{to}\n{id}\n{ts}\n{text}")
}

/// The newest form of sealed text in a conversation that this version reads
/// (`enc` in a message's `meta`, feature `dm_enc`):
/// docs/design/dm-encryption.md.
pub const DM_ENC: u32 = 1;

/// A member states that they have a client that opens sealed messages up to
/// the form `enc`, on this server, as of `ts`. It names no key: theirs is
/// their id.
pub fn dm_key_payload(server_id: &str, enc: u32, ts: i64) -> String {
    format!("schatter-dmkey-v1\n{server_id}\n{enc}\n{ts}")
}

/// The form of sealed text in an encrypted channel (`enc` in a message's
/// `meta`, feature `mls`): docs/design/channel-encryption.md.
pub const CHANNEL_ENC: u32 = 2;

/// Hex digits in the id of an encrypted channel, which its maker chooses.
/// Every other channel and every conversation has [`DM_CHANNEL_ID_LEN`]: the
/// id alone says that nothing goes there in the clear.
pub const ENC_CHANNEL_ID_LEN: usize = 32;

/// Whether `id` is that of an encrypted channel, whatever a server says of it.
pub fn is_enc_channel(id: &str) -> bool {
    is_hex(id, ENC_CHANNEL_ID_LEN)
}

/// The kinds of program a device can say it is.
pub const DEVICE_KINDS: [&str; 5] = ["web", "desktop", "native", "android", "bot"];

/// An identity vouches for the signing key of one of its devices, on one
/// server. `device` is that key in hex, `kind` one of [`DEVICE_KINDS`].
pub fn device_payload(server_id: &str, device: &str, kind: &str, ts: i64) -> String {
    format!("schatter-device-v1\n{server_id}\n{device}\n{kind}\n{ts}")
}

/// An identity takes one of its devices back.
pub fn device_del_payload(server_id: &str, device: &str, ts: i64) -> String {
    format!("schatter-device-del-v1\n{server_id}\n{device}\n{ts}")
}

/// A keeper restarts the group of an encrypted channel. `state` is the
/// SHA-256 in hex of the public state the new group begins with
/// (`schatter_mls::Founding::hash`).
pub fn group_payload(server_id: &str, channel: &str, generation: u32, state: &str) -> String {
    format!("schatter-group-v1\n{server_id}\n{channel}\n{generation}\n{state}")
}

/// Whoever shares a screen in an encrypted call states that the picture of
/// it goes out unsealed. `voice` is the key id of their sealed voice, in
/// hex, which names the call.
pub fn share_clear_payload(
    server_id: &str,
    channel: &str,
    generation: u32,
    epoch: u64,
    voice: &str,
    ts: i64,
) -> String {
    format!("schatter-share-clear-v1\n{server_id}\n{channel}\n{generation}\n{epoch}\n{voice}\n{ts}")
}

/// What a sealed text is filled up to before it is sealed, in bytes: all
/// that shows of its length is which of these it is. The last holds a text
/// of 4000 characters of four bytes each and a `meta` of 4096 bytes.
pub const SEALED_SIZES: [usize; 9] = [128, 256, 512, 1024, 2048, 4096, 8192, 16_384, 24_576];
/// Bytes a seal adds: its nonce before, its tag after.
pub const SEAL_LEN: usize = 24 + 16;
/// Characters of the longest sealed text, in base64.
pub const MAX_SEALED_LEN: usize = (24_576 + SEAL_LEN).div_ceil(3) * 4;

/// Whether that many bytes can be a sealed text: one of the sizes there
/// are, with its seal. A server holds a sender to this and an honest client
/// makes no other.
pub fn sealed_len_ok(bytes: usize) -> bool {
    bytes
        .checked_sub(SEAL_LEN)
        .is_some_and(|text| SEALED_SIZES.contains(&text))
}

/// Hex digits in the id of a direct-message channel.
pub const DM_CHANNEL_ID_LEN: usize = 24;

/// The id of the direct-message channel of two members: the same for both,
/// and nothing has to be created or looked up to know it.
pub fn dm_channel_id(server_id: &str, a: &str, b: &str) -> String {
    use sha2::Digest;
    let (low, high) = if a <= b { (a, b) } else { (b, a) };
    let digest = sha2::Sha256::digest(format!("schatter-dm-v1\n{server_id}\n{low}\n{high}"));
    // A SHA-256 is 32 bytes, an id the first 12 of them.
    hex::encode(
        digest
            .iter()
            .take(DM_CHANNEL_ID_LEN / 2)
            .copied()
            .collect::<Vec<u8>>(),
    )
}

/// Exactly `len` lowercase hex digits.
pub fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// How the id of a message, an action or an upload has to look: the client
/// chooses it, the server holds it to this.
pub fn valid_id(id: &str) -> bool {
    (16..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Whether `field` may stand in a signed string before its last field: on
/// one line. The text that comes last may hold line breaks; a field before
/// it that held one would let the same signed bytes be read as other
/// fields, the first lines of a text as its `meta` or its time. Whoever
/// signs is held to this, and whoever checks a signature must hold what
/// they were handed to it too, or a server could cut a text in two.
pub fn one_line(field: &str) -> bool {
    !field.contains(['\n', '\r'])
}

/// Characters that change how text is displayed without being visible:
/// direction overrides, zero-width characters and blank fillers. They let
/// one name be rendered as another, or as nothing, so they are not allowed
/// in the names of people, channels, groups and sounds.
pub fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}'
        | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}'
        // Line and paragraph separators, which are no control characters.
        | '\u{2028}' | '\u{2029}'
        // Fillers that are letters to Unicode and blank to the eye: a name
        // made of them is no name.
        | '\u{115F}' | '\u{1160}' | '\u{2800}' | '\u{3164}' | '\u{FFA0}'
        // Tags, variation selectors beyond the emoji one, and what is
        // nobody's to assign.
        | '\u{E0000}'..='\u{E0FFF}' | '\u{FFF9}'..='\u{FFFB}')
}

/// Characters the title of a screen share has at most.
pub const MAX_SCREEN_TITLE: usize = 64;

/// Whether `title` is what a screen share may be called, as a server
/// passes it on (`title` in a `voice_state`): 1 to [`MAX_SCREEN_TITLE`]
/// characters on one line, with no white space at either end, no control
/// character and nothing that turns the line around or breaks it
/// (overrides, embeddings and isolates of the writing direction, the line
/// and the paragraph separator), and something in it to read: one of
/// zero-width characters or blank fillers alone would say "is showing:" and
/// then nothing. Every client that sees the channel shows
/// it beside the sharer's name, so a server holds the sharer to this and a
/// client holds the server to it. Joiners and direction marks stay: they
/// belong to writing.
pub fn screen_title_ok(title: &str) -> bool {
    // Four bytes are the most one character takes.
    !title.is_empty()
        && title.len() <= MAX_SCREEN_TITLE * 4
        && title.trim().len() == title.len()
        && title.chars().count() <= MAX_SCREEN_TITLE
        && !title.chars().all(|c| c.is_whitespace() || is_invisible(c))
        && !title.chars().any(|c| {
            c.is_control()
                || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{2028}' | '\u{2029}')
        })
}

/// Commands a bot's message can offer as buttons (`cmds` in its `meta`),
/// and characters in one, the `/` included. Pressing one sends exactly its
/// text, so it is short enough to be read whole on a button.
pub const MAX_COMMANDS: usize = 8;
pub const MAX_COMMAND_LEN: usize = 48;

/// Whether `s` is a command a bot may put on a button. Whoever presses it
/// says exactly this text in their own name, so it has to be read for what
/// it is: a `/` and a letter or digit, then at most [`MAX_COMMAND_LEN`]
/// characters in all, on one line, with nothing invisible and no white
/// space but single spaces between words. A server holds a bot to this and
/// a client holds the server to it.
pub fn command_ok(s: &str) -> bool {
    let mut chars = s.chars();
    // Four bytes are the most one character takes.
    s.len() <= MAX_COMMAND_LEN * 4
        && s.chars().count() <= MAX_COMMAND_LEN
        && chars.next() == Some('/')
        && chars.next().is_some_and(char::is_alphanumeric)
        && !s.ends_with(' ')
        && !s.contains("  ")
        && !s
            .chars()
            .any(|c| c.is_control() || is_invisible(c) || (c.is_whitespace() && c != ' '))
}

/// Verify `sig_hex` over `payload` by the key `pubkey_hex`.
pub fn verify(pubkey_hex: &str, payload: &str, sig_hex: &str) -> bool {
    if !is_hex(pubkey_hex, 64) || !is_hex(sig_hex, 128) {
        return false;
    }
    let mut pk = [0u8; 32];
    let mut sig = [0u8; 64];
    if hex::decode_to_slice(pubkey_hex, &mut pk).is_err()
        || hex::decode_to_slice(sig_hex, &mut sig).is_err()
    {
        return false;
    }
    let Ok(key) = VerifyingKey::from_bytes(&pk) else {
        return false;
    };
    key.verify_strict(payload.as_bytes(), &Signature::from_bytes(&sig))
        .is_ok()
}

/// Sides and bytes a camera's still has at most (feature `camera`): the
/// longer side, since a phone held upright sends an upright one.
pub const MAX_STILL_SIDE: u32 = 320;
pub const MAX_STILL_LEN: usize = 32 * 1024;

/// Whether `data` is what a camera's still may be, as a server passes it
/// on: a JPEG of at most [`MAX_STILL_LEN`] bytes that states a size of at
/// most [`MAX_STILL_SIDE`] on either side. Nothing is decoded: every client
/// in the call decodes it, so one that unpacks into a huge picture must not
/// get there. A server holds the sender to this and a client the server.
pub fn still_ok(data: &[u8]) -> bool {
    let sides = 1..=MAX_STILL_SIDE;
    data.len() <= MAX_STILL_LEN
        && data.starts_with(&[0xff, 0xd8, 0xff])
        && jpeg_size(data).is_some_and(|(w, h)| sides.contains(&w) && sides.contains(&h))
}

/// The width and height a JPEG states. Walks the segments up to the first
/// frame header, which carries them.
pub fn jpeg_size(data: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2usize;
    loop {
        if *data.get(at)? != 0xff {
            return None;
        }
        let marker = *data.get(at + 1)?;
        match marker {
            // Padding, and markers that stand alone.
            0xff => at += 1,
            0x01 | 0xd0..=0xd8 => at += 2,
            // No marker of a JPEG. A decoder steps over these two bytes as
            // strays and reads on behind them; taken for a segment with a
            // length, they would hide the real size behind another.
            0x00 | 0x02..=0xbf => return None,
            // Start of frame (all kinds; C4, C8 and CC are other things).
            0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => {
                let h = u16::from_be_bytes(data.get(at + 5..at + 7)?.try_into().ok()?);
                let w = u16::from_be_bytes(data.get(at + 7..at + 9)?.try_into().ok()?);
                return Some((w.into(), h.into()));
            }
            // The picture data starts, or the file ends, without a frame header.
            0xda | 0xd9 => return None,
            _ => {
                let len = u16::from_be_bytes(data.get(at + 2..at + 4)?.try_into().ok()?);
                at += 2 + usize::from(len.max(2));
            }
        }
    }
}

const SCREEN: &str = "screen-";
const CAMERA: &str = "cam-";

/// The stream id of a user's screen in a voice connection: `screen-`
/// followed by the user id as unpadded base64url. A stream id may only be
/// 64 characters from a small alphabet, which a prefix plus the 64 hex
/// digits of a user id would exceed, so the id is packed.
pub fn screen_stream_id(user: &str) -> String {
    stream_id(SCREEN, user)
}

/// The stream id of a user's camera: `cam-` and the id as for a screen.
pub fn camera_stream_id(user: &str) -> String {
    stream_id(CAMERA, user)
}

/// The user whose screen a stream id names, if it names one.
pub fn screen_stream_user(stream_id: &str) -> Option<String> {
    stream_user(SCREEN, stream_id)
}

/// The user whose camera a stream id names, if it names one.
pub fn camera_stream_user(stream_id: &str) -> Option<String> {
    stream_user(CAMERA, stream_id)
}

fn stream_id(prefix: &str, user: &str) -> String {
    let bytes = hex::decode(user).unwrap_or_else(|_| user.as_bytes().to_vec());
    format!("{prefix}{}", base64url(&bytes))
}

fn stream_user(prefix: &str, stream_id: &str) -> Option<String> {
    let packed = stream_id.strip_prefix(prefix)?;
    // 32 bytes are 43 characters.
    if packed.len() != 43 {
        return None;
    }
    let mut bytes = Vec::with_capacity(33);
    let mut acc = 0u32;
    let mut bits = 0u32;
    for c in packed.bytes() {
        let v = ALPHABET.iter().position(|a| *a == c)? as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    // What is left over must be padding, or two ids would name one user.
    (bytes.len() == 32 && acc == 0).then(|| hex::encode(bytes))
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub fn base64url(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..=chunk.len() {
            let digit = ALPHABET.get(((n >> (18 - 6 * i)) & 63) as usize);
            out.push(char::from(*digit.unwrap_or(&b'A')));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dm_channel_is_the_same_from_both_sides() {
        let id = dm_channel_id("srv", "aa", "bb");
        assert_eq!(id, dm_channel_id("srv", "bb", "aa"));
        assert_eq!(id.len(), 24);
        assert_ne!(id, dm_channel_id("other", "aa", "bb"));
        assert_ne!(id, dm_channel_id("srv", "aa", "cc"));
    }

    #[test]
    fn a_screen_stream_names_its_user_and_nobody_else() {
        let user = "ab".repeat(32);
        let id = screen_stream_id(&user);
        assert_eq!(id, format!("screen-{}", base64url(&[0xab; 32])));
        assert!(id.len() <= 64);
        assert_eq!(screen_stream_user(&id), Some(user.clone()));
        assert_eq!(screen_stream_user(&user), None);
        assert_eq!(screen_stream_user("screen-"), None);
        assert_eq!(screen_stream_user(&format!("{id}A")), None);
        assert_eq!(screen_stream_user(&id.replace('q', "!")), None);
        // The last character carries four bits of padding: only one spelling counts.
        let mut other = id.clone();
        other.pop();
        other.push('z');
        assert_eq!(screen_stream_user(&other), None);
        // Every id comes back as it went in.
        for n in 0..=255u8 {
            let user = hex::encode([n; 32]);
            assert_eq!(screen_stream_user(&screen_stream_id(&user)), Some(user));
        }
    }

    #[test]
    fn a_camera_stream_is_no_screen() {
        let user = "0f".repeat(32);
        let id = camera_stream_id(&user);
        assert_eq!(id, format!("cam-{}", base64url(&[0x0f; 32])));
        assert!(id.len() <= 64);
        assert_eq!(camera_stream_user(&id), Some(user.clone()));
        assert_eq!(screen_stream_user(&id), None);
        assert_eq!(camera_stream_user(&screen_stream_id(&user)), None);
        assert_eq!(camera_stream_user("cam-"), None);
    }

    /// The head of a JPEG that states this size, and `len` bytes in all.
    fn jpeg(width: u16, height: u16, len: usize) -> Vec<u8> {
        let mut out = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 11, 8];
        out.extend(height.to_be_bytes());
        out.extend(width.to_be_bytes());
        out.extend([1, 1, 0x11, 0]);
        out.resize(len.max(out.len()), 0);
        out
    }

    #[test]
    fn a_still_is_a_small_jpeg() {
        for (w, h) in [(320, 180), (180, 320), (320, 320), (1, 1)] {
            assert!(still_ok(&jpeg(w, h, 0)), "{w}x{h}");
        }
        assert!(still_ok(&jpeg(320, 180, MAX_STILL_LEN)));
        assert!(!still_ok(&jpeg(320, 180, MAX_STILL_LEN + 1)));
        for (w, h) in [(321, 180), (180, 321), (0, 180), (320, 0), (65535, 65535)] {
            assert!(!still_ok(&jpeg(w, h, 0)), "{w}x{h}");
        }
        // Not a JPEG, and one that ends before it says how large it is.
        for bad in [
            &b""[..],
            b"\x89PNG\r\n\x1a\n",
            b"GIF89a",
            &[0xff, 0xd8, 0xff],
        ] {
            assert!(!still_ok(bad));
        }
        let whole = jpeg(320, 180, 0);
        for end in 0..whole.len() - 4 {
            assert!(!still_ok(&whole[..end]), "{end}");
        }
    }

    #[test]
    fn a_screen_title_is_one_short_line_that_reads_as_written() {
        for good in [
            "Factorio",
            "x",
            "Baldur's Gate 3 – Akt 2",
            "دوستان می\u{200C}خواهند",
            "👨\u{200D}👩\u{200D}👧 at home",
            &"é".repeat(64),
            &"🦀".repeat(64),
        ] {
            assert!(screen_title_ok(good), "{good:?}");
        }
        for bad in [
            "",
            " ",
            " Factorio",
            "Factorio ",
            "Factorio\u{3000}",
            "two\nlines",
            "a\tb",
            "a\0b",
            "a\u{7f}b",
            "a\u{85}b",
            "gpj.\u{202E}exe",
            "a\u{202A}b",
            "a\u{2066}b",
            "a\u{2069}b",
            "a\u{2028}b",
            "a\u{2029}b",
            "\u{200B}",
            "\u{2800}\u{3164}",
            "\u{200D} \u{FEFF}",
            &"x".repeat(65),
            &"🦀".repeat(65),
        ] {
            assert!(!screen_title_ok(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_game_message_is_signed_under_its_own_prefix() {
        let p = game_payload(
            "srv",
            "table0000000001",
            &"ab".repeat(32),
            3,
            &"cd".repeat(32),
        );
        assert_eq!(
            p,
            format!(
                "schatter-game-v1\nsrv\ntable0000000001\n{}\n3\n{}",
                "ab".repeat(32),
                "cd".repeat(32)
            )
        );
        // No other signed string starts this way.
        for other in [
            message_payload("srv", "c", "i", 0, ""),
            act_payload("srv", "i", 0, ""),
            auth_payload("srv", "h", "n"),
        ] {
            assert!(!other.starts_with("schatter-game-"));
        }
    }

    #[test]
    fn a_sealed_text_has_one_of_nine_lengths() {
        for size in SEALED_SIZES {
            assert!(sealed_len_ok(size + SEAL_LEN));
            for near in [size, size + SEAL_LEN - 1, size + SEAL_LEN + 1] {
                assert!(!sealed_len_ok(near), "{near}");
            }
        }
        assert!(!sealed_len_ok(0) && !sealed_len_ok(SEAL_LEN) && !sealed_len_ok(usize::MAX));
        // Two bytes of length, a meta, a line break and the longest text.
        assert!(2 + 4096 + 1 + 4000 * 4 <= SEALED_SIZES[8]);
        assert_eq!(MAX_SEALED_LEN, 32_824);
        assert_eq!(
            dm_key_payload("srv", DM_ENC, 7),
            "schatter-dmkey-v1\nsrv\n1\n7"
        );
    }

    #[test]
    fn a_field_with_a_line_break_would_read_as_two() {
        assert!(one_line(""));
        assert!(one_line("{\"re\":\"x\"}"));
        assert!(!one_line("a\nb"));
        assert!(!one_line("a\r"));
        // Why it matters: the same bytes, split at another place.
        assert_eq!(
            edit_payload("srv", "c", "i", 1, "", "Don't\ndo it"),
            edit_payload("srv", "c", "i", 1, "\nDon't", "do it"),
        );
    }

    /// The same list is in `client/scripts/commands.check.mjs`: a button
    /// one side takes and the other does not would be a message that
    /// cannot be sent, or a bot whose buttons are missing.
    #[test]
    fn commands_read_as_what_they_are() {
        let longest = format!("/{}", "ß".repeat(47));
        for good in [
            "/s",
            "/status",
            "/stumm 1h",
            "/größe",
            "/7",
            "/a **b** @c",
            "/状態",
            &longest,
        ] {
            assert!(command_ok(good), "{good:?}");
        }
        let long = format!("{longest}x");
        for bad in [
            "",
            "/",
            "status",
            " /status",
            "/ status",
            "//status",
            "/-x",
            "/status ",
            "/a  b",
            "/a\nb",
            "/a\rb",
            "/a\tb",
            "/a\0b",
            "/a\u{7f}b",
            "/a\u{85}b",
            "/a\u{a0}b",
            "/a\u{3000}b",
            "/a\u{2028}b",
            "/a\u{202e}b",
            "/a\u{2066}b",
            "/a\u{200b}b",
            "/a\u{200d}b",
            "/a\u{3164}b",
            "/a\u{feff}",
            "/\u{1f980}",
            &long,
        ] {
            assert!(!command_ok(bad), "{bad:?}");
        }
    }

    #[test]
    fn ids_have_one_form() {
        assert!(valid_id("msg0000000000000001"));
        assert!(!valid_id("short"));
        assert!(!valid_id("msg-000000000000001"));
        assert!(!valid_id(&"a".repeat(41)));
        assert!(is_hex("0af9", 4));
        assert!(!is_hex("0AF9", 4));
        assert!(!is_hex("0af", 4));
    }

    /// What an encrypted channel has signed, and that its id is told from a
    /// conversation's and every other channel's.
    #[test]
    fn the_strings_of_encrypted_channels() {
        assert_eq!(
            device_payload("srv", "ab", "web", 5),
            "schatter-device-v1\nsrv\nab\nweb\n5"
        );
        assert_eq!(
            device_del_payload("srv", "ab", 5),
            "schatter-device-del-v1\nsrv\nab\n5"
        );
        assert_eq!(
            group_payload("srv", "ch", 2, "cd"),
            "schatter-group-v1\nsrv\nch\n2\ncd"
        );
        assert_eq!(
            share_clear_payload("srv", "ch", 2, 7, "ef", 5),
            "schatter-share-clear-v1\nsrv\nch\n2\n7\nef\n5"
        );
        assert!(is_enc_channel(&"c4".repeat(16)));
        for other in [
            dm_channel_id("srv", "aa", "bb"),
            "C4".repeat(16),
            "c4".repeat(17),
            String::new(),
        ] {
            assert!(!is_enc_channel(&other), "{other}");
        }
    }
}
