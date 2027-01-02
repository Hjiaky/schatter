//! Moving from the desktop app (`desktop/`, Electron) to this program: on
//! the first start, what the desktop app left on this machine is looked
//! for and taken over. The desktop app keeps everything the web client
//! keeps in the page's `localStorage` (origin `app://schatter`), which
//! Chromium writes to a LevelDB directory in the app's own folder
//! (`<userData>/Local Storage/leveldb`; `userData` is
//! `~/.config/Schatter` on Linux, `%APPDATA%\Schatter` on Windows). The
//! secret key is kept there as it is, or, by a later version on a
//! system with a keyring, sealed for that app alone (`safeStorage`,
//! `desktop/keyring.js`): Chromium's way of doing that is its own, so such
//! an identity is not taken but named, and once the person took it along as
//! a file, its servers come along too ([`servers_after`]).
//!
//! Taken: the identity, the servers (in their order, with the keys they
//! had on the first visit, and the one looked at last), the settings that
//! mean the same here, the contacts, one's picture, and one's own sounds of the
//! soundboard, which are in IndexedDB (a format of Chromium's own, with
//! values serialized by V8: `idb.rs`). Not taken: what only a page keeps
//! (drafts, what was read, the inbox). Nothing of the desktop app's is changed or
//! removed: its folder is only read, and it goes on working as before.

use std::path::{Path, PathBuf};

use schatter_core::Identity;
use serde_json::Value;

use crate::store::{Prefs, Store};

/// The page's origin, as Chromium writes it before each of its keys.
const ORIGIN_PREFIX: &[u8] = b"_app://schatter\x00";

/// What was taken over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Taken {
    Identity,
    Servers(usize),
    Settings,
    Picture,
    /// One's own sounds of the soundboard, as many as were kept here.
    Sounds(usize),
}

/// An identity only the desktop app can open, as far as it says who it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealed {
    pub id: String,
    pub name: String,
}

/// What the first start found of the desktop app, for the window to say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The desktop app's folder.
    pub from: PathBuf,
    /// The identity there is sealed for that app: it moves as a file.
    pub sealed: Option<Sealed>,
    pub taken: Vec<Taken>,
    /// What could not be read, and why; the identity is then to be moved
    /// by hand (exported there, imported here).
    pub failed: Option<String>,
    /// Sounds of the desktop app's that were not taken: more than fit
    /// here, or files that did not read.
    pub sounds_left: usize,
    /// Why its sounds could not be read at all.
    pub sounds_failed: Option<String>,
}

/// What the desktop app keeps, read and checked.
#[derive(Default)]
pub struct Found {
    /// `None`: it keeps none. An error: it keeps one that does not read.
    pub identity: Option<Result<Identity, String>>,
    /// The identity is there and sealed for the desktop app: whose it is.
    pub sealed: Option<Sealed>,
    /// Servers in the rail, in order: the address as `store::canonical`
    /// writes it, and the name it had.
    pub servers: Vec<(String, String)>,
    /// The key each server had on the first visit.
    pub pins: Vec<(String, String)>,
    /// Those let in on their key's word for their certificate
    /// (`schatter.by-key`), which stays the only one that counts.
    pub by_key: Vec<String>,
    pub active: Option<String>,
    pub settings: Option<Value>,
    /// Whom they saved as a contact, by key.
    pub contacts: std::collections::BTreeMap<String, String>,
    pub avatar: Option<Vec<u8>>,
    /// Conversations put away in the desktop app before the server kept
    /// the archive (`schatter.archived.<server>`): by the server's key or
    /// the address as `store::canonical` writes it, and the channels.
    pub archived: Vec<(String, Vec<String>)>,
    /// One's own sounds of the soundboard (IndexedDB); an error where
    /// that database does not read.
    pub sounds: Option<Result<crate::idb::Found, String>>,
}

/// Where the desktop app keeps its things on this machine. With
/// `SCHATTER_DESKTOP_DIR` there and only there; with
/// `SCHATTER_NATIVE_DIR` (a folder of one's own choice, as tests use)
/// and no `SCHATTER_DESKTOP_DIR`, nowhere.
pub fn desktop_dirs() -> Vec<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    if let Some(dir) = var("SCHATTER_DESKTOP_DIR") {
        return vec![PathBuf::from(dir)];
    }
    if var("SCHATTER_NATIVE_DIR").is_some() {
        return Vec::new();
    }
    // Electron's `appData`, then the app's name (`productName`).
    let app_data = if cfg!(windows) {
        var("APPDATA").map(PathBuf::from)
    } else {
        var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| var("HOME").map(|h| PathBuf::from(h).join(".config")))
    };
    app_data
        .map(|d| vec![d.join("Schatter")])
        .unwrap_or_default()
}

/// On the first start (no identity kept here yet): takes over what the
/// desktop app left, if it left anything. `None` where there is no
/// desktop app's folder.
pub fn first_start(store: &Store) -> Option<Report> {
    let from = desktop_dirs()
        .into_iter()
        .find(|d| d.join("Local Storage").join("leveldb").is_dir())?;
    let report = match find(&from) {
        Ok(found) => take_over(store, &found, &from),
        Err(why) => Report {
            from: from.clone(),
            sealed: None,
            taken: Vec::new(),
            failed: Some(why),
            sounds_left: 0,
            sounds_failed: None,
        },
    };
    Some(report)
}

/// At a later start, while nobody has a name here yet and no server is in
/// the rail: the identity the desktop app keeps sealed is named again, so
/// that a window closed at the first start loses neither the word of it nor
/// what comes along with it. Nothing is taken: the first start did that.
pub fn still_sealed() -> Option<Report> {
    let from = desktop_dirs()
        .into_iter()
        .find(|d| d.join("Local Storage").join("leveldb").is_dir())?;
    let sealed = find(&from).ok()?.sealed?;
    Some(Report {
        from,
        sealed: Some(sealed),
        taken: Vec::new(),
        failed: None,
        sounds_left: 0,
        sounds_failed: None,
    })
}

/// Reads what the desktop app at `dir` (its `userData`) keeps.
pub fn find(dir: &Path) -> Result<Found, String> {
    let db = dir.join("Local Storage").join("leveldb");
    let entries = crate::leveldb::read(&db, ORIGIN_PREFIX, crate::leveldb::Limits::default())
        .map_err(|e| e.to_string())?;
    let value = |name: &str| -> Option<Result<Value, String>> {
        let mut key = ORIGIN_PREFIX.to_vec();
        key.push(1);
        key.extend_from_slice(name.as_bytes());
        let raw = entries.get(&key)?;
        Some(
            text(raw)
                .ok_or_else(|| format!("{name}: not text"))
                .and_then(|t| serde_json::from_str(&t).map_err(|_| format!("{name}: not JSON"))),
        )
    };
    let kept = value("schatter.identity");
    let sealed = kept
        .as_ref()
        .and_then(|v| v.as_ref().ok())
        .and_then(sealed_for_the_app);
    let mut found = Found {
        identity: kept
            .filter(|_| sealed.is_none())
            .map(|v| v.and_then(|v| identity(&v))),
        sealed,
        ..Found::default()
    };
    if let Some(Ok(Value::Array(list))) = value("schatter.servers") {
        for s in list.iter().take(256) {
            let Some(base) = s.get("base").and_then(Value::as_str) else {
                continue;
            };
            let name = s.get("name").and_then(Value::as_str).unwrap_or("");
            if let Some(address) = address(base)
                && !found.servers.iter().any(|(a, _)| *a == address)
                && found.servers.len() < crate::store::MAX_LIST
            {
                found
                    .servers
                    .push((address, crate::store::saved_name(name)));
            }
        }
    }
    if let Some(Ok(Value::Object(pins))) = value("schatter.pins") {
        for (base, id) in pins.iter().take(256) {
            let Some(id) = id.as_str().filter(|id| is_key(id)) else {
                continue;
            };
            if let Some(address) = address(base)
                && !found.pins.iter().any(|(a, _)| *a == address)
            {
                found.pins.push((address, id.to_owned()));
            }
        }
    }
    if let Some(Ok(Value::Object(by_key))) = value("schatter.by-key") {
        found.by_key = by_key
            .keys()
            .take(256)
            .filter_map(|base| address(base))
            .collect();
    }
    if let Some(Ok(Value::String(active))) = value("schatter.active") {
        found.active = address(&active);
    }
    found.settings = value("schatter.settings")
        .and_then(Result::ok)
        .filter(Value::is_object);
    if let Some(Ok(contacts)) = value("schatter.contacts") {
        found.contacts = crate::store::contacts_of(&contacts);
    }
    if let Some(Ok(Value::String(url))) = value("schatter.avatar") {
        found.avatar = picture(&url);
    }
    found.archived = archived_lists(&entries);
    // The web client's sounds live in IndexedDB, under the origin's name.
    found.sounds = Some(crate::idb::read(dir));
    Ok(found)
}

/// The most lists of put-away conversations read, and the most
/// conversations of each (a server may have no more channels than that).
const MAX_ARCHIVED_LISTS: usize = 64;
const MAX_ARCHIVED_IDS: usize = 2048;

/// The conversations put away in the page, as the web client keeps them
/// (`schatter.archived.<server's key or address>`, a JSON list of channel
/// ids; `moveArchive` of `server.svelte.ts`): what is not a list of texts
/// is left out, as is what is longer than a channel's id, and what is more
/// than there is room for.
fn archived_lists(
    entries: &std::collections::BTreeMap<Vec<u8>, Vec<u8>>,
) -> Vec<(String, Vec<String>)> {
    let mut prefix = ORIGIN_PREFIX.to_vec();
    prefix.push(1);
    prefix.extend_from_slice(b"schatter.archived.");
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for (key, raw) in entries.range(prefix.clone()..) {
        if !key.starts_with(&prefix) {
            break;
        }
        if out.len() >= MAX_ARCHIVED_LISTS * 4 {
            break;
        }
        let Ok(name) = std::str::from_utf8(&key[prefix.len()..]) else {
            continue;
        };
        // The server's key, or the address it was reached at.
        let who = if is_key(name) {
            name.to_ascii_lowercase()
        } else if let Some(address) = address(name) {
            address
        } else {
            continue;
        };
        let Some(Ok(Value::Array(list))) = text(raw).map(|t| serde_json::from_str::<Value>(&t))
        else {
            continue;
        };
        let ids: Vec<String> = list
            .iter()
            .filter_map(Value::as_str)
            .filter(|id| !id.is_empty() && id.len() <= 128)
            .take(MAX_ARCHIVED_IDS)
            .map(str::to_owned)
            .collect();
        if ids.is_empty() {
            continue;
        }
        match out.iter_mut().find(|(k, _)| *k == who) {
            Some((_, kept)) => {
                for id in ids {
                    if kept.len() < MAX_ARCHIVED_IDS && !kept.contains(&id) {
                        kept.push(id);
                    }
                }
            }
            None => out.push((who, ids)),
        }
    }
    out.truncate(MAX_ARCHIVED_LISTS);
    out
}

/// Keeps what was found here. What is kept here already stays.
pub fn take_over(store: &Store, found: &Found, from: &Path) -> Report {
    let mut taken = Vec::new();
    let mut failed = None;
    match &found.identity {
        Some(Ok(identity)) => match store.save_identity(identity) {
            Ok(()) => taken.push(Taken::Identity),
            Err(why) => failed = Some(why),
        },
        Some(Err(why)) => failed = Some(why.clone()),
        None => {}
    }
    // Servers are another person's without the identity they were used
    // with: only with it.
    if taken.contains(&Taken::Identity) {
        match take_servers(store, found) {
            Ok(more) => taken.extend(more),
            Err(why) => failed = failed.or(Some(why)),
        }
    }
    if let Some(web) = &found.settings {
        let prefs = prefs_from(web, store.prefs());
        let gate = gate_from(web, store.gate());
        if store.save_prefs(&prefs).is_ok() && store.save_gate(gate).is_ok() {
            taken.push(Taken::Settings);
        }
    }
    if !found.contacts.is_empty()
        && store.contacts().is_ok_and(|here| here.is_empty())
        && let Err(why) = store.save_contacts(&found.contacts)
    {
        log::warn!("the contacts were not taken over: {why}");
    }
    // The conversations put away there wait for their server's first
    // `ready`, and are put away once (`Store::take_old_archive`).
    let _ = store.save_old_archive(&found.archived);
    let (sounds_left, sounds_failed) = take_sounds(store, found, &mut taken);
    Report {
        from: from.to_owned(),
        sealed: found.sealed.clone(),
        taken,
        failed,
        sounds_left,
        sounds_failed,
    }
}

/// The servers of the desktop app with the keys they had, and one's
/// picture: what goes with an identity.
fn take_servers(store: &Store, found: &Found) -> Result<Vec<Taken>, String> {
    let mut taken = Vec::new();
    let names = |address: &str| {
        found
            .servers
            .iter()
            .find(|(a, _)| a == address)
            .map(|(_, n)| n.clone())
            .unwrap_or_default()
    };
    let known: Vec<crate::store::Saved> = found
        .pins
        .iter()
        .map(|(address, id)| crate::store::Saved {
            address: address.clone(),
            server_id: id.clone(),
            name: names(address),
            by_key: found.by_key.contains(address),
        })
        .collect();
    let servers = store.take_over_servers(&found.servers, &known, found.active.as_deref())?;
    if servers > 0 {
        taken.push(Taken::Servers(servers));
    }
    if let Some(avatar) = &found.avatar
        && store.save_avatar(None, Some(avatar)).is_ok()
    {
        taken.push(Taken::Picture);
    }
    Ok(taken)
}

/// The identity the desktop app at `from` keeps sealed came along as a
/// file: what goes with it.
pub fn servers_after(store: &Store, from: &Path) -> Vec<Taken> {
    let taken = find(from).and_then(|found| take_servers(store, &found));
    taken.unwrap_or_else(|why| {
        log::warn!("the desktop app's servers were not taken over: {why}");
        Vec::new()
    })
}

/// Keeps one's own sounds of the desktop app among those kept here, as
/// many as fit and as each reads. Returns how many were not taken, and
/// why the database could not be read, if it could not.
fn take_sounds(store: &Store, found: &Found, taken: &mut Vec<Taken>) -> (usize, Option<String>) {
    let sounds = match &found.sounds {
        None => return (0, None),
        Some(Err(why)) => return (0, Some(why.clone())),
        Some(Ok(sounds)) => sounds,
    };
    let mut left = sounds.unreadable;
    let mut kept = 0usize;
    for sound in &sounds.sounds {
        let name = if sound.name.is_empty() {
            crate::ui::i18n::t("people.sound.defaultName")
        } else {
            sound.name.clone()
        };
        let colour = if is_colour(&sound.color) {
            sound.color.as_str()
        } else {
            DEFAULT_COLOUR
        };
        // The store holds at most what it holds, takes what it takes of
        // a file and decodes it as it does any other sound.
        match store.add_own_sound(&sound.file, &name, colour) {
            Ok(_) => kept += 1,
            Err(_) => left += 1,
        }
    }
    if kept > 0 {
        taken.push(Taken::Sounds(kept));
    }
    (left, None)
}

/// The colour a sound gets when the desktop app's is not one.
const DEFAULT_COLOUR: &str = "#b4553d";

/// `#rrggbb`, as a sound's colour is written.
fn is_colour(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// A value of Chromium's `localStorage`: a byte that says how it is
/// written (1: Latin-1, 0: UTF-16, little-endian), then the text.
fn text(raw: &[u8]) -> Option<String> {
    match raw.split_first()? {
        (1, rest) => Some(rest.iter().map(|&b| char::from(b)).collect()),
        (0, rest) if rest.len() % 2 == 0 => {
            let units: Vec<u16> = rest
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16(&units).ok()
        }
        _ => None,
    }
}

/// Whose the identity is that the desktop app keeps sealed, where it no
/// longer keeps it as it is as well (`keyring.svelte.ts`).
fn sealed_for_the_app(kept: &Value) -> Option<Sealed> {
    if kept.get("secret").is_some() || !kept.get("sealed").is_some_and(Value::is_string) {
        return None;
    }
    let id = kept.get("pub").and_then(Value::as_str)?;
    let name = kept.get("name").and_then(Value::as_str).unwrap_or("");
    crate::store::is_key(id).then(|| Sealed {
        id: id.to_owned(),
        name: crate::store::saved_name(name.trim()),
    })
}

/// The identity the web client keeps (`identity.ts`): the secret seed in
/// hex, and a name.
fn identity(kept: &Value) -> Result<Identity, String> {
    let secret = kept
        .get("secret")
        .and_then(Value::as_str)
        .filter(|s| is_key(s))
        .ok_or("the identity it keeps is damaged")?;
    let name = kept.get("name").and_then(Value::as_str).unwrap_or("");
    let file = serde_json::json!({
        "type": "schatter-identity",
        "v": 1,
        "secret": secret,
        "name": name,
    });
    Identity::import(&file.to_string()).map_err(|e| e.to_string())
}

/// 64 hex digits, as keys are written.
fn is_key(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A server's address as the web client keeps it, as this program does.
fn address(base: &str) -> Option<String> {
    if base.len() > 300 || !(base.starts_with("https://") || base.starts_with("http://")) {
        return None;
    }
    crate::store::canonical(base).ok()
}

/// One's picture: a `data:` URL of a PNG, JPEG or GIF, at most as large as
/// this program keeps one.
fn picture(url: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    let rest = url.strip_prefix("data:")?;
    let (mime, data) = rest.split_once(";base64,")?;
    if !matches!(mime, "image/png" | "image/jpeg" | "image/gif") || data.len() > 2 << 20 {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    (bytes.len() <= 1 << 20 && crate::fetch::mime_of(&bytes, "") == mime).then_some(bytes)
}

/// The web client's settings (`settings.svelte.ts`) where they mean the
/// same here, over `base`; held to their ranges afterwards.
pub fn prefs_from(web: &Value, base: Prefs) -> Prefs {
    let mut p = base;
    let text = |k: &str| web.get(k).and_then(Value::as_str).map(str::to_owned);
    let flag = |k: &str| web.get(k).and_then(Value::as_bool);
    let number = |k: &str| web.get(k).and_then(Value::as_f64);
    if let Some(v) = text("theme") {
        p.theme = v;
    }
    if let Some(a) = web.get("accent") {
        p.accent = match (
            a.get("hue").and_then(Value::as_f64),
            a.get("chroma").and_then(Value::as_f64),
        ) {
            (Some(hue), Some(chroma)) => Some(crate::store::Accent {
                hue: hue as f32,
                chroma: chroma as f32,
            }),
            _ => None,
        };
    }
    if let Some(v) = text("language") {
        p.language = v;
    }
    for (key, slot) in [
        ("sounds", &mut p.sounds),
        ("faces", &mut p.faces),
        ("lessMotion", &mut p.less_motion),
        ("bannerFolded", &mut p.banner_folded),
        ("notifications", &mut p.notifications),
        ("notifyPreview", &mut p.notify_preview),
        ("joinMuted", &mut p.join_muted),
        ("echoCancellation", &mut p.echo_cancellation),
        ("stripLocation", &mut p.strip_location),
    ] {
        if let Some(v) = flag(key) {
            *slot = v;
        }
    }
    if let Some(v) = flag("membersFolded") {
        p.members_open = !v;
    }
    if let Some(v) = number("cueVolume") {
        p.cue_volume = v as f32;
    }
    if let Some(v) = number("soundVolume") {
        p.sound_volume = v as f32;
    }
    for (key, map) in [
        ("volumes", &mut p.volumes),
        ("screenVolumes", &mut p.screen_volumes),
    ] {
        if let Some(Value::Object(kept)) = web.get(key) {
            for (user, v) in kept.iter().take(1024) {
                if let Some(v) = v.as_f64() {
                    map.insert(user.clone(), v as f32);
                }
            }
        }
    }
    if let Some(v) = text("mode") {
        p.push_to_talk = v == "ptt";
    }
    if let Some(key) = text("pttKey").as_deref().and_then(key_name) {
        p.ptt_key = key;
    }
    if let Some(Value::Bool(on)) = web.get("pttElsewhere") {
        p.ptt_elsewhere = *on;
    }
    if let Some(keys) = web.get("desktopKeys") {
        let key = |k: &str| keys.get(k).and_then(Value::as_str).map(str::to_owned);
        p.global_mute = key("mute");
        p.global_deafen = key("deafen");
    }
    if let Some(v) = text("inputDevice") {
        p.input_device = v;
    }
    if let Some(v) = text("screenHint") {
        p.screen_hint = v;
    }
    if let Some(v) = text("screenRes") {
        p.screen_res = v;
    }
    let whole = |k: &str| {
        web.get(k)
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
    };
    if let Some(v) = whole("screenFps") {
        p.screen_fps = v;
    }
    if let Some(v) = whole("screenGameFps") {
        p.screen_game_fps = v;
    }
    if let Some(v) = whole("screenMbit") {
        p.screen_mbit = v;
    }
    p.sane()
}

/// The voice settings of the web client that the voice gate has:
/// whether the microphone is open always, noise suppression, the
/// automatic level and how long the gate stays open. Its threshold in
/// dBFS is not taken: the gate here opens on a voice as well as a level.
pub fn gate_from(web: &Value, base: schatter_gate::Settings) -> schatter_gate::Settings {
    let mut s = base;
    match web.get("mode").and_then(Value::as_str) {
        Some("open") => s.mode = schatter_gate::Mode::Always,
        Some("vad" | "ptt") => s.mode = schatter_gate::Mode::Voice,
        _ => {}
    }
    if let Some(v) = web.get("noiseSuppression").and_then(Value::as_bool) {
        s.clean = v;
    }
    if let Some(v) = web.get("autoGainControl").and_then(Value::as_bool) {
        s.level = v;
    }
    if let Some(v) = web.get("gateHold").and_then(Value::as_u64) {
        s.hold_ms = u16::try_from(v).unwrap_or(schatter_gate::MAX_HOLD_MS);
    }
    schatter_gate::Settings::unpack(s.pack())
}

/// A key as the web client names it (`KeyboardEvent.code`), as this
/// program does (`ui::settings::key_name`), where the two can be the same:
/// letters, digits, F-keys and the keys of the US layout's punctuation.
fn key_name(code: &str) -> Option<String> {
    if let Some(c) = code.strip_prefix("Key").filter(|c| c.len() == 1) {
        let c = c.chars().next()?;
        return c
            .is_ascii_uppercase()
            .then(|| c.to_ascii_lowercase().to_string());
    }
    if let Some(d) = code.strip_prefix("Digit").filter(|d| d.len() == 1) {
        return d.bytes().all(|b| b.is_ascii_digit()).then(|| d.to_owned());
    }
    if let Some(n) = code.strip_prefix('F').and_then(|n| n.parse::<u8>().ok())
        && (1..=24).contains(&n)
    {
        return Some(format!("f{n}"));
    }
    let name = match code {
        "Backquote" => "`",
        "Minus" => "-",
        "Equal" => "=",
        "BracketLeft" => "[",
        "BracketRight" => "]",
        "Backslash" => "\\",
        "Semicolon" => ";",
        "Quote" => "'",
        "Comma" => ",",
        "Period" => ".",
        "Slash" => "/",
        "Space" => "space",
        // A modifier alone, as the web client can keep it.
        "ShiftLeft" => "shiftleft",
        "ShiftRight" => "shiftright",
        "ControlLeft" => "controlleft",
        "ControlRight" => "controlright",
        "AltLeft" => "altleft",
        "AltRight" => "altright",
        "MetaLeft" => "superleft",
        "MetaRight" => "superright",
        "CapsLock" => "capslock",
        "Tab" => "tab",
        "Insert" => "insert",
        "Home" => "home",
        "End" => "end",
        "PageUp" => "pageup",
        "PageDown" => "pagedown",
        _ => return None,
    };
    Some(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("schatter-migrate-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The desktop app's folders the tests have: written by Electron 44
    /// (the desktop app's), from a page at `app://schatter` that kept
    /// what the web client keeps. `fresh`: one start, all in the log.
    /// `compacted`: a second start that changed and removed things, after
    /// which the first start's log is a table (Snappy-compressed).
    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/electron")
            .join(name)
    }

    /// A copy of a fixture, to damage.
    fn copy(name: &str, to: &Path) -> PathBuf {
        let from = fixture(name).join("Local Storage/leveldb");
        let db = to.join("Local Storage/leveldb");
        std::fs::create_dir_all(&db).unwrap();
        for entry in std::fs::read_dir(&from).unwrap() {
            let entry = entry.unwrap();
            std::fs::copy(entry.path(), db.join(entry.file_name())).unwrap();
        }
        db
    }

    fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                out.extend(files(&path));
            } else {
                out.push((path.clone(), std::fs::read(&path).unwrap()));
            }
        }
        out.sort();
        out
    }

    const SECRET: &str = "1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f";

    fn page_value(name: &str, json: &str) -> (Vec<u8>, Vec<u8>) {
        let mut key = ORIGIN_PREFIX.to_vec();
        key.push(1);
        key.extend_from_slice(name.as_bytes());
        let mut value = vec![1];
        value.extend_from_slice(json.as_bytes());
        (key, value)
    }

    // As the page keeps them, through Chromium's own file to the one here.
    #[test]
    fn contacts_are_taken_over_into_their_own_file() {
        let ada = "ef".repeat(32);
        let (key, value) = page_value(
            "schatter.contacts",
            &format!(r#"{{"short":"Eve","{ada}":"Ada"}}"#),
        );
        let from = scratch("contacts-from");
        std::fs::create_dir_all(from.join("Local Storage")).unwrap();
        std::fs::rename(
            crate::leveldb::tests::database_of("contacts", &key, &value),
            from.join("Local Storage/leveldb"),
        )
        .unwrap();
        let here = scratch("contacts-here");
        let store = Store::at(&here).unwrap();
        let found = find(&from).unwrap();
        take_over(&store, &found, &from);
        let taken = [(ada, "Ada".to_owned())].into();
        assert_eq!(store.contacts().unwrap(), taken);
        assert!(here.join("contacts.json").is_file());
        // Who is kept here already stays.
        let own = [("ab".repeat(32), "Bea".to_owned())].into();
        store.save_contacts(&own).unwrap();
        take_over(&store, &found, &from);
        assert_eq!(store.contacts().unwrap(), own);
        let _ = std::fs::remove_dir_all(&here);
        let _ = std::fs::remove_dir_all(&from);
    }

    // The lists of conversations a browser put away (`moveArchive`): by
    // the server's key or its address, texts only, bounded.
    #[test]
    fn conversations_put_away_in_the_page_are_read() {
        let id = "ab".repeat(32);
        let long = "x".repeat(129);
        let many: Vec<String> = (0..5000).map(|i| format!("c{i}")).collect();
        let entries: std::collections::BTreeMap<_, _> = [
            page_value(
                &format!("schatter.archived.{id}"),
                r#"["a","b",3,null,"a",""]"#,
            ),
            page_value(
                "schatter.archived.https://Chat.Example.org/",
                &serde_json::to_string(&[&long, "c"]).unwrap(),
            ),
            page_value(
                "schatter.archived.https://big.example",
                &serde_json::to_string(&many).unwrap(),
            ),
            page_value("schatter.archived.not an address", r#"["a"]"#),
            page_value("schatter.archived.https://obj.example", r#"{"a":1}"#),
            page_value("schatter.archived.https://bad.example", "not json"),
            page_value("schatter.archived.https://empty.example", "[]"),
            page_value("schatter.settings", r#"["no"]"#),
        ]
        .into_iter()
        .collect();
        let lists = archived_lists(&entries);
        let by = |k: &str| lists.iter().find(|(a, _)| a == k).map(|(_, l)| l.clone());
        assert_eq!(
            by(&id),
            Some(vec!["a".to_owned(), "b".to_owned(), "a".to_owned()])
        );
        assert_eq!(by("https://chat.example.org"), Some(vec!["c".to_owned()]));
        assert_eq!(
            by("https://big.example").map(|l| l.len()),
            Some(MAX_ARCHIVED_IDS)
        );
        assert_eq!(lists.len(), 3, "{lists:?}");
        // Kept here, taken once.
        let dir = scratch("archived-kept");
        let store = Store::at(&dir).unwrap();
        store.save_old_archive(&lists).unwrap();
        let got = store.take_old_archive(&id, "https://chat.example.org");
        assert_eq!(got, ["a", "b", "c"]);
        assert!(
            store
                .take_old_archive(&id, "https://chat.example.org")
                .is_empty()
        );
    }

    #[test]
    fn what_electron_wrote_is_read() {
        let fresh = find(&fixture("fresh")).unwrap();
        let id = fresh.identity.unwrap().unwrap();
        assert_eq!(id.name, "Mo");
        assert_eq!(id.id(), Identity::import(&serde_json::json!({"type": "schatter-identity", "v": 1, "secret": SECRET, "name": ""}).to_string()).unwrap().id());
        // The second name is not Latin-1: it is kept as UTF-16.
        assert_eq!(
            fresh.servers,
            vec![
                ("https://chat.example.org".to_owned(), "Ex".to_owned()),
                ("http://127.0.0.1:4747".to_owned(), "Lokal ✓".to_owned()),
            ]
        );
        assert_eq!(
            fresh.pins,
            vec![("https://chat.example.org".to_owned(), "ab".repeat(32))]
        );
        assert_eq!(fresh.active, None);
        assert_eq!(fresh.settings.as_ref().unwrap()["theme"], "plum");
        assert!(fresh.avatar.is_none());

        let compacted = find(&fixture("compacted")).unwrap();
        assert_eq!(compacted.identity.unwrap().unwrap().id(), id.id());
        assert_eq!(compacted.servers, fresh.servers);
        // Changed on the second start: the newer write wins.
        assert_eq!(compacted.settings.as_ref().unwrap()["theme"], "tide");
        assert_eq!(
            compacted.active.as_deref(),
            Some("https://chat.example.org")
        );
        assert_eq!(&compacted.avatar.unwrap()[..8], b"\x89PNG\r\n\x1a\n");
        // Removed on the second start, and a large value from the table.
        let entries = crate::leveldb::read(
            &fixture("compacted").join("Local Storage/leveldb"),
            ORIGIN_PREFIX,
            crate::leveldb::Limits::default(),
        )
        .unwrap();
        let key = |k: &str| [ORIGIN_PREFIX, b"\x01", k.as_bytes()].concat();
        assert!(!entries.contains_key(&key("gone")));
        let big = text(&entries[&key("big")]).unwrap();
        assert_eq!(big.len(), 300_004);
        assert!(big.starts_with("zyxzyx") && big.ends_with("zyxende"));
    }

    /// `sealed`: what the desktop app keeps once the system's keyring has
    /// the key. It is said whose it is, nobody's servers are taken, and
    /// with the identity out of a file they come along.
    #[test]
    fn a_sealed_identity_is_named_and_its_servers_wait_for_it() {
        let own = Identity::from_secret_hex(SECRET, "Olivia").unwrap();
        let from = fixture("sealed");
        let found = find(&from).unwrap();
        assert!(found.identity.is_none());
        let sealed = Sealed {
            id: own.id().to_owned(),
            name: "Olivia".into(),
        };
        assert_eq!(found.sealed, Some(sealed.clone()));
        let dir = scratch("sealed");
        let store = Store::at(&dir).unwrap();
        let report = take_over(&store, &found, &from);
        assert_eq!(report.sealed, Some(sealed));
        assert_eq!((report.failed, report.taken), (None, Vec::new()));
        assert!(!store.has_identity() && store.list().is_empty());
        store.replace_identity(&own).unwrap();
        assert_eq!(servers_after(&store, &from), [Taken::Servers(2)]);
        let quay = "https://quay.example.org";
        assert_eq!(store.list()[0], (quay.to_owned(), "Quay".to_owned()));
        assert_eq!(store.pin(quay).unwrap(), Some("ab".repeat(32)));
        assert_eq!(store.active().as_deref(), Some(quay));
        let _ = std::fs::remove_dir_all(&dir);
        // While the plain key is there as well, it is taken as before; what
        // says it is sealed and not whose is no identity.
        let both = serde_json::json!({ "secret": SECRET, "sealed": "djEx", "pub": own.id() });
        assert_eq!(sealed_for_the_app(&both), None);
        assert_eq!(identity(&both).unwrap().id(), own.id());
        for odd in [
            serde_json::json!({ "sealed": "djEx" }),
            serde_json::json!({ "sealed": 7, "pub": own.id() }),
            serde_json::json!({ "sealed": "djEx", "pub": "../x" }),
        ] {
            assert_eq!(sealed_for_the_app(&odd), None);
            assert!(identity(&odd).is_err());
        }
    }

    /// A server the desktop app let in on its key's word is held to that
    /// key's word here too.
    #[test]
    fn whose_word_a_server_was_let_in_on_comes_along() {
        let dir = scratch("by-key");
        let store = Store::at(&dir).unwrap();
        let [own, usual] = ["https://10.0.0.7", "https://chat.example.org"].map(str::to_owned);
        let found = Found {
            pins: vec![
                (own.clone(), "ab".repeat(32)),
                (usual.clone(), "cd".repeat(32)),
            ],
            by_key: vec![own.clone()],
            ..Found::default()
        };
        take_servers(&store, &found).unwrap();
        assert!(store.by_key(&own) && !store.by_key(&usual));
        assert_eq!(store.pin(&usual).unwrap(), Some("cd".repeat(32)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn it_is_taken_over_and_the_desktop_apps_folder_is_left_as_it_was() {
        let here = scratch("taken");
        let from = scratch("from");
        copy("compacted", &from);
        let before = files(&from);
        let store = Store::at(&here.join("native")).unwrap();
        let found = find(&from).unwrap();
        let report = take_over(&store, &found, &from);
        assert_eq!(
            report.taken,
            vec![
                Taken::Identity,
                Taken::Servers(2),
                Taken::Picture,
                Taken::Settings
            ]
        );
        assert_eq!(report.failed, None);
        assert_eq!(files(&from), before, "the desktop app's folder changed");
        let id = store.identity("").unwrap();
        assert_eq!(id.name, "Mo");
        // A name is kept with the server's key: the one without a pin is
        // in the rail, and has its name again once it is reached.
        assert_eq!(
            store.list(),
            vec![
                ("https://chat.example.org".to_owned(), "Ex".to_owned()),
                ("http://127.0.0.1:4747".to_owned(), String::new()),
            ]
        );
        assert_eq!(
            store.pin("https://chat.example.org").unwrap(),
            Some("ab".repeat(32))
        );
        assert_eq!(store.pin("http://127.0.0.1:4747").unwrap(), None);
        assert_eq!(store.active().as_deref(), Some("https://chat.example.org"));
        let prefs = store.prefs();
        assert_eq!(prefs.theme, "tide");
        assert_eq!(prefs.language, "de");
        assert!(prefs.push_to_talk);
        assert_eq!(prefs.ptt_key, "v");
        assert!(!prefs.members_open);
        assert_eq!(prefs.cue_volume, 0.25);
        assert_eq!(prefs.accent.map(|a| a.hue), Some(200.0));
        assert!(store.avatar(None).is_some());
        let _ = std::fs::remove_dir_all(&here);
        let _ = std::fs::remove_dir_all(&from);
    }

    /// A copy of a folder, to damage or to read from.
    fn copy_tree(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.path().is_dir() {
                copy_tree(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    /// What a desktop app that kept sounds left: `fresh`, and the
    /// IndexedDB Chromium wrote for four sounds put into the page's store
    /// (two of sound, one whose file is no sound, one deleted again).
    fn with_sounds(name: &str) -> PathBuf {
        let from = scratch(name);
        copy_tree(&fixture("fresh"), &from);
        copy_tree(&fixture("idb"), &from);
        from
    }

    #[test]
    fn the_sounds_of_the_soundboard_are_taken_over_and_what_is_no_sound_is_said() {
        let here = scratch("sounds-here");
        let from = with_sounds("sounds-from");
        let before = files(&from);
        let store = Store::at(&here.join("native")).unwrap();
        let found = find(&from).unwrap();
        let report = take_over(&store, &found, &from);
        assert!(
            report.taken.contains(&Taken::Sounds(2)),
            "{:?}",
            report.taken
        );
        // The one whose file was no sound is left, and said; the deleted
        // one never was there.
        assert_eq!(report.sounds_left, 1);
        assert_eq!(report.sounds_failed, None);
        assert_eq!(files(&from), before, "the desktop app's folder changed");
        let own = store.own_sounds();
        assert_eq!(
            own.iter()
                .map(|s| (s.name.as_str(), s.color.as_str()))
                .collect::<Vec<_>>(),
            [("Ping", "#e5484d"), ("Dönk ✓", "#30a46c")]
        );
        // They are files of this program's own, the bytes the web client
        // had kept.
        let kept = std::fs::read(store.own_sound_path(&own[0])).unwrap();
        let theirs =
            std::fs::read(from.join("IndexedDB/app_schatter_0.indexeddb.blob/1/00/2")).unwrap();
        assert_eq!(kept, theirs);
        assert!(crate::sounds::decode(&kept).is_ok());
        let _ = std::fs::remove_dir_all(&here);
        let _ = std::fs::remove_dir_all(&from);
    }

    #[test]
    fn no_more_sounds_are_taken_than_fit_and_the_rest_is_counted() {
        let here = scratch("sounds-full");
        let from = with_sounds("sounds-full-from");
        let store = Store::at(&here.join("native")).unwrap();
        // Room for one only.
        let wav =
            std::fs::read(from.join("IndexedDB/app_schatter_0.indexeddb.blob/1/00/2")).unwrap();
        let tmp = here.join("one.wav");
        std::fs::write(&tmp, wav).unwrap();
        for n in 0..crate::store::MAX_OWN_SOUNDS - 1 {
            store
                .add_own_sound(&tmp, &format!("s{n}"), "#b4553d")
                .unwrap();
        }
        let found = find(&from).unwrap();
        let report = take_over(&store, &found, &from);
        assert!(report.taken.contains(&Taken::Sounds(1)));
        assert_eq!(report.sounds_left, 2, "one that did not fit, one no sound");
        assert_eq!(store.own_sounds().len(), crate::store::MAX_OWN_SOUNDS);
        let _ = std::fs::remove_dir_all(&here);
        let _ = std::fs::remove_dir_all(&from);
    }

    #[test]
    fn sounds_that_do_not_read_are_said_and_the_rest_is_taken_all_the_same() {
        let here = scratch("sounds-damaged");
        let from = with_sounds("sounds-damaged-from");
        // The database is damaged: the sounds are not taken, and why is
        // said; the identity and the rest still are.
        let log = from.join("IndexedDB/app_schatter_0.indexeddb.leveldb/000003.log");
        let mut bytes = std::fs::read(&log).unwrap();
        let at = bytes.len() / 2;
        bytes[at] ^= 0xff;
        std::fs::write(&log, bytes).unwrap();
        let store = Store::at(&here.join("native")).unwrap();
        let found = find(&from).unwrap();
        let report = take_over(&store, &found, &from);
        assert!(report.sounds_failed.is_some());
        assert!(report.taken.contains(&Taken::Identity));
        assert!(store.own_sounds().is_empty());
        let _ = std::fs::remove_dir_all(&here);
        let _ = std::fs::remove_dir_all(&from);
    }

    #[test]
    fn a_desktop_app_with_no_sounds_has_nothing_to_say_of_them() {
        let here = scratch("sounds-none");
        let from = scratch("sounds-none-from");
        copy("fresh", &from);
        let store = Store::at(&here.join("native")).unwrap();
        let report = take_over(&store, &find(&from).unwrap(), &from);
        assert_eq!(report.sounds_left, 0);
        assert_eq!(report.sounds_failed, None);
        assert!(!report.taken.iter().any(|t| matches!(t, Taken::Sounds(_))));
        let _ = std::fs::remove_dir_all(&here);
        let _ = std::fs::remove_dir_all(&from);
    }

    #[test]
    fn settings_are_held_to_what_they_may_be_here() {
        let web = serde_json::json!({
            "theme": "no such theme", "language": "xx", "cueVolume": 99, "mode": "open",
            "gateHold": 100000, "pttKey": "Backquote", "screenFps": 7, "screenMbit": 12,
            "volumes": {"short": 1, ("ef".repeat(32)): 5},
            "noiseSuppression": false, "pttElsewhere": true, "desktopKeys": {"mute": "Control+Alt+M", "deafen": null},
        });
        let p = prefs_from(&web, Prefs::default());
        assert_eq!(
            (p.theme.as_str(), p.language.as_str()),
            ("system", "system")
        );
        assert_eq!(p.cue_volume, 1.0);
        assert_eq!(p.ptt_key, "`");
        assert!(p.ptt_elsewhere);
        // Off unless it was switched on, and nothing but a yes does that.
        for odd in [
            serde_json::json!({}),
            serde_json::json!({"pttElsewhere": "true"}),
        ] {
            assert!(!prefs_from(&odd, Prefs::default()).ptt_elsewhere);
        }
        assert_eq!((p.screen_fps, p.screen_mbit), (30, 12));
        assert_eq!(p.volumes.len(), 1);
        assert_eq!(p.volumes.values().next(), Some(&2.0));
        assert_eq!(p.global_mute.as_deref(), Some("Control+Alt+M"));
        assert!(!p.push_to_talk);
        let g = gate_from(&web, schatter_gate::Settings::default());
        assert_eq!(g.mode, schatter_gate::Mode::Always);
        assert_eq!(g.hold_ms, schatter_gate::MAX_HOLD_MS);
        assert!(!g.clean);
        for (code, name) in [
            ("KeyQ", Some("q")),
            ("Digit7", Some("7")),
            ("F13", Some("f13")),
            ("Quote", Some("'")),
            // A modifier alone, or Caps Lock, can be the key to talk now.
            ("ShiftLeft", Some("shiftleft")),
            ("ControlRight", Some("controlright")),
            ("MetaLeft", Some("superleft")),
            ("CapsLock", Some("capslock")),
            ("Fn", None),
            ("Keyq", None),
            ("F99", None),
        ] {
            assert_eq!(key_name(code).as_deref(), name, "{code}");
        }
    }

    /// The fixture's log with `edit` done to its bytes.
    fn damaged_log(name: &str, edit: impl FnOnce(&mut Vec<u8>)) -> Result<Found, String> {
        let from = scratch(name);
        let db = copy("fresh", &from);
        let log = db.join("000003.log");
        let mut data = std::fs::read(&log).unwrap();
        edit(&mut data);
        std::fs::write(&log, data).unwrap();
        let r = find(&from);
        let _ = std::fs::remove_dir_all(&from);
        r
    }

    #[test]
    fn a_damaged_or_hostile_database_is_an_error_and_never_a_panic() {
        // A byte changed inside a record: its checksum no longer holds.
        let r = damaged_log("flipped", |d| d[100] ^= 0x40);
        assert!(r.is_err());
        // Cut short in the middle of the last record: what is whole is
        // read, as LevelDB reads a log a crash cut short.
        let r = damaged_log("cut", |d| d.truncate(d.len() - 10));
        assert!(r.is_ok());
        // Every length and every byte at random: an error or a result.
        let mut seed = 0x1234_5678_u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for round in 0..200 {
            let (at, byte) = (next() as usize, next() as u8);
            let _ = damaged_log(&format!("random{round}"), |d| {
                let at = at % d.len();
                d[at] = byte;
            });
        }
        // The same with the table of the compacted one.
        let from = scratch("table");
        let db = copy("compacted", &from);
        let table = db.join("000003.ldb");
        let good = std::fs::read(&table).unwrap();
        for round in 0..300 {
            let mut data = good.clone();
            let at = next() as usize % data.len();
            data[at] = next() as u8;
            if round % 7 == 0 {
                data.truncate(next() as usize % good.len());
            }
            std::fs::write(&table, &data).unwrap();
            let _ = find(&from);
        }
        // A manifest that names a table that is not there.
        std::fs::remove_file(&table).unwrap();
        assert!(find(&from).is_err());
        // CURRENT that names something else.
        std::fs::write(db.join("CURRENT"), b"../../etc/passwd\n").unwrap();
        assert!(find(&from).is_err());
        let _ = std::fs::remove_dir_all(&from);
        // No database at all.
        let empty = scratch("empty");
        std::fs::create_dir_all(empty.join("Local Storage/leveldb")).unwrap();
        assert!(find(&empty).is_err());
        let _ = std::fs::remove_dir_all(&empty);
    }

    #[test]
    fn reading_has_an_end() {
        let from = scratch("large");
        let db = copy("fresh", &from);
        let limits = crate::leveldb::Limits {
            file: 512,
            ..Default::default()
        };
        assert_eq!(
            crate::leveldb::read(&db, ORIGIN_PREFIX, limits).err(),
            Some(crate::leveldb::Error::TooLarge("a file"))
        );
        let limits = crate::leveldb::Limits {
            keys: 2,
            ..Default::default()
        };
        assert_eq!(
            crate::leveldb::read(&db, ORIGIN_PREFIX, limits).err(),
            Some(crate::leveldb::Error::TooLarge("the number of keys"))
        );
        // A log that is a pipe (or anything not a plain file) is not opened.
        #[cfg(unix)]
        {
            let log = db.join("000003.log");
            std::fs::remove_file(&log).unwrap();
            let made = std::process::Command::new("mkfifo").arg(&log).status();
            if made.is_ok_and(|s| s.success()) {
                assert!(find(&from).is_err());
            }
        }
        let _ = std::fs::remove_dir_all(&from);
    }

    #[test]
    fn a_damaged_identity_is_said_and_nothing_else_of_that_person_is_taken() {
        let here = scratch("bad-identity");
        let store = Store::at(&here).unwrap();
        let found = Found {
            identity: Some(identity(&serde_json::json!({"secret": "nothex"}))),
            servers: vec![("https://chat.example.org".into(), String::new())],
            ..Found::default()
        };
        let report = take_over(&store, &found, &here);
        assert!(report.failed.is_some());
        assert!(report.taken.is_empty());
        assert!(store.list().is_empty());
        let _ = std::fs::remove_dir_all(&here);
    }

    #[test]
    fn values_are_read_as_chromium_writes_them() {
        assert_eq!(text(b"\x01caf\xe9").as_deref(), Some("café"));
        assert_eq!(text(b"\x00a\x00\x13\x27").as_deref(), Some("a✓"));
        assert_eq!(text(b"\x00a"), None);
        assert_eq!(text(b"\x00\x00\xd8"), None);
        assert_eq!(text(b"\x02x"), None);
        assert_eq!(text(b""), None);
        assert!(picture("data:image/png;base64,AAAA").is_none());
        assert!(picture("data:text/html;base64,PGI+").is_none());
        assert!(picture("https://elsewhere/x.png").is_none());
    }
}
