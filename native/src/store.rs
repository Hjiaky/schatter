//! What is kept between runs: who the user is, which servers they use,
//! what of their microphone is sent and how the window is set up. Small
//! files in a directory of the user's own, written so that nobody else on
//! the machine can read the key.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use schatter_core::{Identity, Pins};
use schatter_gate::{Mode, Settings};
use serde::{Deserialize, Serialize};

mod seal;
pub use seal::{Keeping, Shut};

/// A server this client has been to, and the key it had there: a server
/// is its key, and one that answers at this address with another is
/// refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    /// As [`canonical`] writes it.
    pub address: String,
    pub server_id: String,
    #[serde(default)]
    pub name: String,
    /// It was let in on that key's word for its certificate, which is then
    /// the only one that counts (`Options::by_key`).
    #[serde(default)]
    pub by_key: bool,
}

/// `server.json`: every server ever reached with its key, the servers in
/// the rail, in their order, and which one was looked at last.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Servers {
    /// Before there was a list: the one server to go to.
    #[serde(default)]
    last: Option<String>,
    #[serde(default)]
    known: Vec<Saved>,
    /// `None` in a file from before the list: then it is `last`.
    #[serde(default)]
    list: Option<Vec<String>>,
    #[serde(default)]
    active: Option<String>,
    /// Which identity goes to a server of the rail, by its address, where
    /// it is not the first (`identity.json`): the key of one of
    /// `identities/`.
    #[serde(default)]
    who: BTreeMap<String, String>,
}

impl Servers {
    /// As it is written: names cut to what is shown, what cannot be ours
    /// left out, and no more than is kept.
    fn kept(&self) -> Servers {
        let fits = |s: &str| s.len() <= MAX_SAVED_FIELD;
        let mut known: Vec<Saved> = self
            .known
            .iter()
            .filter(|s| fits(&s.address) && fits(&s.server_id))
            .map(|s| Saved {
                address: s.address.clone(),
                server_id: s.server_id.clone(),
                name: saved_name(&s.name),
                by_key: s.by_key,
            })
            .collect();
        let over = known.len().saturating_sub(MAX_KNOWN);
        known.drain(..over);
        let mut list = self
            .list
            .as_ref()
            .map(|list| list.iter().filter(|a| fits(a)).cloned().collect::<Vec<_>>());
        if let Some(list) = &mut list {
            let over = list.len().saturating_sub(MAX_LIST);
            list.drain(..over);
        }
        let field = |a: &Option<String>| a.clone().filter(|a| fits(a));
        // Only for a server of the rail, and only a key.
        let rail = list.clone().unwrap_or_else(|| self.list());
        let who = self
            .who
            .iter()
            .filter(|(address, id)| rail.contains(address) && is_key(id))
            .map(|(a, id)| (a.clone(), id.clone()))
            .collect();
        Servers {
            last: field(&self.last),
            known,
            list,
            active: field(&self.active),
            who,
        }
    }

    fn list(&self) -> Vec<String> {
        match &self.list {
            Some(list) => list.clone(),
            None => self.last.iter().cloned().collect(),
        }
    }
}

/// Servers in the rail at most.
pub const MAX_LIST: usize = 32;

/// A server's name as it is kept: what it says of itself is not bounded,
/// and the window shows no more than this.
pub fn saved_name(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control())
        .take(MAX_SAVED_NAME)
        .collect()
}

/// `settings.json`: how this device is set up, as the web client's
/// settings are, where they mean the same here. Whatever the file says,
/// what is read is held to the ranges and lists below.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// A theme's id, or `system`.
    pub theme: String,
    /// An accent of one's own: hue in degrees, chroma.
    pub accent: Option<Accent>,
    /// `en`, `de` or `system`.
    pub language: String,
    /// Tones when people come and go in voice.
    pub sounds: bool,
    pub cue_volume: f32,
    /// A face where someone has no picture; else their initials.
    pub faces: bool,
    /// Nothing moves that need not: the faces stand still, nothing fades.
    pub less_motion: bool,
    pub banner_folded: bool,
    /// The direct messages, and those put away, folded in their list.
    pub dms_folded: bool,
    pub archive_folded: bool,
    pub sound_volume: f32,
    pub notifications: bool,
    pub notify_preview: bool,
    /// A notification also for a reaction to one's message.
    pub notify_reactions: bool,
    pub join_muted: bool,
    /// What the speakers play is taken out of the microphone.
    pub echo_cancellation: bool,
    /// The newest version of this program each server offered that was
    /// noticed, by server.
    pub noticed: BTreeMap<String, String>,
    /// How loud each voice is played, 0..2, by user.
    pub volumes: BTreeMap<String, f32>,
    pub screen_volumes: BTreeMap<String, f32>,
    /// Push to talk: only while the key is held is anything sent.
    pub push_to_talk: bool,
    /// The key for push to talk, as the window names keys (`settings::key_name`) (`` ` ``, `f8`, …).
    pub ptt_key: String,
    /// The key talks in a call also while another program is in front
    /// (`elsewhere.rs`).
    pub ptt_elsewhere: bool,
    /// Keys that work while other programs have the focus (Linux, X11).
    pub global_mute: Option<String>,
    pub global_deafen: Option<String>,
    /// Sound devices by name; empty is the system's default.
    pub input_device: String,
    pub output_device: String,
    /// `detail` (text and code) or `motion` (games and video).
    pub screen_hint: String,
    /// `720`, `1080`, `1440` or `source`.
    pub screen_res: String,
    pub screen_fps: u32,
    pub screen_game_fps: u32,
    /// Megabits a second; 0 is chosen from size and pictures a second.
    pub screen_mbit: u32,
    /// Shares are encoded by the graphics card, where it can (Linux:
    /// VA-API); by the processor otherwise.
    pub screen_gpu: bool,
    /// The camera's id, empty for the first there is; how many lines and
    /// pictures a second it gives; and whether its button shows its picture
    /// first, to its owner alone.
    pub camera_device: String,
    pub camera_res: String,
    pub camera_fps: u32,
    pub camera_preview: bool,
    /// What to share: `screen`, `monitor:<n>` or `window:<id>`.
    pub share_target: String,
    pub share_pointer: bool,
    pub share_sound: bool,
    /// The programs a share carries the sound of, by the names the sound
    /// system lists them under (Linux); `None` for every program.
    pub share_programs: Option<Vec<String>>,
    pub strip_location: bool,
    pub members_open: bool,
    /// The guests at the foot of the members are listed, not only counted.
    pub guests_open: bool,
    /// Emoji used last, newest first.
    pub emoji: Vec<String>,
    /// Closing the window keeps the program in the tray.
    pub tray: bool,
    /// The version of this program that last started here: one newer
    /// than it says what changed (`changelog.rs`).
    pub version_seen: String,
    /// What makes the window ask to be looked at while it is not in front.
    pub attention: Attention,
    /// How large the window draws what is in it, in half levels of the
    /// desktop app's zoom: 0 as it is, [`ZOOM_MIN`] to [`ZOOM_MAX`].
    pub zoom: i8,
}

/// The smallest and the largest zoom, in half levels: the desktop app's
/// levels -3 and 4.
pub const ZOOM_MIN: i8 = -6;
pub const ZOOM_MAX: i8 = 8;

/// By how much a zoom of `half_levels` enlarges: a level is a fifth more,
/// as in a browser.
pub fn zoom_factor(half_levels: i8) -> f32 {
    1.2f32.powf(f32::from(half_levels.clamp(ZOOM_MIN, ZOOM_MAX)) / 2.0)
}

/// The zoom a key leads to from `now`: one half level up or down, held to
/// its ends, or back to none.
pub fn zoom_step(now: i8, by: i8) -> i8 {
    match by {
        0 => 0,
        by => now.saturating_add(by.signum()).clamp(ZOOM_MIN, ZOOM_MAX),
    }
}

/// The events on which the taskbar entry blinks, as the web client's
/// settings have them (`client/src/lib/attention.ts`): someone coming into
/// the call, a direct message and a poke; the rest only if asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Attention {
    pub join: bool,
    pub dm: bool,
    pub poke: bool,
    pub stream: bool,
    pub leave: bool,
}

impl Default for Attention {
    fn default() -> Self {
        Self {
            join: true,
            dm: true,
            poke: true,
            stream: false,
            leave: false,
        }
    }
}

impl<'de> Deserialize<'de> for Attention {
    /// The switches as stored, whatever was stored: one that is not a
    /// boolean is its default, and so is everything that is not a set of
    /// switches; the rest of the settings are read all the same.
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let stored = serde_json::Value::deserialize(d)?;
        let mut out = Self::default();
        if let serde_json::Value::Object(given) = stored {
            let switch = |name: &str, to: &mut bool| {
                if let Some(serde_json::Value::Bool(on)) = given.get(name) {
                    *to = *on;
                }
            };
            switch("join", &mut out.join);
            switch("dm", &mut out.dm);
            switch("poke", &mut out.poke);
            switch("stream", &mut out.stream);
            switch("leave", &mut out.leave);
        }
        Ok(out)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Accent {
    pub hue: f32,
    pub chroma: f32,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            accent: None,
            language: "system".into(),
            sounds: true,
            cue_volume: 0.6,
            faces: true,
            less_motion: false,
            banner_folded: false,
            dms_folded: false,
            archive_folded: false,
            sound_volume: 0.6,
            notifications: false,
            notify_preview: true,
            notify_reactions: false,
            join_muted: false,
            echo_cancellation: true,
            noticed: BTreeMap::new(),
            volumes: BTreeMap::new(),
            screen_volumes: BTreeMap::new(),
            push_to_talk: false,
            ptt_key: "`".into(),
            ptt_elsewhere: false,
            global_mute: None,
            global_deafen: None,
            input_device: String::new(),
            output_device: String::new(),
            screen_hint: "detail".into(),
            screen_res: "1080".into(),
            screen_fps: 30,
            screen_game_fps: 60,
            screen_mbit: 0,
            screen_gpu: false,
            camera_device: String::new(),
            camera_res: "720".into(),
            camera_fps: 30,
            camera_preview: true,
            share_target: "screen".into(),
            share_pointer: true,
            share_sound: false,
            share_programs: None,
            strip_location: true,
            members_open: true,
            guests_open: false,
            emoji: Vec::new(),
            tray: true,
            attention: Attention::default(),
            zoom: 0,
            version_seen: String::new(),
        }
    }
}

/// One of this person's own sounds for the soundboard, kept on this
/// device as the web client keeps them in the browser.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OwnSound {
    pub id: String,
    pub name: String,
    pub color: String,
    /// The file's name in `sounds/`.
    pub file: String,
}

/// Sounds of one's own kept, at most.
pub const MAX_OWN_SOUNDS: usize = 64;

/// Why a sound could not be added to one's own: told apart, so that each
/// is said in its own words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnSoundError {
    /// No more fit.
    TooMany,
    /// Larger than a sound may be.
    TooLarge,
    /// The file is no sound.
    NotAudio,
    /// The file could not be read, or the copy not kept.
    Kept(String),
}

/// Voices whose volume is kept, at most.
const MAX_VOLUMES: usize = 512;
/// People saved as a contact, at most, as in the web client.
pub const MAX_CONTACTS: usize = 500;

/// Contacts out of what was stored, whatever was stored: someone whose name
/// does not read stays one without it.
pub fn contacts_of(stored: &serde_json::Value) -> BTreeMap<String, String> {
    let Some(stored) = stored.as_object() else {
        return BTreeMap::new();
    };
    stored
        .iter()
        .filter(|(id, _)| is_key(id))
        .take(MAX_CONTACTS)
        .map(|(id, name)| {
            let name = crate::names::of_contact(name.as_str().unwrap_or_default());
            (id.clone(), name)
        })
        .collect()
}

/// The name a contact was saved with, where they are called something else
/// now.
pub fn saved_as<'a>(
    contacts: &'a BTreeMap<String, String>,
    user: &str,
    now: &str,
) -> Option<&'a str> {
    contacts
        .get(user)
        .filter(|name| !name.is_empty() && **name != crate::names::of_contact(now))
        .map(String::as_str)
}

impl Prefs {
    /// The same settings, held to what they may be.
    pub fn sane(mut self) -> Self {
        let d = Self::default();
        let unit = |x: f32, max: f32, or: f32| if x.is_finite() { x.clamp(0.0, max) } else { or };
        let short = |s: &str, max: usize| s.chars().take(max).collect::<String>();
        if !(self.theme == "system"
            || crate::ui::theme::THEMES
                .iter()
                .any(|(id, _)| *id == self.theme))
        {
            self.theme = d.theme.clone();
        }
        self.accent = self
            .accent
            .filter(|a| a.hue.is_finite() && a.chroma.is_finite())
            .map(|a| Accent {
                hue: a.hue.rem_euclid(360.0),
                chroma: a.chroma.clamp(0.0, crate::ui::theme::MAX_CHROMA),
            });
        if !matches!(self.language.as_str(), "system" | "en" | "de") {
            self.language = d.language.clone();
        }
        self.cue_volume = unit(self.cue_volume, 1.0, d.cue_volume);
        self.sound_volume = unit(self.sound_volume, 1.0, d.sound_volume);
        for map in [&mut self.volumes, &mut self.screen_volumes] {
            map.retain(|user, v| user.len() == 64 && v.is_finite());
            for v in map.values_mut() {
                *v = v.clamp(0.0, 2.0);
            }
            while map.len() > MAX_VOLUMES {
                map.pop_last();
            }
        }
        self.noticed
            .retain(|server, v| server.len() <= 300 && v.len() <= 32);
        while self.noticed.len() > 64 {
            self.noticed.pop_last();
        }
        self.ptt_key = short(&self.ptt_key, 32);
        for key in [&mut self.global_mute, &mut self.global_deafen] {
            *key = key.take().map(|k| short(&k, 32)).filter(|k| !k.is_empty());
        }
        self.input_device = short(&self.input_device, 200);
        self.output_device = short(&self.output_device, 200);
        if !matches!(self.screen_hint.as_str(), "detail" | "motion") {
            self.screen_hint = d.screen_hint.clone();
        }
        if !matches!(self.screen_res.as_str(), "720" | "1080" | "1440" | "source") {
            self.screen_res = d.screen_res.clone();
        }
        if ![15, 30, 60].contains(&self.screen_fps) {
            self.screen_fps = d.screen_fps;
        }
        if ![15, 30, 60].contains(&self.screen_game_fps) {
            self.screen_game_fps = d.screen_game_fps;
        }
        self.camera_device = short(&self.camera_device, 1024);
        if !matches!(self.camera_res.as_str(), "360" | "720" | "1080") {
            self.camera_res = d.camera_res.clone();
        }
        if ![15, 30].contains(&self.camera_fps) {
            self.camera_fps = d.camera_fps;
        }
        if ![0, 2, 4, 6, 8, 12, 16].contains(&self.screen_mbit) {
            self.screen_mbit = 0;
        }
        self.share_target = short(&self.share_target, 64);
        if let Some(programs) = &mut self.share_programs {
            // The newest are at the end: those stay.
            let mut seen = std::collections::BTreeSet::new();
            programs.retain(|name| {
                !name.is_empty()
                    && name.chars().count() <= schatter_share::MAX_PROGRAM_NAME
                    && !name.chars().any(char::is_control)
                    && seen.insert(name.clone())
            });
            let over = programs.len().saturating_sub(schatter_share::MAX_PROGRAMS);
            programs.drain(..over);
        }
        self.emoji.retain(|e| !e.is_empty() && e.len() <= 32);
        self.emoji.truncate(16);
        self.zoom = self.zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        self.version_seen = short(&self.version_seen, 32);
        self
    }
}

/// `voice.json`: when the microphone is sent, how sensitive the gate is,
/// whether noise is taken out, whether a quiet voice is raised, how long
/// the gate stays open after the voice.
#[derive(Debug, Serialize, Deserialize)]
struct Voice {
    /// `voice` (when I speak) or `always`.
    send: String,
    /// The level that opens the gate, in dB, -70 to -10; a number outside
    /// is held to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    threshold: Option<i32>,
    /// What an older version kept instead: one of the steps of 4 dB, -5
    /// to 10, more being more sensitive. Read where there is no
    /// `threshold`, and not written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sensitivity: Option<i32>,
    clean: bool,
    /// Missing in what an older version kept: on, as it was then.
    #[serde(default = "yes")]
    level: bool,
    /// In ms. Missing in what an older version kept: what it was then.
    #[serde(default = "hold")]
    hold: u32,
}

fn yes() -> bool {
    true
}

fn hold() -> u32 {
    u32::from(schatter_gate::HOLD_MS)
}

/// Servers whose keys are kept. Beyond that the one not used longest goes.
const MAX_KNOWN: usize = 64;

/// Where identities besides the first are kept, each in a folder of its
/// own (`identities/<first 16 of its key>/identity.json`), and how many.
const IDENTITIES: &str = "identities";
pub const MAX_IDENTITIES: usize = 16;

/// Whether `id` is an identity's key as it is written: 64 lowercase hex.
pub fn is_key(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// One spelling per server address, so that `https://Chat.example.org/`
/// and `chat.example.org:443` find the same key.
pub fn canonical(address: &str) -> Result<String, String> {
    let parsed = schatter_core::Address::parse(address).map_err(|e| e.to_string())?;
    let scheme = if parsed.tls { "https" } else { "http" };
    Ok(format!("{scheme}://{}", parsed.host_header()))
}

/// An identity file that could not be read, and what was done about it
/// (`Store::identity_or_aside`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetAside {
    /// The file it was put in, in the program's folder; where it could
    /// not be moved, `identity.json`.
    pub file: String,
    /// It was not moved, and no new identity was kept over it.
    pub kept: bool,
}

pub struct Store {
    dir: PathBuf,
    /// Held across every read, change and write of `server.json`: the
    /// window's thread and the network's both change it.
    servers_lock: std::sync::Mutex<()>,
    /// One's own sounds as they were last read or written: they are asked
    /// for with every picture of the soundboard.
    own_sounds: std::sync::Mutex<Option<Vec<OwnSound>>>,
    /// The keys identities are sealed with (`store/seal.rs`).
    vault: seal::Vault,
}

/// Largest file read back: they are a few kilobytes.
const MAX_FILE: u64 = 256 * 1024;
/// Largest `server.json` read to mend it: one written before names were
/// cut can be larger than [`MAX_FILE`], and the keys in it are kept.
const MAX_MEND: u64 = 32 * 1024 * 1024;
/// `read.json`: servers without a read position of their own, and the
/// channels of each (a server has no more than [`MAX_READ_CHANNELS`]).
const MAX_READ_FILE: u64 = 4 * 1024 * 1024;
const MAX_READ_SERVERS: usize = 64;
const MAX_READ_CHANNELS: usize = 2048;
/// The longest id of a channel that is kept (a server's own are shorter).
const MAX_CHANNEL_ID: usize = 128;

/// A server's key as the file holds it: 64 hex digits.
fn safe_server_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Takes no more than `max` entries of a map, the first by key.
trait TruncateTo {
    fn truncate_to(&mut self, max: usize);
}

impl<V> TruncateTo for BTreeMap<String, V> {
    fn truncate_to(&mut self, max: usize) {
        if self.len() > max
            && let Some(at) = self.keys().nth(max).cloned()
        {
            self.split_off(&at);
        }
    }
}

/// Bytes of `sealed-dms`, as long as it can be.
const MAX_PINS: u64 = Pins::MOST_TEXT as u64;

/// A server's name as it is kept: as much as the window shows.
pub const MAX_SAVED_NAME: usize = 64;
/// An address or a key longer than this is none of ours.
const MAX_SAVED_FIELD: usize = 512;
/// Largest picture of oneself kept.
const MAX_PICTURE: u64 = 1024 * 1024;
/// `inbox.json`: a hundred entries and the few words of some thousands of
/// one's own messages (`inbox.rs`) are well under this.
const MAX_INBOX: u64 = 8 * 1024 * 1024;

/// The name under which only one of this program runs: one for each place
/// things are kept in, so that two with different places run side by
/// side. The place is named as the system finds it, whichever way it was
/// written, and it is there by now ([`Store::at`] made it).
pub fn instance_id(dir: &Path) -> String {
    use sha2::{Digest, Sha256};
    let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_owned());
    let hash = Sha256::digest(dir.as_os_str().as_encoded_bytes());
    let short: String = hash.iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("schatter-native-{short}")
}

impl Store {
    /// `$SCHATTER_NATIVE_DIR`, or `schatter-native` in the user's
    /// configuration directory.
    ///
    /// Identities there are sealed with the system's keyring, except in a
    /// folder chosen by hand: that one may be on a stick, and opens on
    /// another computer only if it is not. (`SCHATTER_KEYRING=on` seals
    /// there too; tests ask for it.)
    pub fn open() -> Result<Self, String> {
        let by_hand = std::env::var_os("SCHATTER_NATIVE_DIR").filter(|d| !d.is_empty());
        let seals =
            by_hand.is_none() || std::env::var_os("SCHATTER_KEYRING").is_some_and(|v| v == "on");
        let dir = by_hand
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("XDG_CONFIG_HOME")
                    .filter(|d| !d.is_empty())
                    .map(|d| PathBuf::from(d).join("schatter-native"))
            })
            .or_else(|| {
                // Windows: the user's roaming application data.
                std::env::var_os("APPDATA")
                    .filter(|d| !d.is_empty() && cfg!(windows))
                    .map(|d| PathBuf::from(d).join("Schatter").join("native"))
            })
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|d| !d.is_empty())
                    .map(|d| PathBuf::from(d).join(".config").join("schatter-native"))
            })
            .ok_or("no home directory to keep the identity in")?;
        Ok(Self::at(&dir)?.with_ring(crate::keyring::system(), seals))
    }

    pub fn at(dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        private(dir, 0o700);
        Ok(Self {
            dir: dir.to_owned(),
            servers_lock: Default::default(),
            own_sounds: Default::default(),
            vault: Default::default(),
        })
    }

    /// Where everything is kept.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The identity kept here, or a new one, which is then kept. A file
    /// that is there and cannot be read is an error, not a reason to make
    /// a new key over it.
    pub fn identity(&self, name: &str) -> Result<Identity, String> {
        let path = self.dir.join("identity.json");
        match read(&path).map_err(|e| format!("{}: {e}", path.display()))? {
            Some(text) => self
                .open_text(&text)
                .map_err(|e| format!("{}: {e}", path.display())),
            None => {
                let identity = Identity::generate(name).map_err(|e| e.to_string())?;
                self.write_identity(&path, &identity)?;
                Ok(identity)
            }
        }
    }

    /// The identity kept here, as [`Self::identity`], except that a file
    /// there that cannot be read is not the end: it is moved aside as it
    /// is (`identity.unreadable.<time>.json`, never over another) and a
    /// new identity is made and kept, as the web client does. Where it
    /// cannot be moved the new one is not kept, and the file stays: this
    /// run is another person than the one the file holds, and says so.
    pub fn identity_or_aside(&self, name: &str) -> Result<(Identity, Option<SetAside>), String> {
        let why = match self.identity(name) {
            Ok(identity) => return Ok((identity, None)),
            Err(why) => why,
        };
        // Sealed, and not opened: it is whole, and stays where it is.
        if self.shut().is_some() {
            return Err(why);
        }
        log::warn!("{why}");
        let moved = self.put_aside("identity");
        let identity = Identity::generate(name).map_err(|e| e.to_string())?;
        match moved {
            Some(file) => {
                self.save_identity(&identity)?;
                Ok((identity, Some(SetAside { file, kept: false })))
            }
            None => Ok((
                identity,
                Some(SetAside {
                    file: "identity.json".to_owned(),
                    kept: true,
                }),
            )),
        }
    }

    /// Moves `<what>.json` aside as it is (`<what>.unreadable.<time>.json`),
    /// never over another: what it is called now, or none where it stays.
    fn put_aside(&self, what: &str) -> Option<String> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        for n in 0..100u32 {
            let file = if n == 0 {
                format!("{what}.unreadable.{now}.json")
            } else {
                format!("{what}.unreadable.{now}-{n}.json")
            };
            let to = self.dir.join(&file);
            // `rename` takes over what is there on Unix: look first.
            if to.symlink_metadata().is_ok() {
                continue;
            }
            return std::fs::rename(self.dir.join(format!("{what}.json")), &to)
                .ok()
                .map(|()| file);
        }
        None
    }

    /// Keeps `identity` where it is kept: in `identities/` if it is one of
    /// those, else as the first.
    pub fn save_identity(&self, identity: &Identity) -> Result<(), String> {
        let _held = self.identity_files();
        match self.slot(identity.id()) {
            Some(slot) if slot.join("identity.json").is_file() => {
                self.write_identity(&slot.join("identity.json"), identity)
            }
            _ => self.write_identity(&self.dir.join("identity.json"), identity),
        }
    }

    /// One of the identities kept, by its key: the first, or one beside
    /// it.
    pub fn identity_by(&self, id: &str) -> Option<Identity> {
        let first = read(&self.dir.join("identity.json"))
            .ok()
            .flatten()
            .and_then(|text| self.open_text(&text).ok())
            .filter(|first| first.id() == id);
        first.or_else(|| self.identities().into_iter().find(|o| o.id() == id))
    }

    /// Keeps `identity` as the first (`identity.json`), whatever else it
    /// was kept as: beside the first it is no longer.
    pub fn save_identity_first(&self, identity: &Identity) -> Result<(), String> {
        let _held = self.identity_files();
        self.write_identity(&self.dir.join("identity.json"), identity)?;
        if let Some(slot) = self.slot(identity.id())
            && slot.join("identity.json").is_file()
        {
            self.remove_identity(identity.id())?;
        }
        Ok(())
    }

    /// The folder of an identity besides the first, by its key: the first
    /// sixteen of it under `identities/`. None for what is not a key.
    fn slot(&self, id: &str) -> Option<PathBuf> {
        is_key(id).then(|| self.dir.join(IDENTITIES).join(&id[..16]))
    }

    /// Where the files of an identity are (its picture, its card): the
    /// folder of one of `identities/`, or this one for the first (`None`,
    /// or a key that is none of those).
    fn own_dir(&self, id: Option<&str>) -> PathBuf {
        id.and_then(|id| self.slot(id))
            .filter(|slot| slot.join("identity.json").is_file())
            .unwrap_or_else(|| self.dir.clone())
    }

    /// The identities kept besides the first, in the order of their
    /// folders; at most [`MAX_IDENTITIES`]. One whose file cannot be read,
    /// or holds another key than its folder says, is left out (and left
    /// where it is).
    pub fn identities(&self) -> Vec<Identity> {
        let Ok(entries) = std::fs::read_dir(self.dir.join(IDENTITIES)) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.len() == 16 && n.bytes().all(|b| b.is_ascii_hexdigit()))
            .take(4 * MAX_IDENTITIES)
            .collect();
        names.sort();
        names
            .into_iter()
            .filter_map(|n| {
                let path = self.dir.join(IDENTITIES).join(&n).join("identity.json");
                let text = read(&path).ok()??;
                let identity = self.open_text(&text).ok()?;
                identity.id().starts_with(&n).then_some(identity)
            })
            .take(MAX_IDENTITIES)
            .collect()
    }

    /// Keeps another identity beside the first. False where it is kept
    /// already (as the first or another); an error where there are as
    /// many as are kept, or it cannot be written.
    pub fn add_identity(&self, identity: &Identity) -> Result<bool, String> {
        let first = read(&self.dir.join("identity.json"))
            .ok()
            .flatten()
            .and_then(|text| self.open_text(&text).ok());
        let kept = self.identities();
        if first.is_some_and(|f| f.id() == identity.id())
            || kept.iter().any(|k| k.id() == identity.id())
        {
            return Ok(false);
        }
        if kept.len() >= MAX_IDENTITIES {
            return Err(format!("{MAX_IDENTITIES} identities are kept at most"));
        }
        let slot = self.slot(identity.id()).ok_or("not a key")?;
        let top = self.dir.join(IDENTITIES);
        for dir in [&top, &slot] {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            private(dir, 0o700);
        }
        let _held = self.identity_files();
        self.write_identity(&slot.join("identity.json"), identity)?;
        Ok(true)
    }

    /// Forgets an identity besides the first, with its picture and card.
    /// The first is never forgotten here.
    pub fn remove_identity(&self, id: &str) -> Result<(), String> {
        let Some(slot) = self.slot(id) else {
            return Ok(());
        };
        match std::fs::remove_dir_all(&slot) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("{}: {e}", slot.display()))
            }
            _ => Ok(()),
        }
    }

    /// Keeps `identity` in place of the one kept now (an import). The
    /// file of another key that is there is kept first, beside it, as
    /// `identity.previous-<first 8 of its key>.json` (with a number after
    /// it where a file of that name holds something else), so that the
    /// key is not lost; nothing is replaced if that cannot be written.
    /// The name of the file kept, where one was.
    pub fn replace_identity(&self, identity: &Identity) -> Result<Option<String>, String> {
        let _held = self.identity_files();
        let path = self.dir.join("identity.json");
        let old = match read(&path) {
            Ok(old) => old,
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let kept = match old {
            Some(old) => {
                let short = match self.open_text(&old) {
                    // The same key, written otherwise (another name):
                    // nothing of it is lost.
                    Ok(was) if was.id() == identity.id() => None,
                    Ok(was) => Some(was.id().chars().take(8).collect::<String>()),
                    // Not a key that reads: kept all the same, as it is.
                    Err(_) => Some(Self::short_of(&old).unwrap_or("unreadable".to_owned())),
                };
                match short {
                    Some(short) => Some(self.keep_previous(&short, &old)?),
                    None => None,
                }
            }
            None => None,
        };
        self.write_identity(&path, identity)?;
        Ok(kept)
    }

    /// Writes `old` as `identity.previous-<short>.json`, or under a
    /// number where that name is taken by something else; the name.
    fn keep_previous(&self, short: &str, old: &str) -> Result<String, String> {
        for n in 0..100u32 {
            let file = if n == 0 {
                format!("identity.previous-{short}.json")
            } else {
                format!("identity.previous-{short}-{n}.json")
            };
            let to = self.dir.join(&file);
            match read(&to) {
                // Kept before, the same: kept still.
                Ok(Some(there)) if there == old => return Ok(file),
                Ok(None) if to.symlink_metadata().is_err() => {
                    write(&to, old)?;
                    return Ok(file);
                }
                _ => continue,
            }
        }
        Err(format!(
            "{}: no room for identity.previous-{short}.json",
            self.dir.display()
        ))
    }

    fn lock_servers(&self) -> std::sync::MutexGuard<'_, ()> {
        self.servers_lock.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What `server.json` holds. Called with [`Self::lock_servers`] held.
    fn servers(&self) -> Result<Servers, String> {
        let path = self.dir.join("server.json");
        let unreadable = || format!("{}: not readable; remove it to start over", path.display());
        let (text, large) = match read(&path) {
            Ok(None) => return Ok(Servers::default()),
            Ok(Some(text)) => (text, false),
            // Written before names were cut: read further, to mend it.
            Err(Unread::TooLarge) => match read_up_to(&path, MAX_MEND) {
                Ok(Some(data)) => (String::from_utf8(data).map_err(|_| unreadable())?, true),
                Ok(None) => return Err(format!("{}: {}", path.display(), Unread::TooLarge)),
                Err(e) => return Err(format!("{}: {e}", path.display())),
            },
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        if !large && let Ok(servers) = serde_json::from_str::<Servers>(&text) {
            return Ok(servers);
        }
        // A file that cannot be read is not the same as no file: the
        // keys in it are what a server is known by, and going on without
        // them would take any key for any server. A file torn by two
        // writers (before there was a lock) is whole up to where the
        // other's tail begins: what is whole is taken, and written back.
        let servers = serde_json::Deserializer::from_str(&text)
            .into_iter::<Servers>()
            .next()
            .and_then(Result::ok)
            .ok_or_else(unreadable)?;
        log::warn!("{}: mended", path.display());
        self.save_servers(&servers)?;
        Ok(servers)
    }

    /// Whether what is kept of servers can be read: when it cannot, no
    /// server is gone to, and the person is to be told why.
    pub fn servers_readable(&self) -> Result<(), String> {
        let _held = self.lock_servers();
        self.servers().map(|_| ())
    }

    /// The key the server at `address` (canonical) had, if it was ever
    /// reached. An error if what is kept cannot be read.
    pub fn pin(&self, address: &str) -> Result<Option<String>, String> {
        let _held = self.lock_servers();
        Ok(self
            .servers()?
            .known
            .into_iter()
            .find(|s| s.address == address)
            .map(|s| s.server_id))
    }

    /// Whether the server at `address` was let in on its key's word.
    pub fn by_key(&self, address: &str) -> bool {
        let _held = self.lock_servers();
        self.servers()
            .is_ok_and(|s| s.known.iter().any(|s| s.address == address && s.by_key))
    }

    /// Keeps a server that was reached, and makes it the one to go to.
    pub fn save_server(&self, saved: &Saved) -> Result<(), String> {
        let _held = self.lock_servers();
        let mut servers = self.servers()?;
        let before = serde_json::to_string(&servers.kept()).ok();
        servers.known.retain(|s| s.address != saved.address);
        servers.known.push(saved.clone());
        let mut list = servers.list();
        servers.last = Some(saved.address.clone());
        if !list.contains(&saved.address) {
            list.push(saved.address.clone());
            let over = list.len().saturating_sub(MAX_LIST);
            list.drain(..over);
        }
        servers.list = Some(list);
        // Each connection saves its server: what has not changed is not
        // written again.
        if before.is_some() && before == serde_json::to_string(&servers.kept()).ok() {
            return Ok(());
        }
        self.save_servers(&servers)
    }

    /// Called with [`Self::lock_servers`] held. What a server named
    /// itself is cut, and a file that could not be read back is not
    /// written: what is there stays.
    fn save_servers(&self, servers: &Servers) -> Result<(), String> {
        let servers = servers.kept();
        let text = serde_json::to_string_pretty(&servers).map_err(|e| e.to_string())?;
        let path = self.dir.join("server.json");
        if text.len() as u64 > MAX_FILE {
            return Err(format!("{}: {}", path.display(), Unread::TooLarge));
        }
        write(&path, &text)
    }

    /// The servers in the rail, in order, with the name each had when it
    /// was last reached.
    pub fn list(&self) -> Vec<(String, String)> {
        let _held = self.lock_servers();
        let Ok(servers) = self.servers() else {
            return Vec::new();
        };
        servers
            .list()
            .into_iter()
            .take(MAX_LIST)
            .map(|address| {
                let name = servers
                    .known
                    .iter()
                    .find(|s| s.address == address)
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
                (address, name)
            })
            .collect()
    }

    /// Puts a server into the rail, last, if it is not there.
    pub fn add(&self, address: &str) -> Result<(), String> {
        let _held = self.lock_servers();
        let mut servers = self.servers()?;
        let mut list = servers.list();
        if list.iter().any(|a| a == address) {
            return Ok(());
        }
        list.push(address.to_owned());
        let over = list.len().saturating_sub(MAX_LIST);
        list.drain(..over);
        servers.list = Some(list);
        self.save_servers(&servers)
    }

    /// Takes a server out of the rail. Its key is kept.
    pub fn remove(&self, address: &str) -> Result<(), String> {
        let _held = self.lock_servers();
        let mut servers = self.servers()?;
        let mut list = servers.list();
        list.retain(|a| a != address);
        servers.list = Some(list);
        if servers.last.as_deref() == Some(address) {
            servers.last = None;
        }
        if servers.active.as_deref() == Some(address) {
            servers.active = None;
        }
        // Gone to again, it is asked again who goes.
        servers.who.remove(address);
        self.save_servers(&servers)
    }

    /// The key of the identity that goes to the server at `address`, where
    /// it is not the first (`identity.json`).
    pub fn identity_for(&self, address: &str) -> Option<String> {
        let _held = self.lock_servers();
        self.servers()
            .ok()?
            .who
            .remove(address)
            .filter(|id| is_key(id))
    }

    /// Which identity goes to the server at `address`: `None` for the
    /// first. Only for a server of the rail.
    pub fn set_identity_for(&self, address: &str, id: Option<&str>) -> Result<(), String> {
        let _held = self.lock_servers();
        let mut servers = self.servers()?;
        let was = servers.who.get(address).cloned();
        match id {
            Some(id) if is_key(id) => {
                servers.who.insert(address.to_owned(), id.to_owned());
            }
            Some(_) => return Err("not a key".into()),
            None => {
                servers.who.remove(address);
            }
        }
        if servers.who.get(address) == was.as_ref() {
            return Ok(());
        }
        self.save_servers(&servers)
    }

    /// Takes over servers kept elsewhere (`migrate.rs`): `list` into the
    /// rail after those there are, `known` the keys servers had where
    /// none is kept here yet, `active` the one looked at last where none
    /// is here. Says how many servers went into the rail.
    pub fn take_over_servers(
        &self,
        list: &[(String, String)],
        known: &[Saved],
        active: Option<&str>,
    ) -> Result<usize, String> {
        let _held = self.lock_servers();
        let mut servers = self.servers()?;
        for saved in known {
            if !servers.known.iter().any(|s| s.address == saved.address) {
                servers.known.push(saved.clone());
            }
        }
        let mut rail = servers.list();
        let mut added = 0;
        for (address, _) in list {
            if rail.len() < MAX_LIST && !rail.contains(address) {
                rail.push(address.clone());
                added += 1;
            }
        }
        servers.list = Some(rail);
        if servers.active.is_none() {
            servers.active = active.map(str::to_owned);
        }
        self.save_servers(&servers)?;
        Ok(added)
    }

    /// Whether an identity is kept here: if not, this is the first start.
    pub fn has_identity(&self) -> bool {
        self.dir.join("identity.json").exists()
    }

    /// Forgets the key a server had, so that another may answer there.
    pub fn unpin(&self, address: &str) -> Result<(), String> {
        let _held = self.lock_servers();
        let mut servers = self.servers()?;
        servers.known.retain(|s| s.address != address);
        self.save_servers(&servers)
    }

    /// From now on an authority's word is enough for the server at
    /// `address` again; the key it has to have stays.
    pub fn drop_key(&self, address: &str) -> Result<(), String> {
        let _held = self.lock_servers();
        let mut servers = self.servers()?;
        for s in servers.known.iter_mut().filter(|s| s.address == address) {
            s.by_key = false;
        }
        self.save_servers(&servers)
    }

    /// The server that was looked at last.
    pub fn active(&self) -> Option<String> {
        let _held = self.lock_servers();
        self.servers().ok()?.active
    }

    pub fn set_active(&self, address: &str) -> Result<(), String> {
        let _held = self.lock_servers();
        let mut servers = self.servers()?;
        if servers.active.as_deref() == Some(address) {
            return Ok(());
        }
        servers.active = Some(address.to_owned());
        self.save_servers(&servers)
    }

    /// The settings of this device, or the defaults: nothing is at stake
    /// in them.
    pub fn prefs(&self) -> Prefs {
        read(&self.dir.join("settings.json"))
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str::<Prefs>(&text).ok())
            .unwrap_or_default()
            .sane()
    }

    pub fn save_prefs(&self, prefs: &Prefs) -> Result<(), String> {
        let text = serde_json::to_string_pretty(prefs).map_err(|e| e.to_string())?;
        write(&self.dir.join("settings.json"), &text)
    }

    /// Whom this person saved as a contact, for themselves alone: by key,
    /// with the name they had then. No server is told. In a file of its own:
    /// a version that does not know them writes the settings without them. A
    /// damaged one is put aside as it is.
    pub fn contacts(&self) -> Result<BTreeMap<String, String>, String> {
        let path = self.dir.join("contacts.json");
        let why = match read(&path) {
            Ok(None) => return Ok(BTreeMap::new()),
            Ok(Some(text)) => match serde_json::from_str(&text) {
                Ok(stored @ serde_json::Value::Object(_)) => return Ok(contacts_of(&stored)),
                _ => "no list of contacts".to_owned(),
            },
            // It may read the next time: it stays, and is not written over.
            Err(Unread::Io(e)) if e.kind() != std::io::ErrorKind::InvalidData => {
                return Err(format!("{}: {e}", path.display()));
            }
            Err(e) => e.to_string(),
        };
        log::warn!("{}: {why}", path.display());
        self.put_aside("contacts")
            .map(|_| BTreeMap::new())
            .ok_or_else(|| format!("{}: {why}", path.display()))
    }

    pub fn save_contacts(&self, contacts: &BTreeMap<String, String>) -> Result<(), String> {
        if contacts.len() > MAX_CONTACTS {
            return Err("contacts.json: no more are kept".to_owned());
        }
        let text = serde_json::to_string_pretty(contacts).map_err(|e| e.to_string())?;
        write(&self.dir.join("contacts.json"), &text)
    }

    /// Whom nothing is written to in the clear any more, by server
    /// (`sealed-dms`): read once at the start, and written each time
    /// someone comes to it. Taking a server out of the rail leaves its
    /// people in it: one that is joined again does not get to begin again.
    pub fn pins(&self) -> Pins {
        let path = self.dir.join("sealed-dms");
        let pins = match read_up_to(&path, MAX_PINS) {
            Ok(Some(data)) => Pins::read(&String::from_utf8_lossy(&data)),
            Ok(None) => {
                log::warn!("{}: larger than it can be", path.display());
                Pins::new()
            }
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    log::warn!("{}: {e}", path.display());
                }
                Pins::new()
            }
        };
        pins.on_change(move |text| {
            if let Err(e) = write(&path, text) {
                log::warn!("who can read sealed messages was not kept: {e}");
            }
        });
        pins
    }

    /// The notifications behind the bell, for `user` (`inbox.rs`); none
    /// if the file is not there, not readable or another identity's.
    pub fn inbox(&self, user: &str) -> crate::inbox::Inbox {
        let now = crate::ui::time::now_ms();
        read_up_to(&self.dir.join("inbox.json"), MAX_INBOX)
            .ok()
            .flatten()
            .and_then(|data| String::from_utf8(data).ok())
            .map_or_else(
                || crate::inbox::Inbox::new(user),
                |text| crate::inbox::Inbox::read(&text, user, now),
            )
    }

    pub fn save_inbox(&self, text: &str) -> Result<(), String> {
        if text.len() as u64 > MAX_INBOX {
            return Err("inbox.json: too large".into());
        }
        write(&self.dir.join("inbox.json"), text)
    }

    /// How far each channel of a server was read, for servers that keep no
    /// such position themselves (no `read` feature): the web client keeps
    /// the same in the browser's storage (`schatter.read.{id}`). By the
    /// server's key, not its address. Empty where nothing is kept or the
    /// file cannot be read.
    pub fn read_marks(&self, server_id: &str) -> BTreeMap<String, i64> {
        let _held = self.lock_servers();
        self.all_read_marks().remove(server_id).unwrap_or_default()
    }

    /// Keeps how far the channels of a server were read: the channels
    /// there are now, as many as a server may have, and the servers last
    /// kept.
    pub fn save_read_marks(
        &self,
        server_id: &str,
        marks: &BTreeMap<String, i64>,
    ) -> Result<(), String> {
        if !safe_server_id(server_id) {
            return Ok(());
        }
        let _held = self.lock_servers();
        let mut all = self.all_read_marks();
        all.insert(
            server_id.to_owned(),
            marks
                .iter()
                .take(MAX_READ_CHANNELS)
                .map(|(k, v)| (k.clone(), *v))
                .collect(),
        );
        while all.len() > MAX_READ_SERVERS {
            // The one that is first by key: none is kept longest, and
            // nothing depends on which goes.
            let Some(first) = all.keys().find(|k| *k != server_id).cloned() else {
                break;
            };
            all.remove(&first);
        }
        self.write_read_marks(&all)
    }

    /// Keeps the conversations a browser had put away before the server
    /// kept the archive (`schatter.archived.<server>` of the desktop
    /// app's storage, see `migrate.rs`), by the key of the server or its
    /// address, until that server's first `ready` puts them away. What is
    /// kept already for a key stays, and the lists are joined; no more
    /// servers, conversations or letters are kept than a server may have.
    pub fn save_old_archive(&self, lists: &[(String, Vec<String>)]) -> Result<(), String> {
        if lists.is_empty() {
            return Ok(());
        }
        let _held = self.lock_servers();
        let mut all = self.all_old_archive();
        for (key, ids) in lists {
            if key.len() > MAX_SAVED_FIELD
                || (!all.contains_key(key) && all.len() >= MAX_READ_SERVERS)
            {
                continue;
            }
            let list = all.entry(key.clone()).or_default();
            for id in ids {
                if list.len() >= MAX_READ_CHANNELS {
                    break;
                }
                if id.len() <= MAX_CHANNEL_ID && !list.contains(id) {
                    list.push(id.clone());
                }
            }
        }
        self.write_old_archive(&all)
    }

    /// The conversations kept for a server (by its key and by its
    /// address), which are not kept after this: they are put away once.
    pub fn take_old_archive(&self, server_id: &str, address: &str) -> Vec<String> {
        let _held = self.lock_servers();
        let mut all = self.all_old_archive();
        let mut out: Vec<String> = Vec::new();
        for key in [server_id, address] {
            for id in all.remove(key).unwrap_or_default() {
                if !out.contains(&id) {
                    out.push(id);
                }
            }
        }
        if !out.is_empty() {
            let _ = self.write_old_archive(&all);
        }
        out
    }

    /// A server was taken out of the list: what was kept for it goes.
    pub fn forget_old_archive(&self, server_id: &str, address: &str) {
        let _ = self.take_old_archive(server_id, address);
    }

    fn all_old_archive(&self) -> BTreeMap<String, Vec<String>> {
        read_up_to(&self.dir.join("archived.json"), MAX_READ_FILE)
            .ok()
            .flatten()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .map(|mut all: BTreeMap<String, Vec<String>>| {
                all.retain(|k, _| k.len() <= MAX_SAVED_FIELD);
                all.truncate_to(MAX_READ_SERVERS);
                for list in all.values_mut() {
                    list.retain(|id| id.len() <= MAX_CHANNEL_ID);
                    list.truncate(MAX_READ_CHANNELS);
                }
                all
            })
            .unwrap_or_default()
    }

    fn write_old_archive(&self, all: &BTreeMap<String, Vec<String>>) -> Result<(), String> {
        if all.is_empty() {
            let _ = std::fs::remove_file(self.dir.join("archived.json"));
            return Ok(());
        }
        let text = serde_json::to_string(all).map_err(|e| e.to_string())?;
        if text.len() as u64 > MAX_READ_FILE {
            return Err("archived.json: too large".into());
        }
        write(&self.dir.join("archived.json"), &text)
    }

    /// A server was taken out of the list: what was kept of it goes.
    pub fn forget_read_marks(&self, server_id: &str) -> Result<(), String> {
        let _held = self.lock_servers();
        let mut all = self.all_read_marks();
        if all.remove(server_id).is_none() {
            return Ok(());
        }
        self.write_read_marks(&all)
    }

    fn all_read_marks(&self) -> BTreeMap<String, BTreeMap<String, i64>> {
        read_up_to(&self.dir.join("read.json"), MAX_READ_FILE)
            .ok()
            .flatten()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .map(|mut all: BTreeMap<String, BTreeMap<String, i64>>| {
                all.retain(|id, _| safe_server_id(id));
                all.truncate_to(MAX_READ_SERVERS);
                for marks in all.values_mut() {
                    marks.retain(|k, _| k.len() <= 128);
                    marks.truncate_to(MAX_READ_CHANNELS);
                }
                all
            })
            .unwrap_or_default()
    }

    fn write_read_marks(
        &self,
        all: &BTreeMap<String, BTreeMap<String, i64>>,
    ) -> Result<(), String> {
        let text = serde_json::to_string(all).map_err(|e| e.to_string())?;
        if text.len() as u64 > MAX_READ_FILE {
            return Err("read.json: too large".into());
        }
        write(&self.dir.join("read.json"), &text)
    }

    /// This person's own sounds, in the order they were added.
    pub fn own_sounds(&self) -> Vec<OwnSound> {
        let mut kept = self.own_sounds.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sounds) = &*kept {
            return sounds.clone();
        }
        let mut sounds: Vec<OwnSound> = read(&self.dir.join("sounds.json"))
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        sounds.retain(|s| safe_file(&s.file) && s.name.chars().count() <= 32);
        sounds.truncate(MAX_OWN_SOUNDS);
        *kept = Some(sounds.clone());
        sounds
    }

    fn save_own_sounds(&self, sounds: &[OwnSound]) -> Result<(), String> {
        let text = serde_json::to_string_pretty(sounds).map_err(|e| e.to_string())?;
        write(&self.dir.join("sounds.json"), &text)?;
        *self.own_sounds.lock().unwrap_or_else(|e| e.into_inner()) = Some(sounds.to_vec());
        Ok(())
    }

    /// Keeps a copy of a sound file among one's own. At most 5 MB, and it
    /// has to be a sound the server would take.
    pub fn add_own_sound(
        &self,
        from: &Path,
        name: &str,
        color: &str,
    ) -> Result<OwnSound, OwnSoundError> {
        use OwnSoundError::*;
        let mut sounds = self.own_sounds();
        if sounds.len() >= MAX_OWN_SOUNDS {
            return Err(TooMany);
        }
        let data = read_up_to(from, crate::sounds::MAX_BYTES as u64)
            .map_err(|e| Kept(e.to_string()))?
            .ok_or(TooLarge)?;
        crate::sounds::decode(&data).map_err(|why| {
            if why == "too large" {
                TooLarge
            } else {
                NotAudio
            }
        })?;
        let id = schatter_core::new_id().map_err(|e| Kept(e.to_string()))?;
        let dir = self.dir.join("sounds");
        std::fs::create_dir_all(&dir).map_err(|e| Kept(e.to_string()))?;
        private(&dir, 0o700);
        let file = format!("{id}.sound");
        write_bytes(&dir.join(&file), &data).map_err(Kept)?;
        let sound = OwnSound {
            id,
            name: name.chars().filter(|c| !c.is_control()).take(32).collect(),
            color: color.chars().take(7).collect(),
            file,
        };
        sounds.push(sound.clone());
        self.save_own_sounds(&sounds).map_err(Kept)?;
        Ok(sound)
    }

    pub fn update_own_sound(&self, id: &str, name: &str, color: &str) -> Result<(), String> {
        let mut sounds = self.own_sounds();
        if let Some(s) = sounds.iter_mut().find(|s| s.id == id) {
            s.name = name.chars().filter(|c| !c.is_control()).take(32).collect();
            s.color = color.chars().take(7).collect();
        }
        self.save_own_sounds(&sounds)
    }

    pub fn remove_own_sound(&self, id: &str) -> Result<(), String> {
        let mut sounds = self.own_sounds();
        if let Some(at) = sounds.iter().position(|s| s.id == id) {
            let gone = sounds.remove(at);
            let _ = std::fs::remove_file(self.dir.join("sounds").join(gone.file));
        }
        self.save_own_sounds(&sounds)
    }

    /// Where an own sound's file is.
    pub fn own_sound_path(&self, sound: &OwnSound) -> PathBuf {
        self.dir.join("sounds").join(&sound.file)
    }

    /// The picture of an identity (`None`: the first), as it is sent to
    /// servers.
    pub fn avatar(&self, id: Option<&str>) -> Option<Vec<u8>> {
        read_up_to(&self.own_dir(id).join("avatar"), MAX_PICTURE).ok()?
    }

    pub fn save_avatar(&self, id: Option<&str>, data: Option<&[u8]>) -> Result<(), String> {
        let path = self.own_dir(id).join("avatar");
        match data {
            Some(data) => write_bytes(&path, data),
            None => match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    Err(format!("{}: {e}", path.display()))
                }
                _ => Ok(()),
            },
        }
    }

    /// The picture behind this person's card, as it is sent to servers:
    /// `None` where nothing was decided here, `Some(None)` where it was
    /// taken away (an empty file), as the web client keeps `schatter.card`.
    pub fn card(&self, id: Option<&str>) -> Option<Option<Vec<u8>>> {
        let data = read_up_to(&self.own_dir(id).join("card"), MAX_PICTURE).ok()??;
        Some((!data.is_empty()).then_some(data))
    }

    /// Keeps the picture behind the card, or that there is none.
    pub fn save_card(&self, id: Option<&str>, data: Option<&[u8]>) -> Result<(), String> {
        write_bytes(&self.own_dir(id).join("card"), data.unwrap_or_default())
    }

    /// Forgets what was decided of the card: another identity's servers
    /// keep what they hold.
    pub fn forget_card(&self, id: Option<&str>) -> Result<(), String> {
        let path = self.own_dir(id).join("card");
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("{}: {e}", path.display()))
            }
            _ => Ok(()),
        }
    }

    /// What the desktop gave to be asked with the next time a screen is
    /// shared under Wayland, so that the person is not asked which screen
    /// again. A file that is not a token is no token.
    #[cfg(target_os = "linux")]
    pub fn portal_token(&self) -> Option<String> {
        let data = read_up_to(&self.dir.join("screencast-token"), 256).ok()??;
        let text = String::from_utf8(data).ok()?;
        let token = text.trim();
        schatter_video::wayland::valid_token(token).then(|| token.to_owned())
    }

    /// Keeps the token the desktop gave, or, with `None`, forgets it. Only
    /// a change is written.
    #[cfg(target_os = "linux")]
    pub fn set_portal_token(&self, token: Option<&str>) -> Result<(), String> {
        let token = token.filter(|t| schatter_video::wayland::valid_token(t));
        if self.portal_token().as_deref() == token {
            return Ok(());
        }
        let path = self.dir.join("screencast-token");
        match token {
            Some(token) => write_bytes(&path, token.as_bytes()),
            None => match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    Err(format!("{}: {e}", path.display()))
                }
                _ => Ok(()),
            },
        }
    }

    /// The voice gate as it was left, or as it comes. A file that cannot
    /// be read gives the defaults: nothing is at stake in it.
    pub fn gate(&self) -> Settings {
        let path = self.dir.join("voice.json");
        let Some(voice) = read(&path)
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str::<Voice>(&text).ok())
        else {
            return Settings::default();
        };
        let settings = Settings {
            mode: if voice.send == "always" {
                Mode::Always
            } else {
                Mode::Voice
            },
            threshold_db: match (voice.threshold, voice.sensitivity) {
                (Some(db), _) => db,
                (None, Some(step)) => i32::from(schatter_gate::step_db(step.clamp(-5, 10) as i8)),
                (None, None) => i32::from(schatter_gate::DEFAULT_THRESHOLD_DB),
            }
            .clamp(
                i32::from(schatter_gate::MIN_THRESHOLD_DB),
                i32::from(schatter_gate::MAX_THRESHOLD_DB),
            ) as i8,
            clean: voice.clean,
            level: voice.level,
            hold_ms: voice
                .hold
                .min(u32::from(schatter_gate::MAX_HOLD_MS))
                .try_into()
                .unwrap_or(schatter_gate::MAX_HOLD_MS),
        };
        // Held to the range.
        Settings::unpack(settings.pack())
    }

    pub fn save_gate(&self, settings: Settings) -> Result<(), String> {
        let voice = Voice {
            send: match settings.mode {
                Mode::Always => "always",
                Mode::Voice => "voice",
            }
            .into(),
            threshold: Some(i32::from(settings.threshold_db)),
            sensitivity: None,
            clean: settings.clean,
            level: settings.level,
            hold: u32::from(settings.hold_ms),
        };
        let text = serde_json::to_string_pretty(&voice).map_err(|e| e.to_string())?;
        write(&self.dir.join("voice.json"), &text)
    }
}

/// Why a file of ours was not read.
#[derive(Debug)]
enum Unread {
    TooLarge,
    Io(std::io::Error),
}

impl std::fmt::Display for Unread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unread::TooLarge => f.write_str("too large to be what it should be"),
            Unread::Io(e) => e.fmt(f),
        }
    }
}

/// A file of ours, if it is there, of at most [`MAX_FILE`]. Its length is
/// taken from what is read, not from what it said before it was opened.
fn read(path: &Path) -> Result<Option<String>, Unread> {
    match read_up_to(path, MAX_FILE) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Unread::Io(e)),
        Ok(None) => Err(Unread::TooLarge),
        Ok(Some(data)) => String::from_utf8(data)
            .map(Some)
            .map_err(|e| Unread::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e))),
    }
}

/// A file someone chose, if it holds at most `limit` bytes; `None` for a
/// longer one. No more than that is read: the length a file reports is
/// not believed (some report none and never end), and what is no plain
/// file, a pipe or a device, is not opened at all.
pub fn read_up_to(path: &Path, limit: u64) -> std::io::Result<Option<Vec<u8>>> {
    use std::io::Read;
    // Not opened if it is no plain file (a pipe would hold the open);
    // and what was opened is asked again.
    if !std::fs::metadata(path)?.is_file() {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let file = std::fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let mut data = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut data)?;
    Ok((data.len() as u64 <= limit).then_some(data))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    write_bytes(path, text.as_bytes())
}

fn write_bytes(path: &Path, data: &[u8]) -> Result<(), String> {
    write_over(path, data, |_| true)
}

/// [`write`], for what must not be lost: the file there before goes only
/// once the new one was read back and `good` says yes to it.
fn write_checked(path: &Path, text: &str, good: impl Fn(&str) -> bool) -> Result<(), String> {
    write_over(
        path,
        text.as_bytes(),
        |tmp| matches!(read(tmp), Ok(Some(back)) if back == text && good(&back)),
    )
}

/// Writes beside the file and renames over it, so a crash leaves the old
/// file or the new one, never half of one. Each write has a temporary
/// file of its own: two at once do not write into one.
fn write_over(path: &Path, data: &[u8], good: impl Fn(&Path) -> bool) -> Result<(), String> {
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = path.with_file_name(format!("{name}.{}.{n}.tmp", std::process::id()));
    if let Err(e) = write_private(&tmp, data) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if !good(&tmp) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{}: not written as it was to be", path.display()));
    }
    if let Err(e) = rename_over(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{}: {e}", path.display()));
    }
    // The rename itself is kept only once the directory is.
    #[cfg(unix)]
    if let Some(dir) = path.parent()
        && let Ok(dir) = std::fs::File::open(dir)
    {
        let _ = dir.sync_all();
    }
    Ok(())
}

#[cfg(not(windows))]
fn rename_over(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::rename(from, to)
}

/// Windows refuses to rename over a file for as long as someone else is
/// doing the same or has it open without sharing (another thread of the
/// program, a virus scanner): tried again for a quarter of a second at
/// most, then the refusal is the answer.
#[cfg(windows)]
fn rename_over(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut tries = 0;
    loop {
        match std::fs::rename(from, to) {
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && tries < 50 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            other => return other,
        }
    }
}

/// Writes a file only its owner can read, also where one was there
/// before: for what holds a secret, like an exported identity.
pub fn write_private(path: &Path, data: &[u8]) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("{}: {e}", path.display());
    {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(path).map_err(fail)?;
        // A file that was there keeps its mode on open; it is taken first.
        private(path, 0o600);
        file.write_all(data).map_err(fail)?;
        file.sync_all().map_err(fail)?;
    }
    Ok(())
}

/// A file name of ours: no path, nothing that is not plain.
fn safe_file(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.')
        && !name.starts_with('.')
}

fn private(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_far_a_server_was_read_is_kept_by_its_key_and_bounded() {
        let dir = scratch("read-marks");
        let store = Store::at(&dir).unwrap();
        let (a, b) = ("a".repeat(64), "b".repeat(64));
        assert!(store.read_marks(&a).is_empty());
        let marks = BTreeMap::from([("general".to_owned(), 12), ("lounge".to_owned(), 3)]);
        store.save_read_marks(&a, &marks).unwrap();
        store
            .save_read_marks(&b, &BTreeMap::from([("x".to_owned(), 1)]))
            .unwrap();
        // Each server its own, and the same after a new start.
        let store = Store::at(&dir).unwrap();
        assert_eq!(store.read_marks(&a), marks);
        assert_eq!(store.read_marks(&b).len(), 1);
        // A server is forgotten alone.
        store.forget_read_marks(&a).unwrap();
        assert!(store.read_marks(&a).is_empty());
        assert_eq!(store.read_marks(&b).len(), 1);
        // What is no server's key is not kept.
        store
            .save_read_marks("../../x", &BTreeMap::from([("c".to_owned(), 1)]))
            .unwrap();
        assert!(store.read_marks("../../x").is_empty());
        // As many channels as there can be, and no more.
        let many: BTreeMap<String, i64> = (0..MAX_READ_CHANNELS + 500)
            .map(|n| (format!("c{n:05}"), n as i64))
            .collect();
        store.save_read_marks(&a, &many).unwrap();
        assert_eq!(store.read_marks(&a).len(), MAX_READ_CHANNELS);
        // Servers kept: the file never grows without end.
        for n in 0..MAX_READ_SERVERS + 10 {
            let id = format!("{n:064x}");
            store
                .save_read_marks(&id, &BTreeMap::from([("c".to_owned(), 1)]))
                .unwrap();
        }
        let all = store.all_read_marks();
        assert!(all.len() <= MAX_READ_SERVERS);
        // A file that is not what it should be is no marks, and no panic.
        for bad in ["", "[]", "{\"a\":1}", "\u{0}\u{0}", "{\"k\":{\"c\":\"x\"}}"] {
            std::fs::write(dir.join("read.json"), bad).unwrap();
            assert!(store.read_marks(&a).is_empty(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_desktops_token_is_kept_let_go_and_never_believed_when_odd() {
        let dir = scratch("portal-token");
        let store = Store::at(&dir).unwrap();
        assert_eq!(store.portal_token(), None);
        store.set_portal_token(Some("0a1b-2c3d")).unwrap();
        assert_eq!(store.portal_token().as_deref(), Some("0a1b-2c3d"));
        // Only the owner reads it.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("screencast-token"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0);
        }
        // A token that is not one is not kept, and the file is not read
        // past its small size or as anything but a token.
        store.set_portal_token(Some("not a token")).unwrap();
        assert_eq!(store.portal_token(), None);
        std::fs::write(dir.join("screencast-token"), "has space\n").unwrap();
        assert_eq!(store.portal_token(), None);
        std::fs::write(dir.join("screencast-token"), "x".repeat(10_000)).unwrap();
        assert_eq!(store.portal_token(), None);
        store.set_portal_token(Some("kept")).unwrap();
        store.set_portal_token(None).unwrap();
        assert_eq!(store.portal_token(), None);
        assert!(!dir.join("screencast-token").exists());
        // Letting go of what is not there is nothing.
        store.set_portal_token(None).unwrap();
    }

    #[test]
    fn a_chosen_file_is_read_up_to_its_limit_and_no_further() {
        let dir = scratch("read-up-to");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("file");
        std::fs::write(&path, [7u8; 100]).unwrap();
        assert_eq!(read_up_to(&path, 100).unwrap(), Some(vec![7u8; 100]));
        assert_eq!(read_up_to(&path, 99).unwrap(), None);
        // A folder is no file, and one that is not there is an error.
        assert!(read_up_to(&dir, 100).is_err());
        assert!(read_up_to(&dir.join("none"), 100).is_err());
        // What reports no length and never ends is not read at all.
        #[cfg(unix)]
        assert!(read_up_to(Path::new("/dev/zero"), 100).is_err());
    }

    #[test]
    fn an_imported_identity_keeps_the_one_it_replaces() {
        let dir = scratch("replace-identity");
        let store = Store::at(&dir).unwrap();
        // Nothing kept yet: nothing to keep aside.
        let first = Identity::generate("first").unwrap();
        assert_eq!(store.replace_identity(&first).unwrap(), None);
        // The same key again, with another name: nothing is lost.
        let mut renamed = Identity::import(&first.export()).unwrap();
        renamed.name = "renamed".into();
        assert_eq!(store.replace_identity(&renamed).unwrap(), None);
        // Another key: the one there is kept beside it, as it was.
        let was = std::fs::read_to_string(dir.join("identity.json")).unwrap();
        let second = Identity::generate("second").unwrap();
        let kept = store.replace_identity(&second).unwrap().unwrap();
        assert_eq!(kept, format!("identity.previous-{}.json", &first.id()[..8]));
        assert_eq!(std::fs::read_to_string(dir.join(&kept)).unwrap(), was);
        assert_eq!(store.identity("").unwrap().id(), second.id());
        let back = Identity::import(&std::fs::read_to_string(dir.join(&kept)).unwrap()).unwrap();
        assert_eq!(back.id(), first.id());
        // A file of that name holding something else is not written over.
        let third = Identity::generate("third").unwrap();
        let taken = format!("identity.previous-{}.json", &second.id()[..8]);
        std::fs::write(dir.join(&taken), "someone else's").unwrap();
        let kept = store.replace_identity(&third).unwrap().unwrap();
        assert_eq!(
            kept,
            format!("identity.previous-{}-1.json", &second.id()[..8])
        );
        assert_eq!(
            std::fs::read_to_string(dir.join(&taken)).unwrap(),
            "someone else's"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join(&kept))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // One that does not read is kept all the same.
        std::fs::write(dir.join("identity.json"), "not a key").unwrap();
        let kept = store.replace_identity(&first).unwrap().unwrap();
        assert_eq!(kept, "identity.previous-unreadable.json");
        assert_eq!(
            std::fs::read_to_string(dir.join(&kept)).unwrap(),
            "not a key"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Identities beside the first: kept each in a folder of its own,
    /// with its pictures; at most so many; one is given to a server of
    /// the rail and forgotten with it; what is not a key goes nowhere.
    #[test]
    fn identities_are_kept_beside_the_first_and_given_to_servers() {
        let dir = scratch("identities");
        let store = Store::at(&dir).unwrap();
        let first = store.identity("Mo").unwrap();
        assert!(store.identities().is_empty());
        let pia = Identity::generate("Pia").unwrap();
        assert_eq!(store.add_identity(&pia), Ok(true));
        assert_eq!(store.add_identity(&pia), Ok(false), "kept already");
        assert_eq!(store.add_identity(&first), Ok(false), "the first");
        assert_eq!(store.identities().len(), 1);
        assert_eq!(
            store.identity_by(pia.id()).map(|i| i.name),
            Some("Pia".into())
        );
        assert_eq!(
            store.identity_by(first.id()).map(|i| i.name),
            Some("Mo".into())
        );
        assert!(store.identity_by(&"0".repeat(64)).is_none());
        // Its name and pictures are its own, not the first's.
        let mut renamed = pia.clone();
        renamed.name = "Pia B".into();
        store.save_identity(&renamed).unwrap();
        assert_eq!(store.identity("").unwrap().name, "Mo");
        assert_eq!(store.identity_by(pia.id()).unwrap().name, "Pia B");
        store.save_avatar(Some(pia.id()), Some(b"pia")).unwrap();
        store.save_card(Some(pia.id()), Some(b"band")).unwrap();
        assert_eq!(store.avatar(None), None);
        assert_eq!(store.avatar(Some(pia.id())).as_deref(), Some(&b"pia"[..]));
        assert_eq!(store.card(None), None);
        assert_eq!(store.card(Some(pia.id())), Some(Some(b"band".to_vec())));
        // A key that is no identity here has the first's.
        assert_eq!(store.avatar(Some(&"a".repeat(64))), None);
        // A file whose key is not the one its folder names is left out.
        let other = Identity::generate("Lu").unwrap();
        let wrong = dir.join(IDENTITIES).join(&other.id()[..16]);
        std::fs::create_dir_all(&wrong).unwrap();
        std::fs::write(wrong.join("identity.json"), pia.export()).unwrap();
        std::fs::write(dir.join(IDENTITIES).join("not-a-key"), "x").unwrap();
        assert_eq!(store.identities().len(), 1);
        std::fs::remove_dir_all(&wrong).unwrap();
        // At most so many.
        for n in 1..MAX_IDENTITIES {
            let more = Identity::generate(&format!("N{n}")).unwrap();
            assert_eq!(store.add_identity(&more), Ok(true));
        }
        assert_eq!(store.identities().len(), MAX_IDENTITIES);
        let over = Identity::generate("Over").unwrap();
        assert!(store.add_identity(&over).is_err());

        // Given to a server of the rail, and only as a key.
        let a = "https://a.example.org".to_owned();
        store.add(&a).unwrap();
        assert_eq!(store.identity_for(&a), None);
        store.set_identity_for(&a, Some(pia.id())).unwrap();
        assert_eq!(store.identity_for(&a).as_deref(), Some(pia.id()));
        assert!(store.set_identity_for(&a, Some("../../x")).is_err());
        assert_eq!(store.identity_for(&a).as_deref(), Some(pia.id()));
        // Not for one off the rail; and forgotten with the server.
        let gone = "https://gone.example.org";
        store.set_identity_for(gone, Some(pia.id())).unwrap();
        assert_eq!(store.identity_for(gone), None);
        store.remove(&a).unwrap();
        assert_eq!(store.identity_for(&a), None);
        // What a file says that is no key is not taken for one.
        store.add(&a).unwrap();
        let text = std::fs::read_to_string(dir.join("server.json")).unwrap();
        let mut json: serde_json::Value = serde_json::from_str(&text).unwrap();
        json["who"] = serde_json::json!({ a.clone(): "../../../etc" });
        std::fs::write(dir.join("server.json"), json.to_string()).unwrap();
        assert_eq!(store.identity_for(&a), None);

        // Forgotten with its pictures; the first never.
        store.remove_identity(pia.id()).unwrap();
        assert!(store.identity_by(pia.id()).is_none());
        assert_eq!(store.avatar(Some(pia.id())), None);
        store.remove_identity(first.id()).unwrap();
        assert_eq!(store.identity("").unwrap().id(), first.id());
        store.remove_identity("../..").unwrap();
        assert!(dir.join("identity.json").is_file());

        // One beside the first that becomes the first is kept once.
        let lu = Identity::generate("Lu").unwrap();
        assert_eq!(store.add_identity(&lu), Ok(true));
        store.save_identity_first(&lu).unwrap();
        assert_eq!(store.identity("").unwrap().id(), lu.id());
        assert!(store.identities().iter().all(|i| i.id() != lu.id()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("schatter-native-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    #[cfg(unix)]
    fn a_private_file_is_private_also_over_an_open_one() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("private");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("exported.json");
        std::fs::write(&path, "old").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_private(&path, b"secret").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "secret");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        write_private(&dir.join("new.json"), b"x").unwrap();
        let mode = std::fs::metadata(dir.join("new.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn an_own_sound_is_refused_for_what_is_wrong_with_it() {
        let dir = scratch("own-sounds");
        let store = Store::at(&dir).unwrap();
        // A file that is no sound is said to be none, not to be too large.
        let text = dir.join("words.txt");
        std::fs::write(&text, b"these are words, not a sound").unwrap();
        assert_eq!(
            store.add_own_sound(&text, "words", "#b4553d").unwrap_err(),
            OwnSoundError::NotAudio
        );
        // One over the limit is said to be too large.
        let big = dir.join("big.wav");
        std::fs::write(&big, vec![0u8; crate::sounds::MAX_BYTES + 1]).unwrap();
        assert_eq!(
            store.add_own_sound(&big, "big", "#b4553d").unwrap_err(),
            OwnSoundError::TooLarge
        );
        // Neither is kept.
        assert!(store.own_sounds().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file that cannot be read is put aside as it is, never over
    /// another, and a new identity is made and kept: as the web client
    /// does. Where it cannot be moved, the new one is not kept.
    #[test]
    fn an_identity_file_that_cannot_be_read_is_put_aside() {
        let dir = scratch("identity-aside");
        let store = Store::at(&dir).unwrap();
        let (first, none) = store.identity_or_aside("Olivia").unwrap();
        assert!(none.is_none());
        std::fs::write(dir.join("identity.json"), "not an identity").unwrap();
        let (second, aside) = store.identity_or_aside("Olivia").unwrap();
        let aside = aside.unwrap();
        assert!(!aside.kept);
        assert_ne!(first.id(), second.id());
        assert_eq!(
            std::fs::read_to_string(dir.join(&aside.file)).unwrap(),
            "not an identity"
        );
        // The new one is kept: the next start reads it, and says nothing.
        let (third, none) = store.identity_or_aside("x").unwrap();
        assert_eq!(second.id(), third.id());
        assert!(none.is_none());
        // Bytes that are no text, and a file too large, are put aside too.
        std::fs::write(dir.join("identity.json"), [0xffu8, 0xfe, 0x00]).unwrap();
        let (_, aside) = store.identity_or_aside("x").unwrap();
        assert!(aside.is_some());
        std::fs::write(dir.join("identity.json"), vec![b' '; MAX_FILE as usize + 1]).unwrap();
        let (_, aside) = store.identity_or_aside("x").unwrap();
        assert!(aside.is_some());
        let aside_files = std::fs::read_dir(&dir)
            .unwrap()
            .filter(|e| {
                e.as_ref().is_ok_and(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .starts_with("identity.unreadable.")
                })
            })
            .count();
        assert_eq!(aside_files, 3, "each is kept, none written over another");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_identity_is_made_once_and_kept_private() {
        let dir = scratch("identity");
        let store = Store::at(&dir).unwrap();
        let first = store.identity("Olivia").unwrap();
        let again = Store::at(&dir).unwrap().identity("Someone else").unwrap();
        assert_eq!(first.id(), again.id());
        assert_eq!(again.name, "Olivia");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&dir.join("identity.json")), 0o600);
            assert_eq!(mode(&dir), 0o700);
        }
        // A file that is there and is no identity is not written over.
        std::fs::write(dir.join("identity.json"), "not an identity").unwrap();
        assert!(store.identity("x").is_err());
        assert_eq!(
            std::fs::read_to_string(dir.join("identity.json")).unwrap(),
            "not an identity"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_asks_for_attention_is_kept_and_starts_as_on_the_web() {
        let older: Prefs = serde_json::from_str("{}").unwrap();
        assert_eq!(older.attention, Attention::default());
        assert!(older.attention.join && older.attention.dm && older.attention.poke);
        assert!(!older.attention.stream && !older.attention.leave);
        // A switch that is not kept is its default.
        let some: Prefs =
            serde_json::from_str("{\"attention\":{\"join\":false,\"leave\":true}}").unwrap();
        assert_eq!(
            some.attention,
            Attention {
                join: false,
                dm: true,
                poke: true,
                stream: false,
                leave: true
            }
        );
        let text = serde_json::to_string(&some.clone().sane()).unwrap();
        let back: Prefs = serde_json::from_str(&text).unwrap();
        assert_eq!(back.attention, some.attention);
    }

    #[test]
    fn the_zoom_has_the_desktop_apps_steps_and_ends() {
        assert_eq!(zoom_factor(0), 1.0);
        assert!((zoom_factor(2) - 1.2).abs() < 1e-6);
        assert!((zoom_factor(ZOOM_MAX) - 1.2f32.powi(4)).abs() < 1e-4);
        assert!((zoom_factor(ZOOM_MIN) - 1.2f32.powi(-3)).abs() < 1e-4);
        assert_eq!(zoom_factor(i8::MAX), zoom_factor(ZOOM_MAX));
        assert_eq!(zoom_factor(i8::MIN), zoom_factor(ZOOM_MIN));
        assert_eq!(zoom_step(0, 1), 1);
        assert_eq!(zoom_step(0, -1), -1);
        assert_eq!(zoom_step(5, 0), 0);
        assert_eq!(zoom_step(ZOOM_MAX, 1), ZOOM_MAX);
        assert_eq!(zoom_step(ZOOM_MIN, -1), ZOOM_MIN);
        assert_eq!(zoom_step(i8::MAX, 1), ZOOM_MAX);
        // Whatever the file says, the zoom read is one there is.
        for (kept, read) in [("100", ZOOM_MAX), ("-100", ZOOM_MIN), ("3", 3)] {
            let prefs: Prefs = serde_json::from_str(&format!("{{\"zoom\":{kept}}}")).unwrap();
            assert_eq!(prefs.sane().zoom, read);
        }
        // What is no such number is no settings file.
        assert!(serde_json::from_str::<Prefs>("{\"zoom\":1000}").is_err());
        let older: Prefs = serde_json::from_str("{}").unwrap();
        assert_eq!(older.zoom, 0);
    }

    #[test]
    fn one_program_for_one_place_however_it_is_written() {
        let dir = std::env::temp_dir().join(format!("schatter-instance-{}", std::process::id()));
        let other = dir.join("other");
        std::fs::create_dir_all(&other).unwrap();
        let id = instance_id(&dir);
        assert!(id.starts_with("schatter-native-") && id.len() == 32, "{id}");
        assert!(id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
        assert_eq!(instance_id(&dir.join("other").join("..")), id);
        assert_eq!(instance_id(&dir.join(".")), id);
        assert_ne!(instance_id(&other), id);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn servers_are_kept_with_their_keys() {
        let dir = scratch("server");
        let store = Store::at(&dir).unwrap();
        assert!(store.list().is_empty());
        let a = Saved {
            address: canonical("https://Chat.Example.org:443/").unwrap(),
            server_id: "ab".repeat(32),
            name: "Harbour".into(),
            by_key: false,
        };
        assert_eq!(a.address, "https://chat.example.org");
        store.save_server(&a).unwrap();
        assert_eq!(store.list(), vec![(a.address.clone(), a.name.clone())]);
        // However the address is spelled, it is the same server.
        for spelling in [
            "chat.example.org",
            "https://chat.example.org/x",
            "HTTPS://CHAT.EXAMPLE.ORG",
        ] {
            let address = canonical(spelling).unwrap();
            assert_eq!(
                store.pin(&address).unwrap(),
                Some(a.server_id.clone()),
                "{spelling}"
            );
        }
        // Another port is another server, and without HTTPS it is none.
        assert!(canonical("http://chat.example.org").is_err());
        assert_eq!(
            store
                .pin(&canonical("https://chat.example.org:4747").unwrap())
                .unwrap(),
            None
        );

        // Going elsewhere does not forget the first one's key.
        let b = Saved {
            address: canonical("http://127.0.0.1:4747").unwrap(),
            server_id: "cd".repeat(32),
            name: "Home".into(),
            by_key: false,
        };
        store.save_server(&b).unwrap();
        assert_eq!(store.list().len(), 2);
        assert_eq!(store.pin(&a.address).unwrap(), Some(a.server_id.clone()));
        store.remove(&b.address).unwrap();
        assert_eq!(store.list().len(), 1);
        assert_eq!(store.pin(&a.address).unwrap(), Some(a.server_id.clone()));

        // What cannot be read is an error, not "no key known".
        std::fs::write(dir.join("server.json"), "{").unwrap();
        assert!(store.pin(&a.address).is_err());
        assert!(store.save_server(&a).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.join("server.json")).unwrap(),
            "{"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_voice_gate_is_kept() {
        let dir = scratch("gate");
        let store = Store::at(&dir).unwrap();
        assert_eq!(store.gate(), Settings::default());
        let chosen = Settings {
            mode: Mode::Always,
            threshold_db: -61,
            clean: false,
            level: false,
            hold_ms: 850,
        };
        store.save_gate(chosen).unwrap();
        assert_eq!(Store::at(&dir).unwrap().gate(), chosen);
        // The loudest level, -10 dB, and the quietest, -70, are kept too.
        for db in [
            schatter_gate::MAX_THRESHOLD_DB,
            schatter_gate::MIN_THRESHOLD_DB,
        ] {
            let edge = Settings {
                threshold_db: db,
                ..chosen
            };
            store.save_gate(edge).unwrap();
            assert_eq!(Store::at(&dir).unwrap().gate(), edge);
        }
        // Decibels are kept, and what an older version kept as a step
        // (4 dB each) is read as its level, held to the range.
        store.save_gate(chosen).unwrap();
        let kept = std::fs::read_to_string(dir.join("voice.json")).unwrap();
        assert!(kept.contains(r#""threshold": -61"#) && !kept.contains("sensitivity"));
        for (text, db) in [
            (r#"{"send":"voice","sensitivity":9,"clean":true}"#, -66),
            (r#"{"send":"voice","sensitivity":-5,"clean":true}"#, -10),
            (r#"{"send":"voice","sensitivity":250,"clean":true}"#, -70),
            (r#"{"send":"voice","sensitivity":-250,"clean":true}"#, -10),
            (r#"{"send":"voice","threshold":-47,"clean":true}"#, -47),
            (
                r#"{"send":"voice","threshold":-47,"sensitivity":2,"clean":true}"#,
                -47,
            ),
            (r#"{"send":"voice","threshold":99999,"clean":true}"#, -10),
            (r#"{"send":"voice","threshold":-99999,"clean":true}"#, -70),
            (r#"{"send":"voice","clean":true}"#, -45),
        ] {
            std::fs::write(dir.join("voice.json"), text).unwrap();
            assert_eq!(i32::from(store.gate().threshold_db), db, "{text}");
        }
        // Whatever is in the file, the settings are valid ones.
        for text in [
            "{",
            "[]",
            r#"{"send":"always","sensitivity":250,"clean":true}"#,
            r#"{"send":"always","sensitivity":-250,"clean":true}"#,
            r#"{"send":"loud","sensitivity":3,"clean":false}"#,
            r#"{"send":1}"#,
        ] {
            std::fs::write(dir.join("voice.json"), text).unwrap();
            let read = store.gate();
            assert!(
                (schatter_gate::MIN_THRESHOLD_DB..=schatter_gate::MAX_THRESHOLD_DB)
                    .contains(&read.threshold_db),
                "{text}"
            );
            assert_eq!(read.hold_ms, schatter_gate::HOLD_MS, "{text}");
        }
        // The hold is held to its range, whatever the file says.
        for (hold, read) in [
            (0u64, 100),
            (99_999, 1500),
            (4_294_967_295, 1500),
            (420, 400),
        ] {
            let text = format!(r#"{{"send":"voice","sensitivity":3,"clean":true,"hold":{hold}}}"#);
            std::fs::write(dir.join("voice.json"), text).unwrap();
            assert_eq!(store.gate().hold_ms, read, "{hold}");
        }
        std::fs::write(
            dir.join("voice.json"),
            r#"{"send":"loud","sensitivity":3,"clean":false}"#,
        )
        .unwrap();
        assert_eq!(store.gate().mode, Mode::Voice);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_rail_is_kept_in_order() {
        let dir = scratch("rail");
        let store = Store::at(&dir).unwrap();
        // A file from before the list: its one server is the list.
        std::fs::write(
            dir.join("server.json"),
            format!(
                r#"{{"last":"https://a.org","known":[{{"address":"https://a.org","server_id":"{}","name":"A"}}]}}"#,
                "ab".repeat(32)
            ),
        )
        .unwrap();
        assert_eq!(
            store.list(),
            vec![("https://a.org".to_owned(), "A".to_owned())]
        );
        let b = Saved {
            address: "https://b.org".into(),
            server_id: "cd".repeat(32),
            name: "B".into(),
            by_key: false,
        };
        store.save_server(&b).unwrap();
        store.set_active("https://b.org").unwrap();
        assert_eq!(store.list().len(), 2);
        assert_eq!(store.active().as_deref(), Some("https://b.org"));
        store.remove("https://a.org").unwrap();
        assert_eq!(
            store.list(),
            vec![("https://b.org".to_owned(), "B".to_owned())]
        );
        // Out of the rail, but its key is kept.
        assert!(store.pin("https://a.org").unwrap().is_some());
        store.unpin("https://a.org").unwrap();
        assert!(store.pin("https://a.org").unwrap().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn contacts_outlive_whatever_becomes_of_the_settings() {
        let dir = scratch("contacts-apart");
        let store = Store::at(&dir).unwrap();
        let contacts = BTreeMap::from([("ab".repeat(32), "Ada".to_owned())]);
        store.save_prefs(&Prefs::default()).unwrap();
        store.save_contacts(&contacts).unwrap();
        // Written by a version that does not know them; one setting of a
        // wrong type; no settings at all.
        for settings in [r#"{"theme":"plum"}"#, r#"{"theme":5}"#, "{"] {
            std::fs::write(dir.join("settings.json"), settings).unwrap();
            store.save_prefs(&store.prefs()).unwrap();
            assert_eq!(store.contacts().unwrap(), contacts, "{settings}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn contacts_are_bounded_cleaned_and_put_aside_when_damaged() {
        let dir = scratch("contacts");
        let store = Store::at(&dir).unwrap();
        let path = dir.join("contacts.json");
        let (ada, eve) = ("ab".repeat(32), "cd".repeat(32));
        assert!(store.contacts().unwrap().is_empty());
        std::fs::write(
            &path,
            serde_json::json!({ "x": "Ada", &ada: " Ada ", &eve: 5 }).to_string(),
        )
        .unwrap();
        let read = store.contacts().unwrap();
        assert_eq!(read.len(), 2);
        assert_eq!(saved_as(&read, &ada, "Ada"), None);
        assert_eq!(saved_as(&read, &ada, "Eve"), Some("Ada"));
        assert_eq!(saved_as(&read, &eve, "Ada"), None);
        // As many as are kept, with the longest names, are read again.
        let id = |n: usize| format!("{n:064x}");
        let mut full: BTreeMap<_, _> = (0..MAX_CONTACTS)
            .map(|n| (id(n), "\u{1f469}".repeat(32)))
            .collect();
        store.save_contacts(&full).unwrap();
        assert_eq!(store.contacts().unwrap(), full);
        full.insert(ada, "Ada".into());
        assert!(store.save_contacts(&full).is_err());
        // What is no list is kept as it is, and a new one begins.
        let aside = || {
            std::fs::read_dir(&dir)
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| p.to_string_lossy().contains("contacts.unreadable."))
                .map(|p| std::fs::read(p).unwrap())
                .collect::<Vec<_>>()
        };
        for (n, damaged) in [&b"{"[..], b"7", b"\xff"].into_iter().enumerate() {
            std::fs::write(&path, damaged).unwrap();
            assert!(store.contacts().unwrap().is_empty());
            assert!(!path.exists());
            assert_eq!(aside().len(), n + 1);
            assert!(aside().iter().any(|kept| kept == damaged));
        }
        // What cannot be read now is neither moved nor taken for none.
        std::fs::create_dir(&path).unwrap();
        assert!(store.contacts().is_err() && path.is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_are_held_to_their_ranges() {
        let dir = scratch("prefs");
        let store = Store::at(&dir).unwrap();
        assert_eq!(store.prefs(), Prefs::default());
        let mut prefs = Prefs {
            theme: "plum".into(),
            ..Prefs::default()
        };
        prefs.volumes.insert("ab".repeat(32), 1.5);
        store.save_prefs(&prefs).unwrap();
        assert_eq!(store.prefs(), prefs);
        std::fs::write(
            dir.join("settings.json"),
            r#"{"theme":"neon","cue_volume":9,"language":"xx","screen_fps":7,"accent":{"hue":-30,"chroma":5},"volumes":{"x":1}}"#,
        )
        .unwrap();
        let read = store.prefs();
        assert_eq!(read.theme, "system");
        assert_eq!(read.cue_volume, 1.0);
        assert_eq!(read.language, "system");
        assert_eq!(read.screen_fps, 30);
        assert!(read.volumes.is_empty());
        let accent = read.accent.unwrap();
        assert!((accent.hue - 330.0).abs() < 0.01 && accent.chroma <= crate::ui::theme::MAX_CHROMA);
        assert_eq!(read.share_programs, None);
        // The switches for attention: each its default unless it is a switch.
        assert_eq!(read.attention, Attention::default());
        for (stored, join, leave) in [
            (
                r#"{"attention":{"join":false,"leave":true,"dm":"yes","poke":null,"x":1}}"#,
                false,
                true,
            ),
            (r#"{"attention":[true]}"#, true, false),
            (
                r#"{"attention":7,"less_motion":true,"notify_reactions":true}"#,
                true,
                false,
            ),
        ] {
            std::fs::write(dir.join("settings.json"), stored).unwrap();
            let read = store.prefs();
            assert_eq!(
                (read.attention.join, read.attention.leave),
                (join, leave),
                "{stored}"
            );
            assert!(read.attention.dm && read.attention.poke && !read.attention.stream);
        }
        assert!(store.prefs().less_motion && store.prefs().notify_reactions);
        // The programs a share is to carry the sound of: 32 names at
        // most, the newest, each once, none longer than a name can be.
        let mut names: Vec<String> = (0..500).map(|n| format!("program {n}")).collect();
        names.extend([
            "".into(),
            "x".repeat(81),
            "a\nb".into(),
            "program 499".into(),
        ]);
        names.push("é".repeat(80));
        std::fs::write(
            dir.join("settings.json"),
            serde_json::json!({ "share_programs": names }).to_string(),
        )
        .unwrap();
        let kept = store.prefs().share_programs.unwrap();
        assert_eq!(kept.len(), schatter_share::MAX_PROGRAMS);
        assert_eq!(kept[0], "program 469");
        assert_eq!(kept[30], "program 499");
        assert_eq!(kept[31], "é".repeat(80));
        // Nothing picked is not every program.
        std::fs::write(dir.join("settings.json"), r#"{"share_programs":[]}"#).unwrap();
        assert_eq!(store.prefs().share_programs, Some(Vec::new()));
        std::fs::write(dir.join("settings.json"), "{").unwrap();
        assert_eq!(store.prefs(), Prefs::default());
        store.save_avatar(None, Some(b"png")).unwrap();
        assert_eq!(store.avatar(None).as_deref(), Some(&b"png"[..]));
        store.save_avatar(None, None).unwrap();
        assert_eq!(store.avatar(None), None);
        // The card's picture: nothing decided, one chosen, taken away, and
        // forgotten again with another identity.
        assert_eq!(store.card(None), None);
        store.save_card(None, Some(b"png")).unwrap();
        assert_eq!(store.card(None), Some(Some(b"png".to_vec())));
        store.save_card(None, None).unwrap();
        assert_eq!(store.card(None), Some(None));
        store.forget_card(None).unwrap();
        assert_eq!(store.card(None), None);
        store.forget_card(None).unwrap();
        // One larger than a picture is kept is not read.
        std::fs::write(dir.join("card"), vec![1u8; MAX_PICTURE as usize + 1]).unwrap();
        assert_eq!(store.card(None), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_so_many_servers_are_kept() {
        let dir = scratch("many");
        let store = Store::at(&dir).unwrap();
        for n in 0..MAX_KNOWN + 5 {
            store
                .save_server(&Saved {
                    address: format!("https://s{n}.example.org"),
                    server_id: "ab".repeat(32),
                    name: String::new(),
                    by_key: false,
                })
                .unwrap();
        }
        assert_eq!(store.pin("https://s0.example.org").unwrap(), None);
        assert!(store.pin("https://s5.example.org").unwrap().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // fix-08: native storage.

    /// R12-1: a server's name is cut to what is shown; what is written
    /// can always be read back, and the other servers stay.
    #[test]
    fn fix08_a_long_server_name_is_cut_and_the_file_stays_readable() {
        let dir = scratch("fix08-name");
        let store = Store::at(&dir).unwrap();
        let a = Saved {
            address: "https://a.example.org".into(),
            server_id: "a".repeat(64),
            name: "A".into(),
            by_key: false,
        };
        let b = Saved {
            address: "https://b.example.org".into(),
            server_id: "b".repeat(64),
            name: format!("\u{7}{}", "B".repeat(1 << 20)),
            by_key: false,
        };
        store.save_server(&a).unwrap();
        store.save_server(&b).unwrap();
        assert_eq!(store.pin(&a.address), Ok(Some(a.server_id.clone())));
        assert_eq!(store.pin(&b.address), Ok(Some(b.server_id.clone())));
        let list = store.list();
        assert_eq!(list.len(), 2);
        assert_eq!(list[1].1, "B".repeat(MAX_SAVED_NAME));
        assert!(std::fs::metadata(dir.join("server.json")).unwrap().len() <= MAX_FILE);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R12-1: a file written before names were cut, larger than is read,
    /// is mended with its keys, not refused for ever.
    #[test]
    fn fix08_a_file_too_large_from_before_is_mended() {
        let dir = scratch("fix08-large");
        std::fs::create_dir_all(&dir).unwrap();
        let text = format!(
            r#"{{"known":[{{"address":"https://a.org","server_id":"{}","name":"A"}},{{"address":"https://b.org","server_id":"{}","name":"{}"}}],"list":["https://a.org","https://b.org"],"active":"https://a.org"}}"#,
            "ab".repeat(32),
            "cd".repeat(32),
            "N".repeat(300 * 1024)
        );
        std::fs::write(dir.join("server.json"), text).unwrap();
        let store = Store::at(&dir).unwrap();
        assert!(store.servers_readable().is_ok());
        assert_eq!(store.pin("https://a.org"), Ok(Some("ab".repeat(32))));
        assert_eq!(store.pin("https://b.org"), Ok(Some("cd".repeat(32))));
        assert_eq!(store.list().len(), 2);
        assert_eq!(store.active().as_deref(), Some("https://a.org"));
        assert!(std::fs::metadata(dir.join("server.json")).unwrap().len() <= MAX_FILE);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R12-1: what cannot be read at all is said, so that the person can
    /// be told, rather than shown an empty rail.
    #[test]
    fn fix08_a_file_that_cannot_be_read_is_said() {
        let dir = scratch("fix08-unreadable");
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::at(&dir).unwrap();
        assert!(store.servers_readable().is_ok());
        std::fs::write(dir.join("server.json"), "{").unwrap();
        let why = store.servers_readable().unwrap_err();
        assert!(why.contains("server.json"), "{why}");
        // A larger file than even a mended one may be.
        let big = vec![b' '; MAX_MEND as usize + 10];
        std::fs::write(dir.join("server.json"), big).unwrap();
        assert!(store.servers_readable().is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R12-4: a file torn by two writers (as before there was a lock) is
    /// whole up to the other's tail: its keys are kept, and it is written
    /// back whole.
    #[test]
    fn fix08_a_torn_file_is_mended_without_losing_pins() {
        let dir = scratch("fix08-torn");
        std::fs::create_dir_all(&dir).unwrap();
        let whole = format!(
            r#"{{"known":[{{"address":"https://s.org","server_id":"{}","name":"S"}}],"list":["https://s.org"],"active":null}}"#,
            "ef".repeat(32)
        );
        std::fs::write(dir.join("server.json"), format!("{whole}ll\n}}")).unwrap();
        let store = Store::at(&dir).unwrap();
        assert_eq!(store.pin("https://s.org"), Ok(Some("ef".repeat(32))));
        let text = std::fs::read_to_string(dir.join("server.json")).unwrap();
        assert!(serde_json::from_str::<serde_json::Value>(&text).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R12-4, R12-13: every write has a temporary file of its own, and
    /// none is left behind.
    #[test]
    fn fix08_writes_at_once_leave_whole_files() {
        let dir = scratch("fix08-writes");
        let store = std::sync::Arc::new(Store::at(&dir).unwrap());
        let writers: Vec<_> = (0..4)
            .map(|w| {
                let store = store.clone();
                std::thread::spawn(move || {
                    for i in 0..200 {
                        let prefs = Prefs {
                            theme: if (w + i) % 2 == 0 { "plum" } else { "system" }.into(),
                            ..Prefs::default()
                        };
                        store.save_prefs(&prefs).unwrap();
                    }
                })
            })
            .collect();
        for w in writers {
            w.join().unwrap();
        }
        let text = std::fs::read_to_string(dir.join("settings.json")).unwrap();
        assert!(serde_json::from_str::<Prefs>(&text).is_ok());
        let left: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(left.is_empty(), "{left:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R12-7: a server reached again with nothing new is not written.
    #[test]
    fn fix08_a_server_saved_again_unchanged_is_not_written() {
        let dir = scratch("fix08-unchanged");
        let store = Store::at(&dir).unwrap();
        let a = Saved {
            address: "https://a.org".into(),
            server_id: "ab".repeat(32),
            name: "A".into(),
            by_key: false,
        };
        store.save_server(&a).unwrap();
        let path = dir.join("server.json");
        let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        store.save_server(&a).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            modified
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
