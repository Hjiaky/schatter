//! The settings (`SettingsDialog.svelte`): profile, voice, screen,
//! messages, look, about. What is set here is this device's, kept in
//! `settings.json`; the name and the picture go to every server.

use rune::{
    Align, Cursor, Cx, Drag, El, FileDialogOptions, KeyEvent, Link, Phase, ScrollSpec, Span,
    TextEdit, TextStyle, Tx, col, el, rich, row, text, text_input,
};

use super::dialogs::Then;
use super::i18n::{LOCALES, t, tn, tp};
use super::identity::Taken;
use super::parts::{self, Kind, Named, Reach};
use super::theme::*;
use super::{Client, Dialog, cut};
use crate::elsewhere::{Standing, Way};
use crate::net::{Cmd, Key};
use crate::store::Accent;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Profile,
    Voice,
    Camera,
    Screen,
    Messages,
    Look,
    About,
}

pub struct SettingsDialog {
    pub tab: Tab,
    pub name: TextEdit,
    /// Waiting for the key to use for push to talk.
    pub capturing: bool,
    /// Waiting for a key that works in other programs: for mute (false)
    /// or deafen (true).
    pub capturing_global: Option<bool>,
    /// The keys the desktop did not give.
    pub refused: Vec<String>,
    /// The key just pressed for mute (false) or deafen (true) was refused:
    /// the one before is kept, and this is said.
    pub taken: Option<bool>,
    /// The select whose list is open, by its key.
    pub open_select: Option<&'static str>,
    /// The key pressed for mute (false) or deafen (true) was one that
    /// cannot be used.
    pub unusable: Option<bool>,
    /// What came of the last thing done in the profile (a picture
    /// refused, the identity exported or imported), said where it was
    /// done, not behind the dialog.
    pub note: Option<Note>,
}

/// A line in the profile under what it is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub about: NoteAbout,
    /// Said as an alert (`role="alert"`), in the colour of an error;
    /// else politely, as a status.
    pub error: bool,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteAbout {
    Picture,
    Identity,
}

impl SettingsDialog {
    pub fn new(client: &Client) -> Self {
        Self {
            // The page left last, as the web client opens it again (for as
            // long as the program runs); the first time, Profile.
            tab: client.last_settings_tab,
            name: TextEdit::new(client.self_in_view().name.clone()),
            capturing: false,
            capturing_global: None,
            refused: Vec::new(),
            taken: None,
            open_select: None,
            unusable: None,
            note: None,
        }
    }
}

/// Whose picture is being chosen.
#[derive(Clone)]
pub enum PictureFor {
    Me,
    Server(Key),
}

/// A key as the settings name it (`prefs.ptt_key`): in small letters, as
/// they were always kept ("f8", "space", "a", "`"). A modifier alone is a
/// key as the web client's `KeyboardEvent.code` has it ("controlleft",
/// "shiftright"); Caps Lock is named by `capslock`, which no key event
/// brings. `None` for what is no key to hold: Fn, a media key.
pub fn key_name(key: &rune::Key) -> Option<String> {
    use rune::Key as K;
    let of_char = |c: char| match c {
        ' ' => "space".to_owned(),
        c => c.to_lowercase().collect(),
    };
    Some(match key {
        K::Text(typed) => {
            let mut chars = typed.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else {
                return None;
            };
            of_char(c)
        }
        K::Command(c) => of_char(*c),
        K::Function(n) => format!("f{n}"),
        K::Enter => "enter".into(),
        K::Backspace => "backspace".into(),
        K::Delete => "delete".into(),
        K::Left => "left".into(),
        K::Right => "right".into(),
        K::Up => "up".into(),
        K::Down => "down".into(),
        K::Home => "home".into(),
        K::End => "end".into(),
        K::PageUp => "pageup".into(),
        K::PageDown => "pagedown".into(),
        K::Insert => "insert".into(),
        K::Escape => "escape".into(),
        K::Tab => "tab".into(),
        K::Modifier { modifier, .. } => {
            use rune::Modifier as M;
            match modifier {
                M::ShiftLeft => "shiftleft",
                M::ShiftRight => "shiftright",
                M::ControlLeft => "controlleft",
                M::ControlRight => "controlright",
                M::AltLeft => "altleft",
                M::AltRight => "altright",
                M::SuperLeft => "superleft",
                M::SuperRight => "superright",
                _ => return None,
            }
            .into()
        }
        _ => return None,
    })
}

/// A key as `key_name` names it, by the character it types with nothing
/// held, so that Shift held while it is pressed or let go names the same
/// key ("`", not "~"). In a key handler only: `tx` knows the key there.
pub fn key_base_name(e: &rune::KeyEvent, tx: &rune::Tx) -> Option<String> {
    based_name(tx.key_base(), &e.key)
}

fn based_name(base: Option<char>, key: &rune::Key) -> Option<String> {
    match base {
        Some(c) => key_name(&rune::Key::Command(c)),
        None => key_name(key),
    }
}

/// A key as its button names it (`keyLabel` on the web): a letter in
/// capitals, `F8`, the space bar by its name.
pub fn key_label(name: &str) -> String {
    match name {
        "space" => t("settings.keyName.space"),
        "capslock" => t("settings.keyName.capsLock"),
        "controlleft" => t("settings.keyName.leftCtrl"),
        "controlright" => t("settings.keyName.rightCtrl"),
        "shiftleft" => t("settings.keyName.leftShift"),
        "shiftright" => t("settings.keyName.rightShift"),
        "altleft" => t("settings.keyName.leftAlt"),
        "altright" => t("settings.keyName.rightAlt"),
        "superleft" => t("native.keyName.leftSuper"),
        "superright" => t("native.keyName.rightSuper"),
        _ => {
            let mut chars = name.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => c.to_uppercase().collect(),
                (Some('f'), Some(d)) if d.is_ascii_digit() => name.to_uppercase(),
                (Some(c), Some(_)) => c.to_uppercase().chain(name.chars().skip(1)).collect(),
                _ => name.to_owned(),
            }
        }
    }
}

/// Quick picks for an accent of one's own (`ACCENT_PICKS` in
/// `client/src/lib/themes.ts`): what they are called, hue, chroma.
pub const ACCENT_PICKS: [(&str, f32, f32); 8] = [
    ("red", 27.0, 0.2),
    ("orange", 55.0, 0.17),
    ("yellow", 95.0, 0.17),
    ("green", 140.0, 0.16),
    ("teal", 190.0, 0.12),
    ("blue", 255.0, 0.16),
    ("violet", 300.0, 0.17),
    ("pink", 350.0, 0.17),
];

/// The steps of the strength slider: 0 to the most in steps of 0.005.
const CHROMA_STEPS: f32 = 60.0;

/// The strength so many steps up, held to the range.
fn chroma_at(steps: f32) -> f32 {
    let steps = if steps.is_finite() { steps } else { 0.0 };
    steps.clamp(0.0, CHROMA_STEPS).round() / CHROMA_STEPS * MAX_CHROMA
}

/// The hue a slider stands at, in whole degrees from 0 to 359.
fn hue_at(degrees: f32) -> f32 {
    if degrees.is_finite() {
        degrees.clamp(0.0, 359.0).round()
    } else {
        0.0
    }
}

/// Where a level stands on the meter: -70 dB is the left end, -10 dB the
/// right, as on the web.
fn on_meter(db: f32) -> f32 {
    if db.is_finite() {
        ((db + 70.0) / 60.0).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// The level, in whole decibels, nearest to `part` of the meter, which
/// runs the web's whole range, -70 dB to -10 dB, in steps of 1 dB.
fn nearest(part: f32) -> i8 {
    let part = if part.is_finite() { part } else { 0.0 };
    (-70.0 + 60.0 * part.clamp(0.0, 1.0)).round() as i8
}

/// The steps of the hold slider above the shortest hold.
const HOLD_STEPS: u16 =
    (schatter_gate::MAX_HOLD_MS - schatter_gate::MIN_HOLD_MS) / schatter_gate::HOLD_STEP_MS;

/// The hold so many steps from the shortest, held to the range.
fn hold_at(steps_up: f32) -> u16 {
    let up = steps_up.clamp(0.0, f32::from(HOLD_STEPS)).round() as u16;
    schatter_gate::MIN_HOLD_MS.saturating_add(up.saturating_mul(schatter_gate::HOLD_STEP_MS))
}

/// The steps a hold is from the shortest.
fn held(ms: u16) -> f32 {
    f32::from(ms.saturating_sub(schatter_gate::MIN_HOLD_MS))
        / f32::from(schatter_gate::HOLD_STEP_MS)
}

/// The width of the window, in points, up to which the settings fold their
/// pages above what they hold (`max-width: 640px` on the web).
const NARROW: f32 = 640.0;

/// The settings dialog that is open, for a handler.
fn settings(s: &mut Client) -> Option<&mut SettingsDialog> {
    match &mut s.dialog {
        Some(Dialog::Settings(d)) => Some(d),
        _ => None,
    }
}

/// Whether the key a desktop says it uses is the one it was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Took {
    Same,
    Other,
    /// Not to be told from what the desktop calls it.
    Unsure,
}

/// The names the key to talk goes by: as the settings say it, and as the
/// desktop is asked for it (xkbcommon's: `space`, `dead_circumflex`).
fn key_names(key: &str) -> [String; 2] {
    [key_label(key), crate::elsewhere::asked_as(key)]
}

/// Whether the desktop took the key asked for, which goes by `names`. What a
/// desktop says is meant for reading ("F8", "Press F8") and may be in any
/// language (`tookKey` in `keys.ts`).
fn took(stands: Option<&Standing>, names: &[String]) -> Took {
    let Some(Standing::Heard(Some(used))) = stands else {
        return Took::Same;
    };
    let plain = |s: &str| s.trim().to_lowercase().replace('_', " ");
    let used = plain(used);
    let same = |name: &String| {
        let name = plain(name);
        !name.is_empty() && (used == name || used.ends_with(&format!(" {name}")))
    };
    // One sign, or a key with a number: those are called the same everywhere.
    let f_key = |word: &str| {
        word.strip_prefix('f')
            .is_some_and(|n| matches!(n.len(), 1 | 2) && n.bytes().all(|b| b.is_ascii_digit()))
    };
    if names.iter().any(same) {
        Took::Same
    } else if used.chars().count() == 1
        || used
            .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
            .any(f_key)
    {
        Took::Other
    } else {
        Took::Unsure
    }
}

/// Where the key to talk is heard. A desktop that hands it on keeps it from
/// every text field, ours too, so nothing is said of those.
fn ptt_says(
    way: Option<Way>,
    stands: Option<&Standing>,
    elsewhere: bool,
    names: &[String],
) -> &'static str {
    match way {
        Some(Way::Portal) if elsewhere && took(stands, names) != Took::Same => {
            "settings.voice.pttHintPortalOther"
        }
        Some(Way::Portal) if elsewhere && stands != Some(&Standing::Refused) => {
            "settings.voice.pttHintPortal"
        }
        Some(Way::Portal) => "settings.voice.pttHint",
        _ if elsewhere => "settings.voice.pttHintAlso",
        _ => "settings.voice.pttHint",
    }
}

/// A number of tenths as the language writes it: `1.5`, `1,5`, `2`.
pub(super) fn tenths(n: u32) -> String {
    let point = if super::i18n::language() == "de" {
        ","
    } else {
        "."
    };
    match (n / 10, n % 10) {
        (whole, 0) => whole.to_string(),
        (whole, part) => format!("{whole}{point}{part}"),
    }
}

impl Client {
    /// Wears an accent of one's own, or the theme's; kept once `keep`
    /// says so (a slider is let go of).
    fn wear_accent(&mut self, accent: Option<Accent>, keep: bool, tx: &mut Tx) {
        self.prefs.accent = accent;
        if keep {
            self.trace(|| match accent {
                Some(a) => format!("accent {} {}", a.hue, a.chroma),
                None => "accent none".to_owned(),
            });
            self.save_prefs();
        }
        self.apply_look(tx);
    }

    fn rename(&mut self, name: String, _tx: &mut Tx) {
        // A name a server would refuse is said by the dialog, and not sent;
        // nor is the one in use.
        let limit = self.own_name_limit();
        let Some(name) = crate::names::sendable(&name, limit) else {
            return;
        };
        let who = self.self_in_view().id.clone();
        if name == self.self_in_view().name {
            return;
        }
        if let Some(d) = settings(self) {
            d.name = TextEdit::new(name.clone());
        }
        self.named(&who, &name);
        self.send(Cmd::SetName { who, name });
        // Every server of it is told: said of the program, not of one.
        self.say_on(None, &t("common.done"), false);
    }

    /// Asks for a picture, makes it fit (a square for a person, the
    /// shape it has for a server), and sends it.
    pub(super) fn choose_picture(&mut self, whose: PictureFor, tx: &mut Tx) {
        let limit = match &whose {
            PictureFor::Me => self
                .servers
                .iter()
                .filter_map(|s| s.state.as_ref().map(|st| st.server.limits))
                .map(|l| (l.avatar, l.avatar_side))
                // The least of each: a tuple's least is by its bytes alone.
                .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1)))
                .unwrap_or((256 * 1024, 1024)),
            PictureFor::Server(key) => self
                .server(key)
                .and_then(|s| s.state.as_ref())
                .map_or((256 * 1024, 1024), |st| {
                    (st.server.limits.avatar, st.server.limits.avatar_side)
                }),
        };
        tx.open_file(picture_files(), move |this: &mut Client, picked, _tx| {
            let path = match picked {
                Ok(Some(path)) => path,
                Ok(None) => return,
                Err(e) => {
                    let why = super::no_file_window(&e);
                    let said = match whose {
                        PictureFor::Me => {
                            this.profile_note(NoteAbout::Picture, Some((true, why.clone())))
                        }
                        PictureFor::Server(_) => this.server_icon_error(&whose, Some(why.clone())),
                    };
                    if !said {
                        this.say_notice(why);
                    }
                    return;
                }
            };
            this.server_icon_error(&whose, None);
            let square = matches!(whose, PictureFor::Me);
            if square {
                this.profile_note(NoteAbout::Picture, None);
            }
            // shortcut: made ready here, where the window waits for it
            // (a file of at most 32 MB); on a thread of its own once
            // the window has a way to hear from one.
            match prepare_picture(&path, square, limit.0, limit.1) {
                Ok(data) => match &whose {
                    PictureFor::Me => {
                        let who = this.self_in_view().id.clone();
                        this.send(Cmd::SetAvatar {
                            who,
                            data: Some(data),
                        });
                    }
                    PictureFor::Server(key) => {
                        use base64::Engine;
                        let data = base64::engine::general_purpose::STANDARD.encode(&data);
                        this.send(Cmd::Request {
                            server: key.clone(),
                            request: schatter_core::wire::Request::SetIcon { data: Some(data) },
                        });
                    }
                },
                Err(why) => {
                    let said = match whose {
                        PictureFor::Me => {
                            this.profile_note(NoteAbout::Picture, Some((true, why.clone())))
                        }
                        PictureFor::Server(_) => this.server_icon_error(&whose, Some(why.clone())),
                    };
                    if !said {
                        this.say_notice(why);
                    }
                }
            }
        });
    }

    /// Says why a server's picture could not be used under it in the
    /// server's settings, as the web client does, where they are still
    /// open for that server; `None` takes it away. Whether it was said.
    fn server_icon_error(&mut self, whose: &PictureFor, why: Option<String>) -> bool {
        icon_error_in(&mut self.dialog, whose, why)
    }

    /// Says what came of something done in the profile under what it is
    /// about, where the settings are open (also under a question asked
    /// over them); `None` takes it away. Whether it was said there.
    pub(super) fn profile_note(&mut self, about: NoteAbout, said: Option<(bool, String)>) -> bool {
        if let Some((_, text)) = &said {
            self.trace(|| format!("profile {text}"));
        }
        let note = said.map(|(error, text)| Note { about, error, text });
        note_in(&mut self.dialog, &mut self.dialog_under, about, note)
    }

    /// [`Self::profile_note`], or a notice where the settings are not
    /// open.
    pub(super) fn profile_say(&mut self, about: NoteAbout, error: bool, text: String) {
        if !self.profile_note(about, Some((error, text.clone()))) {
            // Of the program, not of a server: shown on every one.
            self.say_on(None, &text, error);
        }
    }

    /// Asks for an identity's file (one this program wrote, or the web
    /// client's), and offers to keep it.
    fn import_identity(&mut self, tx: &mut Tx) {
        // Some desktops take many seconds to open it the first time.
        self.profile_note(NoteAbout::Identity, Some((false, t("native.file.window"))));
        self.choose_identity(Taken::Offer, tx);
    }

    /// An identity out of a file (picked, dropped, or opened with this
    /// program): asked whether to keep it, or said why not.
    pub(super) fn offer_identity(&mut self, identity: schatter_core::Identity, tx: &mut Tx) {
        if let Some(v) = self.selves.iter().find(|v| v.id == identity.id()) {
            let name = v.name.clone();
            self.profile_say(
                NoteAbout::Identity,
                false,
                tp("native.identity.already", &[("name", &name)]),
            );
            return;
        }
        if self.selves.len() > crate::store::MAX_IDENTITIES {
            self.profile_say(NoteAbout::Identity, true, t("native.identity.tooMany"));
            return;
        }
        let name = if identity.name.trim().is_empty() {
            t("native.identity.unnamed")
        } else {
            cut(&identity.name, 32)
        };
        let confirm = super::dialogs::Confirm {
            title: tp("native.identity.importTitle", &[("name", &name)]),
            body: tp(
                "native.identity.importBody",
                &[("short", &parts::fingerprint(identity.id()))],
            ),
            action: t("native.identity.import"),
            danger: false,
            then: Then::ImportIdentity(Box::new(identity)),
        };
        self.open_over(super::Dialog::Confirm(confirm), tx);
    }

    /// Keeps `identity` beside one's others; it goes to no server until
    /// one is chosen for it.
    pub(super) fn keep_identity(&mut self, mut identity: schatter_core::Identity) {
        // A file without a name: the one in view's, until it is changed.
        if identity.name.trim().is_empty() {
            identity.name = self.self_in_view().name.clone();
        }
        let said = tp("native.identity.added", &[("name", &identity.name)]);
        self.profile_say(NoteAbout::Identity, false, said);
        self.send(Cmd::AddIdentity(identity));
    }

    /// Makes another identity, called as the one in view, and keeps it.
    fn new_identity(&mut self) {
        if self.selves.len() > crate::store::MAX_IDENTITIES {
            self.profile_say(NoteAbout::Identity, true, t("native.identity.tooMany"));
            return;
        }
        let name = self.self_in_view().name.clone();
        let Ok(identity) = schatter_core::Identity::generate(&name) else {
            return;
        };
        let said = tp(
            "native.identity.made",
            &[("short", &parts::fingerprint(identity.id()))],
        );
        self.profile_say(NoteAbout::Identity, false, said);
        self.send(Cmd::AddIdentity(identity));
    }

    /// Asks before an identity is forgotten, with a way to export it
    /// first.
    fn ask_remove_identity(&mut self, id: String, tx: &mut Tx) {
        let Some(v) = self.selves.iter().find(|v| v.id == id) else {
            return;
        };
        let first = self
            .selves
            .first()
            .map_or(String::new(), |f| cut(&f.name, 32));
        let confirm = super::dialogs::Confirm {
            title: tp(
                "native.identity.removeTitle",
                &[("name", &cut(&v.name, 32))],
            ),
            body: tp(
                "native.identity.removeBody",
                &[("short", &parts::fingerprint(&v.id)), ("first", &first)],
            ),
            action: t("common.remove"),
            danger: true,
            then: Then::RemoveIdentity { id, exported: None },
        };
        self.open_over(super::Dialog::Confirm(confirm), tx);
    }

    /// At the first start: `identity` (from a file) is the first, in place
    /// of the one made for the start; the file of that one is kept beside
    /// it (`Store::replace_identity`).
    pub(super) fn take_first_identity(&mut self, identity: schatter_core::Identity) {
        if let Err(e) = self.store.replace_identity(&identity) {
            self.say_on(None, &e, true);
            return;
        }
        self.is_now(&identity);
        self.send(Cmd::SetIdentity(identity));
    }

    /// The first identity is `identity` from now on, as the window knows
    /// it.
    pub(super) fn is_now(&mut self, identity: &schatter_core::Identity) {
        self.me = identity.id().to_owned();
        self.inbox.set_user(&self.me.clone());
        self.my_name = identity.name.clone();
        if let Some(first) = self.selves.first_mut() {
            first.id = identity.id().to_owned();
            first.name = identity.name.clone();
        }
    }

    /// Takes the identity files out of `paths` (by what is in them): none
    /// is ever attached or uploaded, for it holds the key. The first is
    /// offered to keep instead.
    pub(super) fn keep_identities_back(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        tx: &mut Tx,
    ) -> Vec<std::path::PathBuf> {
        let (ids, rest): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| holds_identity(p));
        if let Some(first) = ids.first() {
            self.trace(|| "identity file held back".into());
            self.say_on(None, &t("native.identity.neverSent"), false);
            self.identity_file(first, tx);
        }
        rest
    }

    /// An identity's file, dropped or opened with this program: at the
    /// first start it is the identity; later it is offered to keep.
    pub(super) fn identity_file(&mut self, path: &std::path::Path, tx: &mut Tx) {
        let then = if self.shutter.is_some() || self.my_name.trim().is_empty() {
            Taken::First
        } else {
            Taken::Offer
        };
        match read_identity_file(path) {
            Ok(text) => self.take_file(&text, then, tx),
            Err(why) => self.not_taken(why, then),
        }
    }

    /// Files opened with this program (a double click on one): an
    /// identity's is offered; it opens no other kind.
    pub fn files_opened(&mut self, paths: &[std::path::PathBuf], tx: &mut Tx) {
        self.trace(|| format!("opened {} files", paths.len()));
        let paths: Vec<_> = paths.iter().take(16).cloned().collect();
        let (ids, rest): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| holds_identity(p));
        if let Some(first) = ids.first() {
            self.identity_file(first, tx);
        } else if !rest.is_empty() {
            self.say_on(None, &t("native.identity.notOpened"), true);
        }
    }

    /// At the first start, the identity out of a file: it is the first,
    /// and with a name in it the welcome is over. Where it is the one the
    /// desktop app on this computer keeps sealed, its servers come along.
    pub(super) fn welcome_identity(&mut self, identity: schatter_core::Identity, tx: &mut Tx) {
        let named = !identity.name.trim().is_empty();
        let short = parts::fingerprint(identity.id());
        let moved = self
            .moved
            .as_ref()
            .filter(|r| r.sealed.as_ref().is_some_and(|s| s.id == identity.id()))
            .map(|r| r.from.clone());
        self.take_first_identity(identity);
        self.welcome_said = Some((false, tp("native.welcome.taken", &[("short", &short)])));
        if let Some(from) = moved {
            let taken = crate::migrate::servers_after(&self.store, &from);
            self.trace(|| format!("came along {taken:?}"));
            if let Some(report) = &mut self.moved {
                report.sealed = None;
                report.taken.extend(taken);
            }
            for (key, name) in self.store.list() {
                self.add_server(key.clone(), name);
                self.send(Cmd::Connect {
                    address: key,
                    invite: None,
                    claim: None,
                    who: None,
                });
            }
            if let Some(active) = self.store.active() {
                self.go_to(active, tx);
            }
        }
        if named {
            self.welcome.clear();
            self.welcome.focused = false;
            if let Some((address, code)) = self.welcome_to.take() {
                self.go_in(&address, &code, tx);
            }
        } else {
            self.welcome.focused = true;
        }
    }

    /// Asks for an identity's file at the first start.
    pub(super) fn welcome_file(&mut self, tx: &mut Tx) {
        self.welcome_said = Some((false, t("native.file.window")));
        self.choose_identity(Taken::First, tx);
    }

    /// One's identities: each with its key, how many servers it goes to,
    /// and what exports, uses or forgets it.
    fn identities_list(&self) -> El {
        let th = &self.th;
        let here = self.self_in_view().id.clone();
        let active = self.active.clone();
        let mut list = col().key("set-ids").gap(S2);
        for (i, v) in self.selves.iter().enumerate() {
            let short = &v.id[..v.id.len().min(16)];
            let name = if v.name.trim().is_empty() {
                t("native.identity.unnamed")
            } else {
                cut(&v.name, 32)
            };
            let mut about = parts::fingerprint(&v.id);
            about.push_str(" · ");
            about.push_str(&tn("native.identity.servers", v.servers.len() as i64, &[]));
            let mut words = col()
                .grow(1.0)
                .shrink()
                .gap(2.0)
                .child(
                    row()
                        .gap(S2)
                        .center_y()
                        .flex_wrap()
                        .child(parts::words(name.clone(), th.text).truncate().shrink())
                        .children((v.id == here).then(|| {
                            parts::small(t("native.identity.here"), th.accent)
                                .key(format!("set-id-here-{short}"))
                        })),
                )
                .child(parts::small(about, th.text_3).wrap());
            if i == 0 {
                words = words.help(t("native.identity.firstTip"));
            }
            let mut buttons = row().gap(S1).flex_wrap().justify_end();
            if let Some(key) = active.clone()
                && v.id != here
            {
                let who = v.id.clone();
                buttons = buttons.child(
                    parts::small_btn(
                        format!("set-id-use-{short}"),
                        t("native.identity.useHere"),
                        Kind::Plain,
                        th,
                    )
                    .on_press(move |this: &mut Client| {
                        this.send(Cmd::UseIdentity {
                            server: key.clone(),
                            who: who.clone(),
                        });
                    }),
                );
            }
            let who = v.id.clone();
            buttons = buttons.child(
                parts::small_btn(
                    format!("set-id-export-{short}"),
                    t("settings.identity.export"),
                    Kind::Quiet,
                    th,
                )
                .on_press_tx(move |this: &mut Client, tx| this.export_identity(who.clone(), tx)),
            );
            // The first is never forgotten: it goes wherever no other does.
            if i > 0 {
                let who = v.id.clone();
                buttons = buttons.child(
                    parts::small_btn(
                        format!("set-id-remove-{short}"),
                        t("common.remove"),
                        Kind::Quiet,
                        th,
                    )
                    .on_press_tx(move |this: &mut Client, tx| {
                        this.ask_remove_identity(who.clone(), tx);
                    }),
                );
            }
            list = list.child(
                row()
                    .key(format!("set-id-{short}"))
                    .gap(S3)
                    .center_y()
                    .padding(S2)
                    .radius(RADIUS_S)
                    .fill(if v.id == here { th.fill } else { transparent() })
                    .child(parts::avatar(
                        parts::Face {
                            user: &v.id,
                            name: &name,
                            picture: self.own.avatar_of(&v.id),
                            size: 32.0,
                            online: true,
                            speaking: false,
                            bot: false,
                        },
                        th,
                    ))
                    .child(words)
                    .child(buttons),
            );
        }
        list
    }

    pub(super) fn settings_view(&self, d: &SettingsDialog, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        // `.seg.nav`: the pages on one piece of ground, the open one on the
        // surface.
        // The arrow keys, Home and End move between them, and the one
        // that has the keys is the one shown.
        // Under 640 points the pages stand above what they hold, three to a
        // row, as the web's `.layout` folds (`@media (max-width: 640px)`).
        let narrow = self.more.width.get() <= NARROW;
        let mut tabs = col()
            .key("set-tabs")
            .role("tablist")
            .label(t("settings.title"))
            .focus_group()
            .padding(S1)
            .radius(RADIUS_S)
            .fill(th.fill);
        tabs = if narrow { tabs.w_full() } else { tabs.w(168.0) };
        let mut line = row();
        for (at, (tab, key)) in [
            (Tab::Profile, "settings.tab.profile"),
            (Tab::Voice, "settings.tab.voice"),
            (Tab::Camera, "settings.tab.camera"),
            (Tab::Screen, "settings.tab.screen"),
            (Tab::Messages, "settings.tab.messages"),
            (Tab::Look, "settings.tab.look"),
            (Tab::About, "settings.tab.about"),
        ]
        .into_iter()
        .enumerate()
        {
            let option =
                // As high as an option is, where there is no room to share.
                parts::seg_option_in(format!("set-stab-{key}"), t(key), d.tab == tab, narrow, th)
                    .role("tab")
                    .focus_selected(d.tab == tab)
                    .min_h(H_ICON)
                    .on_press(move |this: &mut Client| {
                        this.trace(|| format!("settings tab {key}"));
                        this.last_settings_tab = tab;
                        if let Some(d) = settings(this) {
                            d.tab = tab;
                            d.unusable = None;
                            // A key waited for is not waited for elsewhere.
                            d.capturing = false;
                            d.capturing_global = None;
                        }
                        this.term_hover = None;
                        // The test is seen on the voice page only.
                        if tab != Tab::Voice && this.mic_testing {
                            this.end_mic_test();
                        }
                    });
            if narrow {
                line = line.child(option);
                if at % 3 == 2 {
                    tabs = tabs.child(std::mem::replace(&mut line, row()));
                }
            } else {
                tabs = tabs.child(option.justify_start());
            }
        }
        // The options of the select that is open: over the page, not in it.
        let mut list = None;
        let page = match d.tab {
            Tab::Profile => self.profile_tab(d, cx),
            Tab::Voice => self.voice_tab(d, &mut list, cx),
            Tab::Camera => self.camera_tab(d, &mut list, cx),
            Tab::Screen => self.screen_tab(d, &mut list, cx),
            Tab::Messages => self.messages_tab(cx),
            Tab::Look => self.look_tab(d, &mut list, cx),
            Tab::About => self.about_tab(cx),
        };
        // `.layout`: as tall as the dialog gets with a short page, so that
        // it does not jump from tab to tab; a long page makes it as tall
        // as a dialog may be, and scrolls from there.
        col()
            .gap(S4)
            .shrink()
            .min_h(0.0)
            .child(self.title(t("settings.title"), cx))
            .child(
                if narrow {
                    col().gap(S4).shrink().min_h(0.0).child(tabs)
                } else {
                    row()
                        .items_stretch()
                        .gap(S5)
                        .min_h(600.0)
                        .shrink()
                        .child(tabs.self_start())
                }
                .child(
                    col()
                        // A page of its own for each: one opens at its
                        // top, not where the one before was scrolled to.
                        .key(format!("set-page-{}-{}", self.dialog_opened, d.tab as u8))
                        .grow(1.0)
                        .min_w(0.0)
                        .min_h(0.0)
                        .gap(S5)
                        // Room for what is drawn around a control (the ring
                        // of the chosen theme, of the focus), which the
                        // scrolling would cut off; the page stays where it
                        // was.
                        .padding(S1)
                        .mt(-S1)
                        .ml(-S1)
                        .mr(-S1)
                        // And down into the dialog's own margin, where
                        // the web's page is still seen while it scrolls.
                        .mb(-S3)
                        // Below the last control, room for its ring.
                        .pb(S4)
                        .scroll(ScrollSpec::default())
                        // That there is more, where there is: its edges
                        // fade while something is under them, and what
                        // is brought into view stops clear of the fade.
                        .scroll_edge_fade(EDGE_FADE)
                        .scroll_margin(EDGE_FADE)
                        .child(page),
                ),
            )
            .children(list)
    }

    fn profile_tab(&self, d: &SettingsDialog, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let id = self.self_in_view().id.clone();
        let my_name = self.self_in_view().name.clone();
        // The key as it is compared by eye: sixteen signs in four groups
        // (eight, as the web client writes it, can be ground out).
        let short = parts::fingerprint(&id);
        let copy = id.clone();
        // Save is offered once the name differs from the one in use.
        let typed = d.name.text.trim();
        let problem = if typed.is_empty() {
            None
        } else {
            crate::names::error(typed, self.own_name_limit())
        };
        let changed = !typed.is_empty() && typed != my_name && problem.is_none();
        let name = cut(&my_name, 32);
        // What the server in view has, else the one kept here.
        let picture = self.own_face();
        let has_picture = picture.is_some();
        let rename = |this: &mut Client, tx: &mut Tx| {
            if let Some(name) = settings(this).map(|d| d.name.text.clone()) {
                this.rename(name, tx);
            }
        };
        let field = parts::input(
            text_input(&d.name, TEXT_M)
                .key("set-name")
                .single_line()
                .placeholder(t("common.name"), th.text_3)
                .label(t("common.name"))
                .on_edit(|this: &mut Client| this.edit(|this| settings(this).map(|d| &mut d.name)))
                .on_input_change(|this: &mut Client, _tx| {
                    if let Some(d) = settings(this) {
                        parts::cap(&mut d.name, crate::names::HARD);
                    }
                })
                .on_submit(rename),
            th,
        );
        let mut name_row = row().items_end().gap(S2).child(
            el().grow(1.0)
                .min_w(0.0)
                .child(parts::field(t("common.name"), field, th).grow(1.0)),
        );
        if changed {
            let save = parts::btn("set-rename", t("common.save"), Kind::Primary, th);
            name_row = name_row.child(if problem.is_some() {
                save.opacity(0.4).disabled(true)
            } else {
                save.on_press_tx(rename)
            });
        }
        let mut face = row()
            .center_y()
            .gap(S2)
            .child(parts::avatar(
                parts::Face {
                    user: &id,
                    name: &name,
                    picture,
                    size: 56.0,
                    online: true,
                    speaking: false,
                    bot: false,
                },
                th,
            ))
            .child(
                parts::btn(
                    "set-pic-choose",
                    t("settings.picture.choose"),
                    Kind::Plain,
                    th,
                )
                .on_press_tx(|this: &mut Client, tx| this.choose_picture(PictureFor::Me, tx)),
            );
        if has_picture {
            face = face.child(
                parts::btn("set-pic-remove", t("common.remove"), Kind::Quiet, th).on_press(
                    |this: &mut Client| {
                        let who = this.self_in_view().id.clone();
                        this.send(Cmd::SetAvatar { who, data: None });
                    },
                ),
            );
        }
        let section = || col().gap(S3);
        // What came of the last thing done here, under what it is about.
        let note = |about: NoteAbout| {
            d.note.as_ref().filter(|n| n.about == about).map(|n| {
                let key = match about {
                    NoteAbout::Picture => "set-pic-note",
                    NoteAbout::Identity => "set-id-note",
                };
                if n.error {
                    parts::error_text(n.text.clone(), th).key(key)
                } else {
                    parts::small(n.text.clone(), th.text_2)
                        .wrap()
                        .key(key)
                        .role("status")
                }
            })
        };
        col()
            .gap(S5)
            .child(
                section()
                    .child(name_row)
                    .children(problem.map(|p| parts::error_text(p, th).key("set-name-error")))
                    .child(face)
                    .children(note(NoteAbout::Picture))
                    .child(parts::hint(t("native.identity.pictureHint"), th)),
            )
            // The picture behind one's card, where a server takes one.
            .children(self.card_section())
            .child(
                section()
                    .key("set-identity")
                    .child(parts::heading(t("settings.identity.title"), th))
                    .child(
                        self.term(
                            "key-term",
                            &t("native.identity.about"),
                            t("settings.identity.keyTip"),
                            FS_S,
                            cx,
                        )
                        .color(th.text_3)
                        .wrap(),
                    )
                    .child(
                        col()
                            .gap(S1)
                            .child(
                                self.term(
                                    "pubkey-term",
                                    &t("settings.identity.pubKey"),
                                    t("settings.identity.pubKeyTip"),
                                    FS_S,
                                    cx,
                                )
                                .color(th.text_3),
                            )
                            // The key, and what copies it right after it.
                            .child(
                                row()
                                    .center_y()
                                    .gap(S2)
                                    .child(parts::keeps_selection(
                                        text(short)
                                            .key("set-id-short")
                                            .font(TEXT_S.mono())
                                            .color(th.text_2)
                                            .nowrap()
                                            // The whole key, where the short one stands.
                                            .help(copy.clone()),
                                        th,
                                    ))
                                    .child(
                                        parts::btn(
                                            "set-id-copy",
                                            if self.copied.as_deref() == Some("set-id-copy") {
                                                t("common.copied")
                                            } else {
                                                t("native.identity.copyKey")
                                            },
                                            Kind::Quiet,
                                            th,
                                        )
                                        .on_press_tx(
                                            move |this: &mut Client, tx| {
                                                tx.copy(copy.clone());
                                                this.copied = Some("set-id-copy".into());
                                            },
                                        ),
                                    ),
                            ),
                    )
                    .child(self.identities_list())
                    .child(
                        row()
                            .gap(S2)
                            .flex_wrap()
                            .child(
                                parts::btn("set-id-new", t("native.identity.new"), Kind::Plain, th)
                                    .on_press(|this: &mut Client| this.new_identity()),
                            )
                            .child(
                                parts::btn(
                                    "set-id-import",
                                    t("native.identity.importFile"),
                                    Kind::Plain,
                                    th,
                                )
                                // Only here: where the files are, to carry
                                // them by hand.
                                .help(tp(
                                    "native.identity.file",
                                    &[("path", &self.store.dir().display().to_string())],
                                ))
                                .on_press_tx(|this: &mut Client, tx| this.import_identity(tx)),
                            ),
                    )
                    .children(note(NoteAbout::Identity))
                    .children(self.keeping_view()),
            )
    }

    /// A `.select`: the chosen one of `options` (value, words) in a box
    /// that opens their list. The list floats over the page, so it is
    /// handed to the dialog (`list`) to draw.
    pub(super) fn setting_select(
        &self,
        d: &SettingsDialog,
        list: &mut Option<El>,
        id: &'static str,
        options: Vec<(String, String)>,
        chosen: &str,
        set: fn(&mut Client, &str, &mut Tx),
    ) -> El {
        let th = &self.th;
        // What is chosen and no longer offered (a device taken away) is
        // shown as it is kept.
        let label = options
            .iter()
            .find(|(value, _)| value == chosen)
            .map_or_else(|| cut(chosen, 60), |(_, label)| label.clone());
        if d.open_select == Some(id) {
            let options = options
                .into_iter()
                .enumerate()
                .map(|(i, (value, label))| {
                    let picked = value == chosen;
                    parts::select_option(format!("{id}-{i}"), label, picked, th).on_press_tx(
                        move |this: &mut Client, tx| {
                            if let Some(d) = settings(this) {
                                d.open_select = None;
                            }
                            set(this, &value, tx);
                        },
                    )
                })
                .collect();
            *list = Some(
                parts::select_list(id, options, th).modal(true, |this: &mut Client| {
                    if let Some(d) = settings(this) {
                        d.open_select = None;
                    }
                }),
            );
        }
        parts::select(id, label, th).on_press(move |this: &mut Client| {
            if let Some(d) = settings(this) {
                d.open_select = Some(id);
            }
        })
    }

    /// Whether the key talks while another program is in front as well: the
    /// switch, what it means on this desktop, and how it stands with the
    /// key (`SettingsDialog.svelte`, `ptt-elsewhere`). Nothing until the
    /// desktop said how it can.
    fn elsewhere_rows(&self) -> Vec<El> {
        let th = &self.th;
        let Some(way) = self.elsewhere_way else {
            return Vec::new();
        };
        let on = self.prefs.ptt_elsewhere;
        let label = t("settings.voice.elsewhere");
        let hint = |key: &str| parts::hint(t(key), th);
        if way == Way::Nowhere {
            return vec![
                parts::check_disabled("set-ptt-elsewhere", label, false, th),
                hint("settings.voice.elsewhereNone"),
            ];
        }
        let portal = way == Way::Portal;
        let mut rows = vec![
            parts::check("set-ptt-elsewhere", label, on, th).on_press(|this: &mut Client| {
                this.prefs.ptt_elsewhere = !this.prefs.ptt_elsewhere;
                this.save_prefs();
            }),
            hint(if portal {
                "settings.voice.elsewherePortal"
            } else {
                "settings.voice.elsewhereLook"
            }),
        ];
        if !on {
            return rows;
        }
        let stands = if way == Way::Look && !self.elsewhere_known.1 {
            Some(&Standing::Refused)
        } else {
            self.elsewhere_stands.as_ref()
        };
        if stands != Some(&Standing::Refused)
            && crate::elsewhere::writes(&self.prefs.ptt_key)
            && !(portal && took(stands, &key_names(&self.prefs.ptt_key)) == Took::Other)
        {
            rows.push(hint(if portal {
                "settings.voice.elsewhereWritesPortal"
            } else {
                "settings.voice.elsewhereWrites"
            }));
        }
        match stands {
            Some(Standing::Asked) => rows.push(hint("settings.voice.elsewhereAsked")),
            Some(Standing::Heard(Some(called))) => rows.push(parts::hint(
                tp("settings.voice.elsewhereKey", &[("key", called)]),
                th,
            )),
            Some(Standing::Refused) => rows.push(parts::error_text(
                t(if portal {
                    "settings.voice.elsewhereRefusedPortal"
                } else {
                    "settings.voice.elsewhereRefused"
                }),
                th,
            )),
            Some(Standing::Heard(None)) | None => {}
        }
        rows
    }

    fn voice_tab(&self, d: &SettingsDialog, list: &mut Option<El>, cx: &mut Cx<Client>) -> El {
        use schatter_gate::Mode;
        let th = &self.th;
        let gate = self.gate;
        let ptt = self.prefs.push_to_talk;
        let mut modes = parts::seg(th);
        for (label, which) in [
            (t("settings.voice.vad"), 0u8),
            (t("settings.voice.open"), 1),
            (t("settings.voice.ptt"), 2),
        ] {
            let chosen = match which {
                0 => !ptt && gate.mode == Mode::Voice,
                1 => !ptt && gate.mode == Mode::Always,
                _ => ptt,
            };
            modes = modes.child(
                parts::seg_option(format!("set-mode-{which}"), label, chosen, th).on_press(
                    move |this: &mut Client| {
                        // A key waited for is no longer: the next one
                        // pressed would be taken for it.
                        if let Some(d) = settings(this) {
                            d.capturing = false;
                            d.capturing_global = None;
                        }
                        this.prefs.push_to_talk = which == 2;
                        this.save_prefs();
                        this.send(Cmd::PushToTalk {
                            on: which == 2,
                            held: false,
                        });
                        if which < 2 {
                            let mode = if which == 0 {
                                Mode::Voice
                            } else {
                                Mode::Always
                            };
                            this.set_gate(schatter_gate::Settings { mode, ..this.gate });
                        }
                    },
                ),
            );
        }
        let devices = schatter_audio::names();
        let offered = |names: Vec<String>| {
            std::iter::once((String::new(), t("settings.voice.systemDefault")))
                .chain(
                    names
                        .into_iter()
                        .take(16)
                        .map(|name| (name.clone(), cut(&name, 60))),
                )
                .collect::<Vec<_>>()
        };
        fn use_devices(this: &mut Client) {
            this.save_prefs();
            this.send(Cmd::Devices {
                input: this.prefs.input_device.clone(),
                output: this.prefs.output_device.clone(),
            });
        }
        let input = self.setting_select(
            d,
            list,
            "set-in",
            offered(devices.0),
            &self.prefs.input_device,
            |this, name, _| {
                this.prefs.input_device = name.into();
                use_devices(this);
            },
        );
        let output = self.setting_select(
            d,
            list,
            "set-out",
            offered(devices.1),
            &self.prefs.output_device,
            |this, name, _| {
                this.prefs.output_device = name.into();
                use_devices(this);
            },
        );
        let section = || col().gap(S3);
        let heading = |key: &str| parts::heading(t(key), th);
        let mut hear = section()
            .child(parts::field(t("settings.voice.microphone"), input, th))
            .child(parts::field(t("settings.voice.othersHearMe"), modes, th));
        if ptt {
            let elsewhere = self.prefs.ptt_elsewhere
                && matches!(self.elsewhere_way, Some(Way::Look | Way::Portal));
            let label = key_label(&self.prefs.ptt_key);
            let key_label = if d.capturing {
                t("settings.pressKey")
            } else {
                label.clone()
            };
            hear = hear.child(
                row()
                    .items_end()
                    .gap(S2)
                    .child(
                        parts::hint(
                            t(ptt_says(
                                self.elsewhere_way,
                                self.elsewhere_stands.as_ref(),
                                elsewhere,
                                &key_names(&self.prefs.ptt_key),
                            )),
                            th,
                        )
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                    )
                    .child(
                        parts::btn("set-ptt-key", key_label, Kind::Plain, th)
                            .on_press(|this: &mut Client| {
                                if let Some(d) = settings(this) {
                                    d.capturing = true;
                                }
                            })
                            // The button has the keys once it is pressed: the
                            // one it waits for is not to press it again.
                            .on_key(|this: &mut Client, e, tx| this.captured(e, tx))
                            // Caps Lock comes as no key, only as this.
                            .on_physical_input(
                                |this: &mut Client, e: &rune::PhysicalInput, _tx| {
                                    this.caps_chosen(e)
                                },
                            ),
                    ),
            );
            hear = hear.children(self.elsewhere_rows());
            // Where the system cannot say what Caps Lock does (a Wayland
            // desktop), it is said so.
            if !crate::capslock::available() {
                hear = hear.child(parts::hint(t("native.settings.pttNoCaps"), th));
            }
        } else if gate.mode == Mode::Always {
            hear = hear.child(parts::hint(t("settings.voice.openHint"), th));
        } else {
            // The web's rows (`SettingsDialog.svelte`): the level that opens
            // the microphone, set on the meter, and the time it stays open.
            let live = self
                .mic
                .filter(|_| self.mic_testing || self.voice.connected);
            let seconds = super::i18n::decimal(f64::from(gate.hold_ms) / 1000.0, 2);
            // `<term>Keep it open after speech</term> for <value>0.30 s</value>`:
            // the term, and what stands in `value` in the other face.
            let words = tp("settings.voice.hold", &[("seconds", &seconds)]);
            let mut hold_label = row().items_end().pt(1.0);
            let mut before = String::new();
            for (tag, part) in super::i18n::parts(&words) {
                match tag.as_deref() {
                    Some("value") => {
                        hold_label = hold_label
                            .child(
                                self.term(
                                    "hold-term",
                                    &std::mem::take(&mut before),
                                    t("settings.voice.holdTip"),
                                    FS_S,
                                    cx,
                                )
                                .color(th.text_3),
                            )
                            .child(text(part).font(TEXT_S.mono()).color(th.text_3));
                    }
                    Some(tag) => before.push_str(&format!("<{tag}>{part}</{tag}>")),
                    None => before.push_str(&part),
                }
            }
            if !before.is_empty() {
                hold_label = hold_label.child(parts::small(before, th.text_3));
            }
            let steps = HOLD_STEPS;
            let hold = |this: &mut Client, steps_up: f32| {
                this.set_gate(schatter_gate::Settings {
                    hold_ms: hold_at(steps_up),
                    ..this.gate
                });
            };
            hear = hear
                .child(
                    parts::field_with(
                        row()
                            .items_end()
                            .pt(1.0)
                            .mb(-1.0)
                            .gap(S1)
                            .child(parts::small(t("settings.voice.gate"), th.text_3))
                            .child(
                                self.term(
                                    "gate-term",
                                    &format!("{} dB", gate.floor_db().round() as i32),
                                    t("settings.voice.gateTip"),
                                    FS_S,
                                    cx,
                                )
                                .font(TEXT_S.mono())
                                .color(th.text_3),
                            ),
                        self.mic_meter(),
                        // By the picture: the web's hint stands a pixel lower.
                    )
                    .pb(1.0),
                )
                .child(parts::hint(
                    // This gate tells a voice from noise: the web's words
                    // for a browser that can.
                    if live.is_some() {
                        t("settings.voice.levelVoice")
                    } else {
                        t("settings.voice.levelIdle")
                    },
                    th,
                ))
                .child(parts::field_with(
                    hold_label,
                    parts::slider("set-hold", held(gate.hold_ms) / f32::from(steps), th)
                        .label(t("settings.voice.holdTip"))
                        // A range input's own margin, which the web leaves it.
                        .mt(2.0)
                        .mb(2.0)
                        .on_drag(move |this: &mut Client, drag: &mut Drag, _tx| {
                            if drag.phase == Phase::Down {
                                drag.data = held(this.gate.hold_ms);
                            }
                            // Let go of beside the window: as it was.
                            let to = if drag.phase == Phase::Up && drag.cancelled() {
                                drag.data
                            } else {
                                parts::slider_part(drag.x, drag.w) * f32::from(steps)
                            };
                            hold(this, to);
                        })
                        .on_step(move |this: &mut Client, by, _tx| {
                            hold(this, held(this.gate.hold_ms) + by as f32);
                        }),
                ));
        }
        hear = hear.child(self.mic_test()).child(
            parts::check(
                "set-join-muted",
                t("settings.voice.joinMuted"),
                self.prefs.join_muted,
                th,
            )
            .on_press(|this: &mut Client| {
                this.prefs.join_muted = !this.prefs.join_muted;
                this.save_prefs();
            }),
        );
        let term_check = |key: &'static str,
                          term: &'static str,
                          words: &str,
                          tip: &str,
                          on: bool,
                          cx: &mut Cx<Client>| {
            parts::check_with(
                key,
                self.term(term, &t(words), t(tip), FS_M, cx)
                    .color(th.text_2)
                    .wrap(),
                on,
                th,
            )
        };
        let clean = section()
            .child(heading("settings.sound.title"))
            .child(
                term_check(
                    "set-clean",
                    "noise-term",
                    "settings.sound.noise",
                    "settings.sound.noiseTip",
                    gate.clean,
                    cx,
                )
                .on_press(|this: &mut Client| {
                    this.set_gate(schatter_gate::Settings {
                        clean: !this.gate.clean,
                        ..this.gate
                    });
                }),
            )
            .child(
                term_check(
                    "set-echo",
                    "echo-term",
                    "settings.sound.echo",
                    "settings.sound.echoTip",
                    self.prefs.echo_cancellation,
                    cx,
                )
                .on_press(|this: &mut Client| {
                    this.prefs.echo_cancellation = !this.prefs.echo_cancellation;
                    this.save_prefs();
                    this.send(Cmd::EchoCancellation(this.prefs.echo_cancellation));
                }),
            )
            .child(
                term_check(
                    "set-gain",
                    "gain-term",
                    "settings.sound.gain",
                    "settings.sound.gainTip",
                    gate.level,
                    cx,
                )
                .on_press(|this: &mut Client| {
                    this.set_gate(schatter_gate::Settings {
                        level: !this.gate.level,
                        ..this.gate
                    });
                }),
            );
        let mut tones = section().child(heading("settings.tones.title")).child(
            parts::check(
                "set-sounds",
                t("settings.tones.toggle"),
                self.prefs.sounds,
                th,
            )
            .on_press(|this: &mut Client| {
                this.prefs.sounds = !this.prefs.sounds;
                this.save_prefs();
            }),
        );
        if self.prefs.sounds {
            // 5 % to 100 %, in steps of five, as on the web; a tone at the
            // new volume once it is chosen.
            let volume = |part: f32| ((0.05 + part * 0.95) * 20.0).round() / 20.0;
            let chosen = |this: &mut Client| {
                this.save_prefs();
                this.cue(super::Cue::Join);
            };
            tones = tones.child(parts::field(
                t("settings.tones.volume"),
                parts::slider("set-cue", (self.prefs.cue_volume - 0.05) / 0.95, th)
                    .label(t("settings.tones.volume"))
                    .on_drag(move |this: &mut Client, drag: &mut Drag, _tx| {
                        if drag.phase == Phase::Down {
                            drag.data = this.prefs.cue_volume;
                        }
                        if drag.phase == Phase::Up && drag.cancelled() {
                            this.prefs.cue_volume = drag.data;
                            return;
                        }
                        this.prefs.cue_volume = volume(parts::slider_part(drag.x, drag.w));
                        if drag.phase == Phase::Up {
                            chosen(this);
                        }
                    })
                    .on_step(move |this: &mut Client, by, _tx| {
                        let part = (this.prefs.cue_volume - 0.05) / 0.95 + by as f32 / 19.0;
                        this.prefs.cue_volume = volume(part.clamp(0.0, 1.0));
                        chosen(this);
                    }),
                th,
            ));
        }
        tones = tones.child(parts::hint(t("settings.tones.hint"), th));
        // What only this program has comes after what the web client shows.
        col()
            .gap(S5)
            .child(hear)
            .child(clean)
            .child(tones)
            .child(parts::field(t("native.device.output"), output, th))
            .child(self.global_keys(d, cx))
            // With what else only a program on a desktop has: after all
            // that the web client shows too.
            .child(
                parts::check("set-tray", t("native.tray.keep"), self.prefs.tray, th).on_press(
                    |this: &mut Client| {
                        this.prefs.tray = !this.prefs.tray;
                        this.save_prefs();
                        this.take_keys();
                    },
                ),
            )
    }

    /// `.meter`: the microphone's level as the gate hears it, in the
    /// accent while the gate is open; and on it, as a line across, the
    /// level that opens the gate, which is dragged to set it.
    fn mic_meter(&self) -> El {
        use schatter_gate::{MAX_THRESHOLD_DB, MIN_THRESHOLD_DB};
        /// The line's width (`.meter input::-webkit-slider-thumb`).
        const MARK: f32 = 4.0;
        fn set(this: &mut Client, db: i8) {
            this.set_gate(schatter_gate::Settings {
                threshold_db: db.clamp(MIN_THRESHOLD_DB, MAX_THRESHOLD_DB),
                ..this.gate
            });
        }
        let th = &self.th;
        let live = self
            .mic
            .filter(|_| self.mic_testing || self.voice.connected);
        let fill = live.map_or(0.0, |(db, _)| on_meter(db));
        let open = live.is_some_and(|(_, o)| o);
        let at = on_meter(self.gate.floor_db());
        // It changes many times a second: where the level is, at once.
        el().key("set-mic-meter")
            .role("slider")
            .label(t("settings.voice.gate"))
            .focusable(true)
            .cursor(Cursor::Pointer)
            .h(H_SMALL)
            .w_full()
            .radius(RADIUS_S)
            .fill(th.fill)
            .clip_rounded(RADIUS_S)
            .instant_changes()
            .child(
                el().h_full()
                    .w_frac(fill)
                    .fill(if open { th.accent } else { th.text_3 })
                    .opacity(if open { 0.7 } else { 0.45 }),
            )
            // The line, its middle where a range's thumb has it.
            .child(
                row()
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .child(el().grow(at))
                    .child(el().w(MARK).h_full().radius(MARK / 2.0).fill(th.text))
                    .child(el().grow(1.0 - at)),
            )
            .on_drag(|this: &mut Client, drag: &mut Drag, _tx| {
                if drag.phase == Phase::Down {
                    drag.data = f32::from(this.gate.threshold_db);
                }
                // Let go of beside the window: as it was.
                if drag.phase == Phase::Up && drag.cancelled() {
                    set(
                        this,
                        drag.data
                            .clamp(f32::from(MIN_THRESHOLD_DB), f32::from(MAX_THRESHOLD_DB))
                            as i8,
                    );
                    return;
                }
                let part = (drag.x - MARK / 2.0) / (drag.w - MARK);
                if drag.w > MARK && part.is_finite() {
                    set(this, nearest(part));
                }
            })
            // To the right is a higher level: a gate that opens less readily.
            .on_step(|this: &mut Client, by, _tx| {
                let next = i32::from(this.gate.threshold_db).saturating_add(by);
                set(
                    this,
                    next.clamp(i32::from(MIN_THRESHOLD_DB), i32::from(MAX_THRESHOLD_DB)) as i8,
                );
            })
    }

    /// A test of the microphone outside a call, and hearing oneself
    /// (`SettingsDialog.svelte`): the button, the switch beside it.
    fn mic_test(&self) -> El {
        let th = &self.th;
        let in_call = self.voice.connected;
        let mut controls = row().items_end().gap(S2);
        if self.mic_testing {
            controls = controls.child(
                parts::btn(
                    "set-mic-test",
                    t("settings.voice.stopTest"),
                    Kind::Plain,
                    th,
                )
                .on_press(|this: &mut Client| this.end_mic_test()),
            );
        } else if !in_call {
            controls = controls.child(
                parts::btn("set-mic-test", t("settings.voice.test"), Kind::Plain, th).on_press(
                    |this: &mut Client| {
                        this.mic_testing = true;
                        this.mic_test_error = None;
                        this.send(Cmd::MicTest(true));
                    },
                ),
            );
        }
        let (key, label) = ("set-mic-monitor", t("settings.voice.monitor"));
        let controls = controls.child(
            if self.mic_testing || in_call {
                parts::check(key, label, self.monitoring, th).on_press(|this: &mut Client| {
                    this.monitoring = !this.monitoring;
                    this.send(Cmd::Monitor(this.monitoring));
                })
            } else {
                parts::check_disabled(key, label, self.monitoring, th)
            }
            .grow(1.0)
            .min_w(0.0),
        );
        // Why the test did not start stays under it until the next try
        // (`voice.error && !voice.active`).
        match self.mic_test_error.as_ref().filter(|_| !in_call) {
            Some(why) => col()
                .gap(S2)
                .child(controls)
                .child(parts::error_text(why.clone(), th)),
            None => col().child(controls),
        }
    }

    /// Keys that work while another program has the focus: mute, deafen.
    fn global_keys(&self, d: &SettingsDialog, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let mut keys = col().gap(S2);
        for (deafen, label, value) in [
            (
                false,
                t("settings.keys.mute"),
                self.prefs.global_mute.clone(),
            ),
            (
                true,
                t("settings.keys.deafen"),
                self.prefs.global_deafen.clone(),
            ),
        ] {
            // Deafen is explained, as on the web.
            let label = if deafen {
                self.term(
                    "deafen-term",
                    &label,
                    t("settings.keys.deafenTip"),
                    FS_M,
                    cx,
                )
            } else {
                parts::words(label, th.text)
            };
            let waiting = d.capturing_global == Some(deafen);
            let shown = if waiting {
                t("settings.pressKey")
            } else {
                value.clone().unwrap_or_else(|| t("settings.keys.none"))
            };
            let taken =
                d.taken == Some(deafen) || value.as_ref().is_some_and(|v| d.refused.contains(v));
            let unusable = d.unusable == Some(deafen);
            let mut line = row()
                .center_y()
                .gap(S2)
                .child(el().w(120.0).child(label))
                .child(
                    parts::btn(format!("set-gkey-{deafen}"), shown, Kind::Plain, th)
                        .on_press(move |this: &mut Client| {
                            if let Some(d) = settings(this) {
                                d.capturing_global = Some(deafen);
                                d.unusable = None;
                            }
                        })
                        .on_key(|this: &mut Client, e, tx| this.captured(e, tx)),
                );
            if value.is_some() {
                line = line.child(
                    parts::btn(
                        format!("set-gkey-none-{deafen}"),
                        t("settings.keys.none"),
                        Kind::Quiet,
                        th,
                    )
                    .on_press(move |this: &mut Client| {
                        if deafen {
                            this.prefs.global_deafen = None;
                        } else {
                            this.prefs.global_mute = None;
                        }
                        this.save_prefs();
                        this.take_keys();
                        if let Some(d) = settings(this) {
                            d.taken = None;
                        }
                    }),
                );
            }
            if taken {
                line = line.child(parts::error_text(t("settings.keys.taken"), th));
            } else if unusable {
                line = line.child(parts::hint(t("settings.keys.unusable"), th));
            }
            keys = keys.child(line);
        }
        parts::field(t("settings.keys.title"), keys, th).child(
            self.term(
                "super-term",
                &t("settings.keys.rules"),
                t("settings.keys.superTip"),
                FS_S,
                cx,
            )
            .color(th.text_3)
            .wrap(),
        )
    }

    /// Caps Lock pressed while the settings wait for the key to talk. It
    /// comes as a physical key only (`capslock.rs`), and is taken where the
    /// system can be asked what it does; elsewhere the choice is ended
    /// without one, and the settings say why.
    pub(super) fn caps_chosen(&mut self, e: &rune::PhysicalInput) -> bool {
        let rune::PhysicalInput::Key {
            key: rune::PhysicalKeyCode::CapsLock,
            pressed: true,
            repeat: false,
            ..
        } = e
        else {
            return false;
        };
        let Some(d) = settings(self) else {
            return false;
        };
        if !d.capturing {
            return false;
        }
        d.capturing = false;
        if crate::capslock::available() {
            self.prefs.ptt_key = crate::capslock::NAME.into();
            self.save_prefs();
        }
        true
    }

    /// A key pressed while the settings wait for one.
    pub(super) fn captured(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        let Some(d) = settings(self) else {
            return false;
        };
        if d.capturing {
            // A modifier let go of is the end of one that was chosen, or of
            // one held to begin with: wait on.
            if matches!(e.key, rune::Key::Modifier { pressed: false, .. }) {
                return true;
            }
            // What is no key to hold (Fn, a media key): wait on.
            let Some(name) = key_base_name(e, tx) else {
                return true;
            };
            d.capturing = false;
            if name != "escape" {
                self.prefs.ptt_key = name;
                self.save_prefs();
            }
            return true;
        }
        let Some(deafen) = d.capturing_global else {
            return false;
        };
        if e.key == rune::Key::Escape {
            d.capturing_global = None;
            return true;
        }
        let Some(name) = crate::desktop::global_name(e, tx) else {
            // A modifier alone: the key it is held for is still to come.
            if matches!(e.key, rune::Key::Modifier { .. }) {
                return true;
            }
            // A key needs Ctrl, Alt or Super, or is F1 to F24: said, and
            // no longer waited for, as on the web.
            d.capturing_global = None;
            d.unusable = Some(deafen);
            return true;
        };
        d.capturing_global = None;
        d.unusable = None;
        d.taken = None;
        // The desktop is asked first; a key it refuses is not kept, and the
        // one before stays (`setDesktopKey` in `SettingsDialog.svelte`).
        let before = (
            self.prefs.global_mute.clone(),
            self.prefs.global_deafen.clone(),
        );
        if deafen {
            self.prefs.global_deafen = Some(name.clone());
        } else {
            self.prefs.global_mute = Some(name.clone());
        }
        if self.take_keys().contains(&name) {
            (self.prefs.global_mute, self.prefs.global_deafen) = before;
            if let Some(d) = settings(self) {
                d.taken = Some(deafen);
            }
            return true;
        }
        self.save_prefs();
        true
    }

    fn screen_tab(&self, d: &SettingsDialog, list: &mut Option<El>, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let p = &self.prefs;
        let mut what = parts::seg(th);
        for (value, label) in [
            ("detail", t("settings.screen.detail")),
            ("motion", t("settings.screen.motion")),
        ] {
            what = what.child(
                parts::seg_option(
                    format!("set-hint-{value}"),
                    label,
                    p.screen_hint == value,
                    th,
                )
                .on_press(move |this: &mut Client| {
                    this.prefs.screen_hint = value.into();
                    this.save_prefs();
                }),
            );
        }
        let res = self.setting_select(
            d,
            list,
            "set-res",
            ["720", "1080", "1440", "source"]
                .iter()
                .map(|r| {
                    (
                        r.to_string(),
                        if *r == "source" {
                            t("settings.screen.source")
                        } else {
                            format!("{r}p")
                        },
                    )
                })
                .collect(),
            &p.screen_res,
            |this, v, _| {
                this.prefs.screen_res = v.into();
                this.save_prefs();
            },
        );
        // Each kind of share keeps its own frame rate.
        let fps = self.setting_select(
            d,
            list,
            "set-fps",
            [15, 30, 60]
                .iter()
                .map(|f| (f.to_string(), f.to_string()))
                .collect(),
            &if p.screen_hint == "motion" {
                p.screen_game_fps
            } else {
                p.screen_fps
            }
            .to_string(),
            |this, v, _| {
                let n = v.parse().unwrap_or(30);
                if this.prefs.screen_hint == "motion" {
                    this.prefs.screen_game_fps = n
                } else {
                    this.prefs.screen_fps = n
                }
                this.save_prefs();
            },
        );
        let mbit = self.setting_select(
            d,
            list,
            "set-mbit",
            [0u32, 2, 4, 6, 8, 12, 16]
                .iter()
                .map(|m| {
                    (
                        m.to_string(),
                        if *m == 0 {
                            t("settings.screen.auto")
                        } else {
                            format!("{m} Mbit/s")
                        },
                    )
                })
                .collect(),
            &p.screen_mbit.to_string(),
            |this, v, _| {
                this.prefs.screen_mbit = v.parse().unwrap_or(0);
                this.save_prefs();
            },
        );
        // What a share would be sent with here: under what the server one
        // is on passes on; 20 Mbit/s where there is none to say, as on the
        // web.
        let passed = self
            .active_server()
            .and_then(|s| s.state.as_ref())
            .map_or(20, |st| st.server.limits.screen_mbit);
        let tenths = (self.share_options().bitrate(passed) as f32 / 100_000.0).round() as u32;
        let up_to = self::tenths(tenths);
        let field = |term: El, select: El| {
            parts::field_with(term.color(th.text_3), select)
                .grow(1.0)
                .min_w(0.0)
        };
        col()
            .gap(S3)
            .child(parts::field(t("settings.screen.what"), what, th))
            .child(parts::hint(t("settings.screen.hint"), th))
            .child(
                // `.pair`: two fields side by side.
                row()
                    .gap(S4)
                    .child(field(
                        self.term(
                            "res-term",
                            &t("settings.screen.res"),
                            t("settings.screen.resTip"),
                            FS_S,
                            cx,
                        ),
                        res,
                    ))
                    .child(field(
                        self.term(
                            "fps-term",
                            &t("settings.screen.fps"),
                            t("settings.screen.fpsTip"),
                            FS_S,
                            cx,
                        ),
                        fps,
                    )),
            )
            .child(field(
                self.term(
                    "bitrate-term",
                    &t("settings.screen.bitrate"),
                    t("settings.screen.bitrateTip"),
                    FS_S,
                    cx,
                ),
                mbit,
            ))
            .child(parts::hint(
                tp("settings.screen.upTo", &[("mbit", &up_to)]),
                th,
            ))
            // Whose sound a share carries, where programs can be told apart
            // (`<ShareSound />` on the web's page).
            .children(self.programs_list("set-screen-sound").map(|list| {
                parts::field_with(
                    parts::small(t("voice.sound.label"), th.text_3).help(t("voice.sound.tip")),
                    list,
                )
            }))
            .children(self.gpu_setting())
            // What a share that runs sends right now.
            .children(self.share_stats.as_ref().map(|stats| {
                parts::hint(
                    tp(
                        "settings.screen.now",
                        &[("detail", &super::share_detail(stats))],
                    ),
                    th,
                )
                .key("set-screen-now")
            }))
    }

    /// Who encodes a share: the web client's "GPU encoding", where there
    /// is an encoder for a graphics card (VA-API on Linux, Media
    /// Foundation on Windows). A share that runs follows it at once.
    fn gpu_setting(&self) -> Vec<El> {
        if !cfg!(any(target_os = "linux", windows)) {
            return Vec::new();
        }
        let th = &self.th;
        let check = parts::check(
            "set-gpu",
            t("settings.screen.gpu"),
            self.prefs.screen_gpu,
            th,
        )
        .on_press(|this: &mut Client| {
            this.prefs.screen_gpu = !this.prefs.screen_gpu;
            this.save_prefs();
        });
        vec![check, parts::hint(t("settings.screen.gpuHint"), th)]
    }

    fn messages_tab(&self, _cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let p = &self.prefs;
        let toggle =
            |id: &'static str, label: String, on: bool, flip: fn(&mut crate::store::Prefs)| {
                parts::check(id, label, on, th).on_press(move |this: &mut Client| {
                    flip(&mut this.prefs);
                    this.trace(|| format!("setting {id}"));
                    this.save_prefs();
                })
            };
        let heading = |key: &str| parts::heading(t(key), th);
        // What a notification says is chosen where there are any.
        let preview = if p.notifications {
            toggle(
                "set-preview",
                t("settings.messages.preview"),
                p.notify_preview,
                |p| p.notify_preview = !p.notify_preview,
            )
        } else {
            parts::check_disabled(
                "set-preview",
                t("settings.messages.preview"),
                p.notify_preview,
                th,
            )
        };
        let reactions = if p.notifications {
            toggle(
                "set-notify-reactions",
                t("settings.messages.reactions"),
                p.notify_reactions,
                |p| p.notify_reactions = !p.notify_reactions,
            )
        } else {
            parts::check_disabled(
                "set-notify-reactions",
                t("settings.messages.reactions"),
                p.notify_reactions,
                th,
            )
        };
        // Sections as the web client has them, a heading over each; the
        // tray, which only this program has, after them.
        col()
            .gap(S5)
            .child(
                col()
                    .gap(S3)
                    .child(heading("settings.messages.notifications"))
                    .child(toggle(
                        "set-notifications",
                        t("settings.messages.notify"),
                        p.notifications,
                        |p| p.notifications = !p.notifications,
                    ))
                    .child(preview)
                    .child(reactions)
                    .child(parts::hint(t("settings.messages.countHint"), th)),
            )
            .child(
                col()
                    .gap(S3)
                    .child(heading("settings.messages.blink"))
                    .child(toggle(
                        "set-blink-join",
                        t("settings.messages.blinkJoin"),
                        p.attention.join,
                        |p| p.attention.join = !p.attention.join,
                    ))
                    .child(toggle(
                        "set-blink-dm",
                        t("settings.messages.blinkDm"),
                        p.attention.dm,
                        |p| p.attention.dm = !p.attention.dm,
                    ))
                    .child(toggle(
                        "set-blink-poke",
                        t("settings.messages.blinkPoke"),
                        p.attention.poke,
                        |p| p.attention.poke = !p.attention.poke,
                    ))
                    .child(toggle(
                        "set-blink-stream",
                        t("settings.messages.blinkStream"),
                        p.attention.stream,
                        |p| p.attention.stream = !p.attention.stream,
                    ))
                    .child(toggle(
                        "set-blink-leave",
                        t("settings.messages.blinkLeave"),
                        p.attention.leave,
                        |p| p.attention.leave = !p.attention.leave,
                    ))
                    .child(parts::hint(t("settings.messages.blinkHint"), th)),
            )
            .child(
                col()
                    .gap(S3)
                    .child(heading("settings.messages.photos"))
                    .child(toggle(
                        "set-strip",
                        t("settings.messages.location"),
                        p.strip_location,
                        |p| p.strip_location = !p.strip_location,
                    )),
            )
    }

    fn look_tab(&self, d: &SettingsDialog, list: &mut Option<El>, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let p = &self.prefs;
        let language = self.setting_select(
            d,
            list,
            "set-lang",
            std::iter::once(("system", t("settings.language.system")))
                .chain(LOCALES.iter().map(|(id, n)| (*id, n.to_string())))
                .map(|(id, name)| (id.to_owned(), name))
                .collect(),
            &p.language,
            |this, id, tx| {
                this.prefs.language = id.into();
                this.save_prefs();
                this.apply_look(tx);
                this.rebuild();
            },
        );
        // `.themes`: three to a row, each a small picture of the theme in
        // its own colours with its name below; the chosen one ringed.
        let mut themes = row().flex_wrap().gap(S3);
        let system_dark = cx.system_dark();
        let made = |id: &str| {
            Theme::new(
                &Look {
                    theme: id.into(),
                    accent: None,
                },
                system_dark,
            )
        };
        let look = |preview: &Theme, rail: bool| {
            // The picture is 152 points wide where the window is some
            // 1400: glass has its lights as near in it.
            let mut picture = super::material::root(row().grow(1.0).h_full(), preview)
                .children(super::material::ground(preview, 152.0 / 1400.0));
            if rail {
                let mut strip = el().w_frac(0.1).h_full().fill(preview.surface_rail);
                if preview.material == Material::Metal {
                    // The rail's metal, standing still: a light across steel.
                    strip = strip.linear_gradient(
                        2.6,
                        [
                            (0.0, rgb(0x1b1d21)),
                            (0.35, rgb(0x8d949e)),
                            (0.5, rgb(0x2a2d32)),
                            (0.8, rgb(0x5d636c)),
                            (1.0, rgb(0x121316)),
                        ],
                    );
                }
                picture = picture
                    .child(strip)
                    .child(el().w_frac(0.24).h_full().fill(preview.surface_side));
            }
            picture.child(
                col()
                    .grow(1.0)
                    // Under glass the middle is a pane like the others.
                    .fill(match preview.material {
                        m if m.glass() => preview.surface,
                        _ => transparent(),
                    })
                    .justify_end()
                    .gap(S1)
                    .padding(S2)
                    .child(el().w_frac(0.7).h(4.0).radius(2.0).fill(preview.text_2))
                    .child(el().w_frac(0.4).h(8.0).radius(4.0).fill(preview.accent)),
            )
        };
        for (id, name) in std::iter::once(("system", t("settings.look.system")))
            .chain(THEMES.iter().map(|(id, _)| (*id, t(theme_key(id)))))
        {
            let chosen = p.theme == id;
            let picture = row()
                .w_full()
                .h_full()
                .radius(RADIUS_S)
                .clip_rounded(RADIUS_S);
            // The system's choice: half of each.
            let picture = if id == "system" {
                picture
                    .child(look(&made("moss-dark"), false))
                    .child(look(&made("moss-light"), false))
            } else {
                picture.child(look(&made(id), true))
            };
            // `box-shadow: 0 0 0 1px var(--ring)`: a ring just outside the
            // picture, drawn over it (the picture's clip would take a
            // shadow of its own away).
            let mut frame = el().h(56.0).child(picture).child(
                el().pin(Some(-1.0), Some(-1.0), Some(-1.0), Some(-1.0))
                    .radius(RADIUS_S + 1.0)
                    .border(1.0, th.ring),
            );
            if chosen {
                frame = frame.child(
                    el().pin(Some(-4.0), Some(-4.0), Some(-4.0), Some(-4.0))
                        .radius(RADIUS_S + 4.0)
                        .border(2.0, th.text_2),
                );
            }
            themes = themes.child(
                col()
                    .key(format!("set-theme-{id}"))
                    // One of several, reached and chosen with the keys too.
                    .reachable()
                    .role("radio")
                    .checked(chosen)
                    .w(152.0)
                    .gap(S1)
                    .cursor(Cursor::Pointer)
                    .child(frame)
                    .child(
                        text(name)
                            .font(TEXT_S)
                            .color(if chosen { th.text } else { th.text_2 })
                            .align(Align::Center),
                    )
                    .on_press_tx(move |this: &mut Client, tx| {
                        this.prefs.theme = id.into();
                        this.save_prefs();
                        this.apply_look(tx);
                    }),
            );
        }
        let own = p.accent;
        // Each in the colour it would be in the theme worn now: a theme
        // may move how light a strong colour is.
        let colour = |hue: f32, chroma: f32| accent_colour(&p.theme, system_dark, hue, chroma);
        // `.picks`: quick picks, the one worn ringed.
        let mut picks = row()
            .key("set-picks")
            .role("group")
            .label(t("settings.look.picks"))
            .flex_wrap()
            .gap(S2);
        for (name, hue, chroma) in ACCENT_PICKS {
            let pressed = own.is_some_and(|a| a.hue == hue && a.chroma == chroma);
            picks = picks.child(
                el().key(format!("set-pick-{name}"))
                    .role("button")
                    .focusable(true)
                    .press_on_return()
                    .named(t(&format!("settings.look.pick.{name}")))
                    .size(H_SMALL, H_SMALL)
                    .radius(H_SMALL / 2.0)
                    .center()
                    .cursor(Cursor::Pointer)
                    .border(2.0, if pressed { th.text } else { transparent() })
                    .child(
                        el().size(H_SMALL - 8.0, H_SMALL - 8.0)
                            .radius(H_SMALL / 2.0)
                            .fill(colour(hue, chroma)),
                    )
                    .on_press_tx(move |this: &mut Client, tx| {
                        this.wear_accent(Some(Accent { hue, chroma }), true, tx);
                    }),
            );
        }
        let mut page = col()
            .gap(S3)
            .child(parts::field(t("settings.language.label"), language, th))
            .child(themes)
            // Clear glass, and the window shows its lights: why.
            .children(
                (p.theme == "glass-clear" && !th.through)
                    .then(|| parts::small(t("native.theme.glassClearHint"), th.text_3).wrap()),
            )
            .child(
                parts::check_with(
                    "set-own-accent",
                    self.term(
                        "accent-term",
                        &t("settings.look.accent"),
                        t("settings.look.accentTip"),
                        FS_M,
                        cx,
                    )
                    .color(th.text_2)
                    .wrap(),
                    own.is_some(),
                    th,
                )
                .on_press_tx(|this: &mut Client, tx| {
                    // One's own starts where the theme's is, so switching
                    // it on changes nothing yet.
                    let accent = match this.prefs.accent {
                        Some(_) => None,
                        None => {
                            let (hue, chroma) =
                                theme_accent(&this.prefs.theme, this.system_dark.get());
                            Some(Accent { hue, chroma })
                        }
                    };
                    this.wear_accent(accent, true, tx);
                }),
            )
            .child(picks);
        if let Some(a) = own {
            // `.spectrum`: what the slider under it goes through.
            let spectrum = |colours: Vec<rune::Color>| {
                row()
                    .h(8.0)
                    .w_full()
                    .radius(4.0)
                    .clip_rounded(4.0)
                    .children(colours.into_iter().map(|c| el().grow(1.0).h_full().fill(c)))
            };
            let hues = spectrum((0..13).map(|i| colour(i as f32 * 30.0, a.chroma)).collect());
            let strengths = spectrum(
                [0.0, 0.25, 0.5, 0.75, 1.0]
                    .iter()
                    .map(|part| colour(a.hue, part * MAX_CHROMA))
                    .collect(),
            );
            fn moved(
                this: &mut Client,
                drag: &mut Drag,
                tx: &mut Tx,
                to: fn(Accent, f32) -> Accent,
            ) {
                let Some(now) = this.prefs.accent else {
                    return;
                };
                if drag.phase == Phase::Down {
                    // Hue and the strength's step in one number, to go back to.
                    drag.data = now.hue.clamp(0.0, 359.9) + (now.chroma / 0.005).round() * 1000.0;
                }
                let up = drag.phase == Phase::Up;
                let next = if up && drag.cancelled() {
                    // Let go of beside the window: as it was.
                    Accent {
                        hue: drag.data.rem_euclid(1000.0).min(359.9),
                        chroma: chroma_at((drag.data / 1000.0).floor()),
                    }
                } else {
                    to(now, parts::slider_part(drag.x, drag.w))
                };
                this.wear_accent(Some(next), up, tx);
            }
            let hue = parts::slider("set-accent-hue", a.hue / 359.0, th)
                .label(t("settings.look.colour"))
                .on_drag(|this: &mut Client, drag: &mut Drag, tx| {
                    moved(this, drag, tx, |a, part| Accent {
                        hue: hue_at(part * 359.0),
                        ..a
                    });
                })
                .on_step(|this: &mut Client, by, tx| {
                    if let Some(a) = this.prefs.accent {
                        let hue = hue_at(a.hue + by as f32);
                        this.wear_accent(Some(Accent { hue, ..a }), true, tx);
                    }
                });
            let strength = parts::slider("set-accent-chroma", a.chroma / MAX_CHROMA, th)
                .label(t("settings.look.strength"))
                .on_drag(|this: &mut Client, drag: &mut Drag, tx| {
                    moved(this, drag, tx, |a, part| Accent {
                        chroma: chroma_at(part * CHROMA_STEPS),
                        ..a
                    });
                })
                .on_step(|this: &mut Client, by, tx| {
                    if let Some(a) = this.prefs.accent {
                        let chroma = chroma_at((a.chroma / 0.005).round() + by as f32);
                        this.wear_accent(Some(Accent { chroma, ..a }), true, tx);
                    }
                });
            let under = |spectrum: El, slider: El| col().gap(S1).child(spectrum).child(slider);
            page = page
                // `.preview`: the accent as a ground with writing on it,
                // and as writing.
                .child(
                    row()
                        .key("set-accent-preview")
                        .center_y()
                        .gap(S3)
                        .child(
                            row()
                                .px(S3)
                                .py(S1)
                                .radius(RADIUS_S)
                                .fill(th.accent)
                                .child(parts::words(t("settings.look.preview"), th.on_accent)),
                        )
                        .child(parts::words(t("settings.look.preview"), th.accent)),
                )
                // `.pair`: the two sliders side by side.
                .child(
                    row()
                        .gap(S4)
                        .child(
                            parts::field(t("settings.look.colour"), under(hues, hue), th)
                                .grow(1.0)
                                .min_w(0.0),
                        )
                        .child(
                            parts::field(
                                t("settings.look.strength"),
                                under(strengths, strength),
                                th,
                            )
                            .grow(1.0)
                            .min_w(0.0),
                        ),
                )
                .child(parts::hint(t("settings.look.accentHint"), th));
        }
        page.child(
            parts::check("set-faces", t("settings.look.faces"), p.faces, th).on_press(
                |this: &mut Client| {
                    this.prefs.faces = !this.prefs.faces;
                    this.save_prefs();
                    this.restyle();
                },
            ),
        )
        .child(
            parts::check(
                "set-less-motion",
                t("settings.look.lessMotion"),
                p.less_motion,
                th,
            )
            .on_press(|this: &mut Client| {
                this.prefs.less_motion = !this.prefs.less_motion;
                this.trace(|| format!("less motion {}", this.prefs.less_motion));
                this.save_prefs();
                this.restyle();
            }),
        )
    }

    fn about_tab(&self, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        // One line for what this is: this program counts its own
        // versions, and was built with the desktop app's changes up to
        // the newest in its notes, which is named here as well, so that
        // the two numbers are not taken for one another.
        let (line, mono) = marked_mono(&version_line(notes()));
        // `<source>its source</source>`: a link to where it is kept.
        let mut source = String::new();
        let mut linked = None;
        for (tag, part) in super::i18n::parts(&t("settings.about.source")) {
            if tag.as_deref() == Some("source") {
                linked = Some(source.len()..source.len() + part.len());
            }
            source.push_str(&part);
        }
        let mut source_line = rich(
            source,
            linked
                .iter()
                .map(|r| {
                    Span::new(r.start, r.end)
                        .color(th.accent)
                        .underline(th.accent)
                })
                .collect::<Vec<_>>(),
        )
        .key("set-source")
        .font(TEXT_S)
        .color(th.text_3)
        .wrap();
        if let Some(range) = linked {
            source_line = source_line
                .link(Link::new(range, "source").href(SOURCE))
                .on_link(|this: &mut Client, _: &str, tx| {
                    if let Err(e) = tx.open_url(SOURCE) {
                        this.say_notice(e.to_string());
                    }
                });
        }
        let section = || col().gap(S3);
        // Where the identity and the settings are kept, to be found by
        // hand: as text to select, and a way to open it.
        let dir = self.store.dir().to_owned();
        let folder = section()
            .key("set-folder")
            .child(parts::heading(t("native.about.folder"), th))
            .child(parts::hint(t("native.about.folderHint"), th))
            .child(
                row()
                    .center_y()
                    .gap(S2)
                    .child(
                        parts::selection_with_menu(
                            text(dir.display().to_string())
                                .font(TEXT_S.mono())
                                .color(th.text_2)
                                .wrap_anywhere(),
                            "set-folder-path",
                            th,
                        )
                        .grow(1.0)
                        .min_w(0.0),
                    )
                    .child(
                        parts::btn(
                            "set-folder-open",
                            t("native.about.openFolder"),
                            Kind::Plain,
                            th,
                        )
                        .on_press_tx(move |this: &mut Client, tx| {
                            if let Err(e) = tx.open_path(&dir) {
                                this.say_notice(e.to_string());
                            }
                        }),
                    ),
            );
        col()
            .gap(S5)
            .child(
                section()
                    .child(
                        rich(line, mono)
                            .key("set-version")
                            .font(TEXT_M)
                            .color(th.text)
                            .wrap(),
                    )
                    .child(source_line)
                    .child(parts::hint(notices_line(), th)),
            )
            .children(self.update_section(cx))
            .child(folder)
            .child(
                section()
                    .child(parts::heading(t("settings.about.log"), th))
                    .child(parts::hint(t("settings.about.logHint"), th))
                    .child(
                        row().child(
                            parts::btn(
                                "set-stream-log",
                                t("settings.about.logSave"),
                                Kind::Plain,
                                th,
                            )
                            .on_press_tx(|this: &mut Client, tx| this.save_stream_log(tx)),
                        ),
                    ),
            )
            .child(
                section()
                    .child(parts::heading(t("settings.about.changes"), th))
                    .child(parts::hint(t("settings.about.changesHint"), th))
                    .child(self.notes_view()),
            )
    }

    /// Asks where to keep what was measured of the pictures sent and
    /// watched (`streamlog.rs`), and writes it there.
    fn save_stream_log(&mut self, tx: &mut Tx) {
        let threads = std::thread::available_parallelism().map_or(0, |n| n.get());
        let head = format!(
            "Schatter native {}, {}, {threads} threads",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
        );
        match self.stage.log().text(&head) {
            Some(text) => {
                let data = std::sync::Arc::new(text.into_bytes());
                self.save_eph("schatter-streams.txt".into(), data, tx);
            }
            None => self.say_notice(t("settings.about.logNone")),
        }
    }

    /// The update of this program, as Settings → About has it on the web:
    /// what is being loaded, or what is on offer.
    fn update_section(&self, _cx: &mut Cx<Client>) -> Option<El> {
        let th = &self.th;
        let mut out = col()
            .gap(S3)
            .key("set-update")
            .child(parts::heading(t("settings.about.update"), th));
        if let Some(u) = &self.app_update {
            let (version, server) = (u.package.version.as_str(), u.package.host.as_str());
            out = match u.state {
                super::UpdateState::Loading(part) => out.child(parts::hint(
                    tp(
                        "sidebar.app.updateLoading",
                        &[
                            ("version", version),
                            ("server", server),
                            ("part", &part.to_string()),
                        ],
                    ),
                    th,
                )),
                super::UpdateState::Ready | super::UpdateState::Installing => out
                    .child(parts::hint(
                        tp("sidebar.app.updateLoaded", &[("version", version)]),
                        th,
                    ))
                    .child(
                        row().child(
                            parts::btn(
                                "set-update-restart",
                                t("sidebar.app.restart"),
                                Kind::Primary,
                                th,
                            )
                            .on_press_tx(|this: &mut Client, tx| this.restart_to_update(tx)),
                        ),
                    ),
                super::UpdateState::Failed => {
                    let words = tp(
                        "sidebar.app.updateFailed",
                        &[("version", version), ("server", server)],
                    );
                    let plain = words.replace("<link>", "").replace("</link>", "");
                    out.child(parts::hint(plain, th))
                }
            };
            return Some(out);
        }
        let offer = self.newest_offer()?;
        out = out
            .child(parts::hint(
                tp(
                    "sidebar.app.updateOffer",
                    &[("version", &offer.version), ("server", &offer.host)],
                ),
                th,
            ))
            .child(parts::hint(
                tp("settings.about.updateHint", &[("server", &offer.host)]),
                th,
            ));
        // What the file will be checked against, to be read and compared
        // by hand: in view, not only in a tooltip.
        let sha = parts::keeps_selection(
            text(format!("SHA-256 {}", offer.sha256))
                .key("set-update-sha")
                .font(TEXT_S.mono())
                .color(th.text_3)
                .wrap_anywhere(),
            th,
        );
        let button = if self.self_update(&offer).is_some() {
            parts::btn("set-update", t("sidebar.app.update"), Kind::Plain, th)
                .on_press(move |this: &mut Client| this.load_update(offer.clone()))
        } else {
            let href = offer.href.clone();
            parts::btn(
                "set-update-get",
                format!(
                    "{} ({})",
                    tp("settings.about.download", &[("version", &offer.version)]),
                    crate::ui::chat::size(offer.size)
                ),
                Kind::Plain,
                th,
            )
            .on_press_tx(move |this: &mut Client, tx| {
                if let Err(e) = tx.open_url(&href) {
                    this.say_notice(format!("{e:?}"));
                }
            })
        };
        Some(out.child(row().child(button)).child(sha))
    }

    /// The newest version of this program the servers offer, noticed or
    /// not.
    fn newest_offer(&self) -> Option<crate::offer::Offer> {
        let own = env!("CARGO_PKG_VERSION");
        self.servers
            .iter()
            .filter_map(|s| {
                let info = s.state.as_ref().map(|st| &st.server)?;
                crate::offer::offer(info.native.as_ref(), &s.key)
            })
            .filter(|o| crate::offer::newer(&o.version, own))
            .reduce(|best, o| {
                if crate::offer::newer(&o.version, &best.version) {
                    o
                } else {
                    best
                }
            })
    }

    /// The patch notes (`Changelog.svelte`), newest first: the newest
    /// release open, the others folded; a click on a release opens it and
    /// folds the one open. The notes are the ones this program was built
    /// with, so, as in a browser, the first is this build's: marked "This
    /// version" with the accent's bar at its left (the web's
    /// `.release.current`, on the ground the others have).
    fn notes_view(&self) -> El {
        let th = &self.th;
        let releases = notes();
        let newest = crate::changelog::newest(releases);
        let open = match self.notes_open {
            Some(usize::MAX) => None,
            Some(i) => Some(i),
            None => newest,
        };
        let mut list = col().gap(S2).key("changelog");
        for (i, r) in releases.iter().enumerate() {
            let is_open = Some(i) == open;
            let head = row()
                .key(format!("changelog-{i}"))
                .reachable()
                .expanded(is_open)
                .role("button")
                .cursor(Cursor::Pointer)
                .gap(S2)
                .px(S3)
                .py(S2)
                .child(
                    text(if r.unreleased {
                        t("settings.about.unreleased")
                    } else {
                        r.version.clone()
                    })
                    .font(weight(TEXT_M, MEDIUM))
                    .color(th.text),
                )
                .children(r.date.as_ref().map(|d| parts::small(d.clone(), th.text_2)))
                .children((i == 0).then(|| {
                    // What this build has: the changes up to here, which
                    // is not this program's own version.
                    el().key("changelog-current")
                        .self_center()
                        .px(S2)
                        .radius(999.0)
                        .fill(th.accent_soft)
                        .child(parts::small(t("native.about.included"), th.text))
                }))
                .on_press(move |this: &mut Client| {
                    let now_open = this
                        .notes_open
                        .map_or(newest, |o| (o != usize::MAX).then_some(o));
                    this.notes_open = Some(if now_open == Some(i) { usize::MAX } else { i });
                });
            let mut release = col().radius(RADIUS_S).fill(th.fill).child(head);
            if i == 0 {
                release = release.clip_rounded(RADIUS_S).child(
                    el().pin(Some(0.0), Some(0.0), None, Some(0.0))
                        .w(3.0)
                        .fill(th.accent),
                );
            }
            if is_open {
                let mut body = col().gap(S2).px(S3).pb(S3);
                for g in &r.groups {
                    if let Some(title) = &g.title {
                        body = body.child(inline_text(title, weight(TEXT_S, MEDIUM), th.text, th));
                    }
                    for note in &g.notes {
                        body = body.child(inline_text(note, TEXT_S, th.text_2, th));
                    }
                    for item in &g.items {
                        body =
                            body.child(row().gap(S2).child(parts::small("•", th.text_2)).child(
                                inline_text(item, TEXT_S, th.text_2, th).grow(1.0).shrink(),
                            ));
                    }
                }
                release = release.child(body);
            }
            list = list.child(release);
        }
        list
    }
}

/// The patch notes this program was built with, read once.
/// The file of the notices of the libraries in this program, where a
/// package put it: beside the program (the Windows installer, the tarball
/// started where it lies) or in `share/doc` of its prefix (deb, rpm, the
/// tarball unpacked into one, the AppImage). Looked for once.
fn notices_file() -> Option<&'static std::path::Path> {
    static FILE: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    FILE.get_or_init(|| {
        const NAME: &str = "THIRD-PARTY-NOTICES.txt";
        let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
        [
            dir.join(NAME),
            dir.join("../share/doc/schatter-native").join(NAME),
        ]
        .into_iter()
        .find(|p| p.is_file())
        .map(|p| p.canonicalize().unwrap_or(p))
    })
    .as_deref()
}

/// One line for Settings → About: the program holds software of others,
/// and where their notices are, or that the packages bring them.
/// The line that says what this is: its own version and build, and the
/// newest release of the desktop app whose changes it has.
fn version_line(releases: &[crate::changelog::Release]) -> String {
    let (version, build) = (env!("CARGO_PKG_VERSION"), env!("SCHATTER_BUILD"));
    match releases.first().filter(|r| !r.unreleased) {
        Some(r) => tp(
            "native.about.version",
            &[
                ("version", version),
                ("build", build),
                ("changes", &r.version),
            ],
        ),
        None => tp(
            "native.about.versionAlone",
            &[("version", version), ("build", build)],
        ),
    }
}

fn notices_line() -> String {
    match notices_file() {
        Some(path) => tp(
            "native.about.notices",
            &[("path", &path.display().to_string())],
        ),
        None => t("native.about.noticesMissing"),
    }
}

fn notes() -> &'static [crate::changelog::Release] {
    static NOTES: std::sync::OnceLock<Vec<crate::changelog::Release>> = std::sync::OnceLock::new();
    NOTES.get_or_init(|| crate::changelog::parse(crate::changelog::NOTES))
}

/// A line of the patch notes with the inline marks of messages (bold,
/// italics, code, links), as text and nothing more.
fn inline_text(line: &str, font: TextStyle, colour: rune::Color, th: &Theme) -> El {
    use super::markup::Inline;
    fn flat(
        nodes: &[Inline],
        bold: bool,
        italic: bool,
        text: &mut String,
        spans: &mut Vec<Span>,
        links: &mut Vec<(std::ops::Range<usize>, String)>,
        th: &Theme,
    ) {
        for node in nodes {
            let start = text.len();
            match node {
                Inline::Text(t) | Inline::Mention(t) => text.push_str(t),
                Inline::Code(t) => {
                    text.push_str(t);
                    spans.push(Span::new(start, text.len()).mono());
                    continue;
                }
                Inline::Link(url) => {
                    text.push_str(url);
                    spans.push(
                        Span::new(start, text.len())
                            .color(th.accent)
                            .underline(th.accent),
                    );
                    links.push((start..text.len(), super::markup::target(url)));
                    continue;
                }
                Inline::Bold(c) => {
                    flat(c, true, italic, text, spans, links, th);
                    continue;
                }
                Inline::Italic(c) | Inline::Spoiler(c) => {
                    flat(c, bold, true, text, spans, links, th);
                    continue;
                }
            }
            let mut span = Span::new(start, text.len());
            if bold {
                span = span.weight(BOLD);
            }
            if italic {
                span = span.italic();
            }
            if bold || italic {
                spans.push(span);
            }
        }
    }
    let mut text = String::new();
    let mut spans = Vec::new();
    let mut links = Vec::new();
    flat(
        &super::markup::parse_inline(line),
        false,
        false,
        &mut text,
        &mut spans,
        &mut links,
        th,
    );
    let mut out = rich(text, spans).font(font).color(colour).wrap();
    let pressable = !links.is_empty();
    for (range, url) in links {
        out = out.link(rune::Link::new(range, format!("o{url}")).href(url));
    }
    if pressable {
        out = out.on_link(|_: &mut Client, id: &str, tx| {
            if let Some(url) = id.strip_prefix('o') {
                let _ = tx.open_url(url);
            }
        });
    }
    out
}

/// Where the source is kept (`__APP_SOURCE__` on the web).
const SOURCE: &str = env!("CARGO_PKG_REPOSITORY");

/// `text` without its `<mono>` marks, and the spans that were between
/// them, in the face of code.
fn marked_mono(text: &str) -> (String, Vec<Span>) {
    let mut plain = String::with_capacity(text.len());
    let mut spans = Vec::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("<mono>") {
        plain.push_str(before);
        let (inside, after) = after.split_once("</mono>").unwrap_or((after, ""));
        spans.push(Span::new(plain.len(), plain.len() + inside.len()).mono());
        plain.push_str(inside);
        rest = after;
    }
    plain.push_str(rest);
    (plain, spans)
}

/// A picture made ready to send: a PNG, JPEG or GIF; for a person a
/// square of at most 256 pixels, for a server the shape it has, at most
/// 640; at most `max_bytes`. A GIF is sent as it is, so that it moves.
pub fn prepare_picture(
    path: &std::path::Path,
    square: bool,
    max_bytes: usize,
    max_side: u32,
) -> Result<Vec<u8>, String> {
    let Some(data) = crate::store::read_up_to(path, 32 << 20).map_err(|e| e.to_string())? else {
        return Err(tp(
            "core.picture.tooLarge",
            &[("size", &(max_bytes / 1024).to_string())],
        ));
    };
    let mime = crate::fetch::mime_of(&data, "");
    if !matches!(mime.as_str(), "image/png" | "image/jpeg" | "image/gif") {
        return Err(t("core.picture.type"));
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(&data))
        .with_guessed_format()
        .map_err(|_| t("core.picture.notRead"))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(512 << 20);
    reader.limits(limits);
    let picture = reader.decode().map_err(|_| t("core.picture.notRead"))?;
    if mime == "image/gif" {
        if picture.width() > max_side || picture.height() > max_side {
            return Err(tp(
                "core.picture.gifSize",
                &[("pixels", &max_side.to_string())],
            ));
        }
        if data.len() > max_bytes {
            return Err(tp(
                "core.picture.tooLarge",
                &[("size", &(max_bytes / 1024).to_string())],
            ));
        }
        return Ok(data);
    }
    let picture = if square {
        let side = picture.width().min(picture.height());
        let (x, y) = ((picture.width() - side) / 2, (picture.height() - side) / 2);
        picture
            .crop_imm(x, y, side, side)
            .thumbnail(256.min(max_side), 256.min(max_side))
    } else {
        let side = 640.min(max_side);
        picture.thumbnail(side, side)
    };
    for quality in [90u8, 80, 65, 50] {
        let mut out = Vec::new();
        let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
        if encoder.encode_image(&picture.to_rgb8()).is_ok() && out.len() <= max_bytes {
            return Ok(out);
        }
    }
    Err(tp(
        "core.picture.tooLarge",
        &[("size", &(max_bytes / 1024).to_string())],
    ))
}

/// The key of the words for a theme's name.
fn theme_key(id: &str) -> &'static str {
    match id {
        "moss-light" => "settings.theme.mossLight",
        "contrast-dark" => "settings.theme.contrastDark",
        "slate" => "settings.theme.slate",
        "paper" => "settings.theme.paper",
        "plum" => "settings.theme.plum",
        "tide" => "settings.theme.tide",
        "dawn" => "settings.theme.dawn",
        "oxblood" => "settings.theme.oxblood",
        "glass" => "native.theme.glass",
        "glass-clear" => "native.theme.glassClear",
        "metal" => "native.theme.metal",
        _ => "settings.theme.mossDark",
    }
}

/// What an identity's file is called by this program: what it writes, and
/// what a desktop opens with it. Its content decides what it is.
pub const IDENTITY_EXT: &str = "schatter-identity";

/// The most an identity's file is read of: one is a few hundred bytes.
const IDENTITY_MOST: u64 = 64 * 1024;

/// The text of an identity's file, or why it is not one to read.
pub fn read_identity_file(path: &std::path::Path) -> Result<String, String> {
    crate::store::read_up_to(path, IDENTITY_MOST)
        .ok()
        .flatten()
        .and_then(|data| String::from_utf8(data).ok())
        .ok_or_else(|| t("core.identity.notFile"))
}

/// Whether the file at `path` holds an identity: what it says, not what
/// it is called. One is never sent anywhere as a file: it holds the key.
pub fn holds_identity(path: &std::path::Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= IDENTITY_MOST)
        && read_identity_file(path)
            .is_ok_and(|text| schatter_core::idfile::looks_like_identity(&text))
}

/// The file dialog for a picture (one's own, the card's, a server's) lists
/// the kinds the web client's takes (`accept="image/png,image/jpeg,image/gif"`);
/// one of another kind chosen all the same is refused after.
pub(super) fn picture_files() -> FileDialogOptions {
    FileDialogOptions::default().filter(t("native.file.pictures"), &["png", "jpg", "jpeg", "gif"])
}

/// [`Client::profile_note`], on the settings where they are open: on top,
/// or under a question asked over them.
fn note_in(
    dialog: &mut Option<super::Dialog>,
    under: &mut Option<super::Under>,
    about: NoteAbout,
    note: Option<Note>,
) -> bool {
    let open = match dialog {
        Some(super::Dialog::Settings(d)) => Some(d),
        _ => {
            let mut under = under.as_mut();
            loop {
                match under {
                    None => break None,
                    Some(u) => match &mut *u.dialog {
                        super::Dialog::Settings(d) => break Some(d),
                        _ => under = u.below.as_deref_mut(),
                    },
                }
            }
        }
    };
    let Some(d) = open else {
        return false;
    };
    match note {
        Some(note) => d.note = Some(note),
        // Only what is said of the same thing is taken away.
        None if d.note.as_ref().is_some_and(|n| n.about == about) => d.note = None,
        None => {}
    }
    true
}

/// [`Client::server_icon_error`], on the dialog that is open.
fn icon_error_in(
    dialog: &mut Option<super::Dialog>,
    whose: &PictureFor,
    why: Option<String>,
) -> bool {
    let PictureFor::Server(key) = whose else {
        return false;
    };
    match dialog {
        Some(super::Dialog::ServerSettings(d)) if &d.server == key => {
            d.icon_error = why;
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Key;

    /// Of a desktop that keeps the key from every program it is not said
    /// that it writes in ours; nor that it is heard, once it was refused.
    #[test]
    fn what_is_said_of_the_key_to_talk_is_true_of_each_desktop() {
        let (here, also, portal) = (
            "settings.voice.pttHint",
            "settings.voice.pttHintAlso",
            "settings.voice.pttHintPortal",
        );
        let heard = Standing::Heard(None);
        for (way, stands, on, says) in [
            (Some(Way::Portal), Some(&heard), true, portal),
            (Some(Way::Portal), None, true, portal),
            (Some(Way::Portal), Some(&Standing::Refused), true, here),
            (Some(Way::Portal), None, false, here),
            (Some(Way::Look), Some(&heard), true, also),
            (Some(Way::Look), None, false, here),
        ] {
            assert_eq!(
                ptt_says(way, stands, on, &["F8".into()]),
                says,
                "{way:?} {stands:?} {on}"
            );
        }
        // The key it uses is another than the one here, or may be.
        let other = "settings.voice.pttHintPortalOther";
        for (used, says) in [("F8", portal), ("F9", other), ("Leertaste", other)] {
            let heard = Standing::Heard(Some(used.into()));
            let names = ["F8".to_owned()];
            assert_eq!(
                ptt_says(Some(Way::Portal), Some(&heard), true, &names),
                says,
                "{used}"
            );
        }
    }

    /// The desktop's word for the key it uses: the one asked for, another, or
    /// not to be told (`client/scripts/keys.check.mjs` has the same).
    #[test]
    fn the_key_a_desktop_took_is_told_by_every_name_it_goes_by() {
        use Took::{Other, Same, Unsure};
        for (names, used, is) in [
            (&["F8"][..], "F8", Same),
            (&["F8"], " f8 ", Same),
            (&["F8"], "Press F8", Same),
            (&["F8"], "Drücke F8", Same),
            (&["F8"], "F9", Other),
            (&["F8"], "Ctrl+F8", Other),
            (&["F8"], "Press <Control>F8", Other),
            (&["F8"], "F9 (the desktop's own)", Other),
            (&["F8"], "XF8", Unsure),
            // By the name it was asked for: what is written on the key is in
            // the language of the settings.
            (&["Leertaste", "space"], "space", Same),
            (&["Leertaste", "space"], "Press space", Same),
            (&["Space", ""], "Espacio", Unsure),
            (&["^", "dead_circumflex"], "dead_circumflex", Same),
            (&["^", "dead_circumflex"], "Dead circumflex", Same),
            (&["^", "dead_circumflex"], "^", Same),
            (&["^", "dead_circumflex"], "x", Other),
            (&["`", "grave"], "grave", Same),
        ] {
            let heard = Standing::Heard(Some(used.into()));
            let names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
            assert_eq!(took(Some(&heard), &names), is, "{names:?}: {used}");
        }
        #[cfg(target_os = "linux")]
        assert_eq!(key_names("^")[1], "dead_circumflex");
    }

    /// An identity's file is told by what is in it, not by its name, and
    /// so is one that means to be one; nothing else is taken for one.
    #[test]
    fn an_identity_file_is_told_by_what_is_in_it() {
        let dir = std::env::temp_dir().join(format!("schatter-idfile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let identity = schatter_core::Identity::generate("Mo").unwrap();
        let file = |name: &str, data: &[u8]| {
            let path = dir.join(name);
            std::fs::write(&path, data).unwrap();
            path
        };
        // Whatever it is called.
        for name in ["a.schatter-identity", "a.json", "holiday.png", "noname"] {
            assert!(
                holds_identity(&file(name, identity.export().as_bytes())),
                "{name}"
            );
        }
        // One of another version, or broken, still holds a key.
        let later = identity.export().replace("\"v\": 1", "\"v\": 2");
        assert!(holds_identity(&file("later.json", later.as_bytes())));
        assert!(schatter_core::idfile::looks_like_identity(
            r#"{"secretKey": "00"}"#
        ));
        assert!(schatter_core::idfile::looks_like_identity(
            r#"{"type": "schatter-identity"}"#
        ));
        // Not one.
        assert!(!holds_identity(&file(
            "other.json",
            br#"{"type": "photo"}"#
        )));
        assert!(!holds_identity(&file("text.txt", b"schatter-identity")));
        assert!(!holds_identity(&file("bin", &[0xff, 0xfe, 0x00])));
        assert!(!holds_identity(&dir), "a folder");
        assert!(!holds_identity(&dir.join("gone")));
        // Too large to be one is not read.
        let mut large = identity.export().into_bytes();
        large.resize(70 * 1024, b' ');
        assert!(!holds_identity(&file("large.json", &large)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Why a server's picture could not be used is said under it while
    /// that server's settings are open, as the web client says it; else
    /// it is a notice. Choosing again takes it away.
    #[test]
    fn the_file_dialog_for_a_picture_lists_pictures() {
        let filters = picture_files().filters;
        assert_eq!(filters.len(), 1);
        assert_eq!(filters[0].1, ["png", "jpg", "jpeg", "gif"]);
        assert!(!filters[0].0.starts_with("native."), "no words for it");
    }

    /// What came of an export, an import or a picture is said in the
    /// profile, also under the question asked over the settings, and a
    /// notice only where they are closed; taking one away leaves what is
    /// said of another thing.
    #[test]
    fn what_the_profile_did_is_said_in_it() {
        use super::super::Dialog;
        let blank = || SettingsDialog {
            tab: Tab::Profile,
            name: TextEdit::new("Mo"),
            capturing: false,
            capturing_global: None,
            refused: Vec::new(),
            taken: None,
            open_select: None,
            unusable: None,
            note: None,
        };
        let note = |about, error, text: &str| Note {
            about,
            error,
            text: text.into(),
        };
        let held = |d: &Option<Dialog>, u: &Option<super::super::Under>| match (
            d,
            u.as_ref().map(|u| &*u.dialog),
        ) {
            (Some(Dialog::Settings(s)), _) | (_, Some(Dialog::Settings(s))) => s.note.clone(),
            _ => None,
        };
        let mut dialog = Some(Dialog::Settings(blank()));
        let mut under = None;
        let error = note(NoteAbout::Picture, true, "too large");
        assert!(note_in(
            &mut dialog,
            &mut under,
            NoteAbout::Picture,
            Some(error.clone())
        ));
        assert_eq!(held(&dialog, &under), Some(error.clone()));
        // Taking away what is said of the identity leaves the picture's.
        assert!(note_in(&mut dialog, &mut under, NoteAbout::Identity, None));
        assert_eq!(held(&dialog, &under), Some(error));
        assert!(note_in(&mut dialog, &mut under, NoteAbout::Picture, None));
        assert_eq!(held(&dialog, &under), None);
        // Under a question asked over the settings.
        let mut under = dialog.take().map(|d| super::super::Under {
            dialog: Box::new(d),
            opener: None,
            below: None,
        });
        let mut dialog = Some(Dialog::Confirm(super::super::dialogs::Confirm {
            title: String::new(),
            body: String::new(),
            action: String::new(),
            danger: true,
            then: Then::Nothing,
        }));
        let done = note(NoteAbout::Identity, false, "exported");
        assert!(note_in(
            &mut dialog,
            &mut under,
            NoteAbout::Identity,
            Some(done.clone())
        ));
        assert_eq!(held(&dialog, &under), Some(done));
        // Closed: a notice.
        assert!(!note_in(
            &mut None,
            &mut None,
            NoteAbout::Identity,
            Some(note(NoteAbout::Identity, true, "x"))
        ));
    }

    #[test]
    fn a_server_pictures_error_is_said_under_it() {
        let server: crate::net::Key = "https://a.example".into();
        let mut dialog = Some(super::super::Dialog::ServerSettings(
            super::super::dialogs::ServerSettings {
                server: server.clone(),
                name: rune::TextEdit::new("Harbour"),
                slots: [0; 3],
                slot_text: Default::default(),
                icon_error: None,
            },
        ));
        let error = |d: &Option<super::super::Dialog>| match d {
            Some(super::super::Dialog::ServerSettings(d)) => d.icon_error.clone(),
            _ => None,
        };
        let it = PictureFor::Server(server.clone());
        assert!(icon_error_in(&mut dialog, &it, Some("too large".into())));
        assert_eq!(error(&dialog).as_deref(), Some("too large"));
        assert!(icon_error_in(&mut dialog, &it, None));
        assert_eq!(error(&dialog), None);
        // One's own picture, or another server's: a notice.
        assert!(!icon_error_in(
            &mut dialog,
            &PictureFor::Me,
            Some("x".into())
        ));
        let other = PictureFor::Server("https://b.example".into());
        assert!(!icon_error_in(&mut dialog, &other, Some("x".into())));
        assert!(!icon_error_in(&mut None, &it, Some("x".into())));
        assert_eq!(error(&dialog), None);
    }

    /// Why a file or a password is not taken has words in every language
    /// (`idfile::Problem::words`), and so has what a keyring says.
    #[test]
    fn every_problem_with_a_file_has_words() {
        use crate::keyring::Why;
        use schatter_core::idfile::Problem;
        for language in ["en", "de"] {
            super::super::i18n::use_language(language);
            for key in [
                Problem::NotFile,
                Problem::Damaged,
                Problem::Newer,
                Problem::Password,
                Problem::Keyring,
                Problem::TooShort,
                Problem::TooLong,
                Problem::Memory,
                Problem::Random,
            ]
            .map(|p| p.words().to_owned())
            .into_iter()
            .chain(
                [Why::None, Why::Locked, Why::Late, Why::Wrong]
                    .iter()
                    .flat_map(|why| {
                        ["core", "settings"].map(|area| format!("{area}.keyring.{}", why.name()))
                    }),
            ) {
                assert_ne!(t(&key), key, "{language}");
            }
        }
        super::super::i18n::use_language("en");
    }

    #[test]
    fn a_key_held_with_shift_is_named_by_what_it_types_alone() {
        let named = |base, key| based_name(base, &key);
        assert_eq!(
            named(Some('`'), Key::Text("~".into())).as_deref(),
            Some("`")
        );
        assert_eq!(
            named(Some('a'), Key::Text("A".into())).as_deref(),
            Some("a")
        );
        assert_eq!(
            named(Some(' '), Key::Text(" ".into())).as_deref(),
            Some("space")
        );
        // A key that types nothing is named as it is.
        assert_eq!(named(None, Key::Function(8)).as_deref(), Some("f8"));
        assert_eq!(named(None, Key::Text("ab".into())), None);
    }

    #[test]
    fn the_line_on_the_meter_is_where_its_level_is() {
        // The ends of the meter are the web's: -70 dB and -10 dB, and it
        // steps 1 dB, as the web's slider: 61 levels.
        assert_eq!(nearest(0.0), -70);
        assert_eq!(nearest(1.0), -10);
        assert_eq!(on_meter(-10.0), 1.0);
        let mut levels = std::collections::BTreeSet::new();
        for threshold_db in schatter_gate::MIN_THRESHOLD_DB..=schatter_gate::MAX_THRESHOLD_DB {
            let gate = schatter_gate::Settings {
                threshold_db,
                ..Default::default()
            };
            assert_eq!(nearest(on_meter(gate.floor_db())), threshold_db);
            levels.insert(nearest(on_meter(gate.floor_db())));
        }
        assert_eq!(levels.len(), 61);
        // Anywhere along the meter is a whole decibel in its range.
        for i in 0..=1000 {
            let db = nearest(i as f32 / 1000.0);
            assert!((-70..=-10).contains(&db));
        }
        // What is no number is the left end, and no panic.
        assert_eq!(on_meter(f32::NAN), 0.0);
        assert_eq!(on_meter(f32::NEG_INFINITY), 0.0);
        assert_eq!(nearest(f32::NAN), -70);
    }

    #[test]
    fn the_hold_steps_from_its_shortest_to_its_longest() {
        assert_eq!(hold_at(0.0), 100);
        assert_eq!(hold_at(f32::from(HOLD_STEPS)), 1500);
        assert_eq!(hold_at(-3.0), 100);
        assert_eq!(hold_at(1e9), 1500);
        assert_eq!(hold_at(f32::NAN), 100);
        assert_eq!(held(1500), f32::from(HOLD_STEPS));
        assert_eq!(held(0), 0.0);
        assert_eq!(hold_at(held(650)), 650);
    }

    #[test]
    fn the_marks_of_code_are_taken_out_wherever_they_stand() {
        let (plain, spans) = marked_mono("A <mono>1.0</mono>, b <mono>x</mono>");
        assert_eq!(plain, "A 1.0, b x");
        assert_eq!(spans.len(), 2);
        assert_eq!(marked_mono("plain").0, "plain");
        // A mark that is not closed takes the rest.
        assert_eq!(marked_mono("a <mono>b").0, "a b");
        assert_eq!(marked_mono("</mono><mono>").0, "</mono>");
    }

    #[test]
    fn a_name_is_held_to_what_a_server_takes() {
        use crate::names::{clean, error as name_error};
        assert_eq!(clean("  Mo \t\n the\u{7}  Cat "), "Mo the Cat");
        assert_eq!(clean("\u{0}\u{9f}"), "");
        assert!(name_error("", 32).is_some());
        assert!(name_error("   ", 32).is_some());
        assert_eq!(name_error("Mo", 32), None);
        // Characters, not bytes: an emoji is one.
        assert_eq!(name_error("😀😀😀", 3), None);
        assert!(name_error("😀😀😀😀", 3).is_some());
        // What is not seen: a joiner, a direction mark, a tag.
        for hidden in [
            "a\u{200d}b",
            "a\u{202e}b",
            "a\u{e0041}",
            "a\u{ad}b",
            "\u{3164}x",
        ] {
            assert!(name_error(hidden, 32).is_some(), "{hidden:?}");
        }
        assert_eq!(name_error("Zoë Ωmega 猫", 32), None);
    }

    #[test]
    fn an_accent_is_set_in_the_web_clients_steps() {
        assert_eq!(CHROMA_STEPS, (MAX_CHROMA / 0.005).round());
        assert_eq!(chroma_at(0.0), 0.0);
        assert!((chroma_at(32.0) - 0.16).abs() < 1e-6);
        assert_eq!(chroma_at(1e9), MAX_CHROMA);
        assert_eq!(chroma_at(-5.0), 0.0);
        assert_eq!(chroma_at(f32::NAN), 0.0);
        assert_eq!(hue_at(359.4), 359.0);
        assert_eq!(hue_at(400.0), 359.0);
        assert_eq!(hue_at(-1.0), 0.0);
        assert_eq!(hue_at(f32::NAN), 0.0);
        // The quick picks are the web client's, by name, hue and strength.
        let listed = include_str!("../../../client/src/lib/themes.ts");
        for (name, hue, chroma) in ACCENT_PICKS {
            let line = format!("{{ key: '{name}', hue: {hue}, chroma: {chroma} }}");
            assert!(listed.contains(&line), "{line}");
        }
        assert_eq!(listed.matches("{ key: '").count(), ACCENT_PICKS.len());
        assert!(listed.contains("ACCENT_MAX_CHROMA = 0.3;"));
    }

    #[test]
    fn a_key_is_shown_as_the_web_client_shows_it() {
        assert_eq!(key_label("a"), "A");
        assert_eq!(key_label("`"), "`");
        assert_eq!(key_label("f8"), "F8");
        assert_eq!(key_label("f12"), "F12");
        assert_eq!(key_label("pageup"), "Pageup");
        assert_eq!(key_label(""), "");
        assert_eq!(key_label("ß"), "SS");
    }

    #[test]
    fn a_key_is_named_as_the_settings_keep_it() {
        assert_eq!(key_name(&Key::Text("A".into())).as_deref(), Some("a"));
        assert_eq!(key_name(&Key::Text("`".into())).as_deref(), Some("`"));
        assert_eq!(key_name(&Key::Text(" ".into())).as_deref(), Some("space"));
        assert_eq!(key_name(&Key::Command('M')).as_deref(), Some("m"));
        assert_eq!(key_name(&Key::Function(8)).as_deref(), Some("f8"));
        assert_eq!(key_name(&Key::Escape).as_deref(), Some("escape"));
        // What an input method hands over is no key, nor is nothing.
        assert_eq!(key_name(&Key::Text("ab".into())), None);
        assert_eq!(key_name(&Key::Text(String::new())), None);
    }
}
