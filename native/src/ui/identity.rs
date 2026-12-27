//! Identities as files, with a password on them or without, and what the
//! window shows where the system's keyring does not open the one kept here:
//! the web client's `IdentityExport.svelte`, `IdentityUnlock.svelte` and
//! `Locked.svelte`, in the same words.
//!
//! The key of a password takes a while to work out, and a keyring may take
//! as long as a person does: both happen beside the window, and what comes
//! back is for the dialog that asked and no other (`no`).

use std::sync::atomic::{AtomicU64, Ordering};

use rune::{Cx, El, FileDialogOptions, TextEdit, Tx, col, row, text, text_input};
use schatter_core::idfile::{self, Locked, Problem};
use schatter_core::{Identity, IdentityFile};
use zeroize::Zeroizing;

use super::i18n::{t, tn, tp};
use super::parts::{self, Kind};
use super::settings::{IDENTITY_EXT, NoteAbout, read_identity_file};
use super::theme::*;
use super::{Client, Dialog, Start, cut};
use crate::keyring::Why;
use crate::store::{Keeping, Shut};

/// Starts what goes to the servers, as the identity given.
pub type Boot = Box<dyn FnOnce(Identity)>;

fn next_no() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed)
}

/// Saving an identity as a file.
pub struct Export {
    /// Its key.
    who: String,
    name: String,
    protect: bool,
    password: TextEdit,
    again: TextEdit,
    error: Option<String>,
    /// The file is being made, for this turn of it.
    busy: Option<u64>,
}

/// What becomes of an identity once its file is open.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    /// It is the first: the welcome asked, or the first does not open.
    First,
    /// It is offered to keep beside the others.
    Offer,
}

/// The password of an identity's file.
pub struct Unlock {
    file: Locked,
    then: Taken,
    password: TextEdit,
    error: Option<String>,
    busy: Option<u64>,
}

/// The first identity is sealed and does not open: there is nobody to be,
/// and nothing goes to a server, until it does or the person says what
/// else is to happen.
pub struct Shutter {
    shut: Shut,
    /// A try is under way that was asked for.
    busy: Option<u64>,
    /// Asked whether to begin as someone new.
    fresh: bool,
    error: Option<String>,
    boot: Boot,
    start: Start,
}

impl Shutter {
    pub fn new(shut: Shut, boot: Boot, start: Start) -> Self {
        Self {
            shut,
            busy: None,
            fresh: false,
            error: None,
            boot,
            start,
        }
    }

    /// An answer of the keyring: to the try `no`, or to the start's. Whether
    /// the identity is to be looked at: a yes counts whenever it comes. A no
    /// is of its own try, and does not end one that is still under way.
    fn heard(&mut self, said: Result<(), Why>, no: Option<u64>) -> bool {
        if let Err(why) = said
            && self.busy == no
        {
            self.busy = None;
            self.shut.why = why;
        }
        said.is_ok()
    }
}

fn export_of(s: &mut Client) -> Option<&mut Export> {
    match &mut s.dialog {
        Some(Dialog::IdentityExport(d)) => Some(d),
        _ => None,
    }
}

fn unlock_of(s: &mut Client) -> Option<&mut Unlock> {
    match &mut s.dialog {
        Some(Dialog::IdentityUnlock(d)) => Some(d),
        _ => None,
    }
}

/// A password's field: what is in it is never shown, and wiped with it.
fn secret(
    edit: &TextEdit,
    key: &'static str,
    label: String,
    pick: fn(&mut Client) -> Option<&mut TextEdit>,
    go: fn(&mut Client, &mut Tx),
    th: &Theme,
) -> El {
    parts::field(
        label.clone(),
        parts::input(
            text_input(edit, TEXT_M)
                .key(key)
                .label(label)
                .single_line()
                .on_edit(rune::edit_access(move |s: &mut Client| s.edit(pick)))
                .secure()
                .on_submit(go),
            th,
        ),
        th,
    )
}

/// Runs `work` beside the window and hands what it made to `done`.
fn beside<T: Send + 'static>(
    s: &Client,
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(&mut Client, T, &mut Tx) + Send + 'static,
) -> bool {
    let app = s.app.clone();
    std::thread::Builder::new()
        .name("identity".into())
        .spawn(move || {
            let made = work();
            app.update(move |s: &mut Client, tx| done(s, made, tx));
        })
        .is_ok()
}

impl Client {
    // ------------------------------------------------------------- out

    /// Asks how an identity (`who`, its key) is to be saved as a file any
    /// client can import.
    pub(super) fn export_identity(&mut self, who: String, tx: &mut Tx) {
        let Some(own) = self.selves.iter().find(|v| v.id == who) else {
            return;
        };
        let mut password = TextEdit::new("");
        password.focused = true;
        let name = if own.name.trim().is_empty() {
            t("native.identity.unnamed")
        } else {
            cut(&own.name, 32)
        };
        let dialog = Export {
            who,
            name,
            protect: true,
            password,
            again: TextEdit::new(""),
            error: None,
            busy: None,
        };
        self.open_over(Dialog::IdentityExport(dialog), tx);
    }

    fn export_go(&mut self, tx: &mut Tx) {
        let store = self.store.clone();
        let Some(d) = export_of(self).filter(|d| d.busy.is_none()) else {
            return;
        };
        d.error = None;
        let password = d.protect.then(|| Zeroizing::new(d.password.text.clone()));
        if let Some(password) = &password {
            if let Err(why) = idfile::password_ok(password) {
                d.error = Some(t(why.words()));
                return;
            }
            if !idfile::same_password(password, &d.again.text) {
                d.error = Some(t("settings.identity.passwordDiffers"));
                return;
            }
        }
        let no = next_no();
        d.busy = Some(no);
        let who = d.who.clone();
        let work = move || {
            // Its key goes no further than this thread.
            let identity = store.identity_by(&who).ok_or(Problem::Damaged)?;
            match password {
                Some(password) => identity.export_locked(&password),
                None => Ok(identity.export()),
            }
            .map(Zeroizing::new)
        };
        let begun = beside(self, work, move |s, made, tx| {
            let Some(d) = export_of(s).filter(|d| d.busy == Some(no)) else {
                return;
            };
            d.busy = None;
            match made {
                Ok(file) => s.export_save(file, tx),
                Err(why) => d.error = Some(t(why.words())),
            }
        });
        if !begun && let Some(d) = export_of(self) {
            d.busy = None;
        }
        let _ = tx;
    }

    /// Asks where the file goes, and writes it there.
    fn export_save(&mut self, file: Zeroizing<String>, tx: &mut Tx) {
        let Some(d) = export_of(self) else {
            return;
        };
        let name = format!("schatter-{}.{IDENTITY_EXT}", &d.who[..8]);
        let words = if d.protect {
            "native.identity.exportedLocked"
        } else {
            "native.identity.exported"
        };
        tx.save_file(
            FileDialogOptions {
                directory: Some(crate::fetch::home().unwrap_or_else(std::env::temp_dir)),
                file_name: Some(name),
                ..FileDialogOptions::default()
            },
            move |this: &mut Client, picked, tx| {
                let failed = |this: &mut Client, why: String| match export_of(this) {
                    Some(d) => d.error = Some(why),
                    None => this.profile_say(NoteAbout::Identity, true, why),
                };
                let path = match picked {
                    Ok(Some(path)) => path,
                    Ok(None) => return,
                    Err(e) => return failed(this, super::no_file_window(&e)),
                };
                if let Err(e) = crate::store::write_private(&path, file.as_bytes()) {
                    return failed(this, tp("native.identity.exportFailed", &[("why", &e)]));
                }
                if export_of(this).is_some() {
                    this.close(tx);
                }
                let said = tp(words, &[("path", &path.display().to_string())]);
                // Asked before it is forgotten: said there too.
                if let Some(Dialog::Confirm(c)) = &mut this.dialog
                    && let super::dialogs::Then::RemoveIdentity { exported, .. } = &mut c.then
                {
                    *exported = Some(said.clone());
                }
                this.profile_say(NoteAbout::Identity, false, said);
            },
        );
    }

    pub(super) fn export_view(&self, d: &Export, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let title = tp("settings.identity.exportTitle", &[("name", &d.name)]);
        let mut form = col()
            .gap(S4)
            .child(self.title(title, cx))
            .child(parts::hint(t("settings.identity.exportBody"), th))
            .child(
                parts::check(
                    "dlg-export-protect",
                    t("settings.identity.protect"),
                    d.protect,
                    th,
                )
                .on_press(|s: &mut Client| {
                    if let Some(d) = export_of(s).filter(|d| d.busy.is_none()) {
                        d.protect = !d.protect;
                        d.error = None;
                    }
                }),
            );
        form = if d.protect {
            form.child(secret(
                &d.password,
                "dlg-export-password",
                t("settings.identity.password"),
                |s| export_of(s).map(|d| &mut d.password),
                Self::export_go,
                th,
            ))
            .child(secret(
                &d.again,
                "dlg-export-again",
                t("settings.identity.passwordAgain"),
                |s| export_of(s).map(|d| &mut d.again),
                Self::export_go,
                th,
            ))
            .child(parts::hint(t("settings.identity.passwordLost"), th))
        } else {
            form.child(parts::hint(t("settings.identity.unprotected"), th))
        };
        form.children(
            d.error
                .as_ref()
                .map(|e| parts::error_text(e.clone(), th).key("dlg-export-error")),
        )
        .child(self.go_row(
            "dlg-export",
            t(if d.busy.is_some() {
                "settings.identity.locking"
            } else {
                "settings.identity.save"
            }),
            d.busy.is_none(),
            Self::export_go,
        ))
    }

    /// Cancel, and what the dialog is for.
    fn go_row(&self, key: &str, go: String, can: bool, act: fn(&mut Client, &mut Tx)) -> El {
        let th = &self.th;
        let go = parts::btn(format!("{key}-go"), go, Kind::Primary, th);
        row()
            .justify_end()
            .gap(S2)
            .child(
                parts::btn(format!("{key}-cancel"), t("common.cancel"), Kind::Quiet, th)
                    .on_press_tx(|s: &mut Client, tx| s.close(tx)),
            )
            .child(if can {
                go.on_press_tx(act)
            } else {
                super::dialogs::faded(go, th)
            })
    }

    // -------------------------------------------------------------- in

    /// An identity's file, read: what it holds is taken as `then` says,
    /// once its password was asked for, where it has one, or its key found
    /// in the keyring, where this computer sealed it.
    pub(super) fn take_file(&mut self, text: &str, then: Taken, tx: &mut Tx) {
        let file = match IdentityFile::read(text) {
            Ok(IdentityFile::Open(identity)) => return self.taken(identity, then, tx),
            Ok(IdentityFile::Locked(file)) => file,
            Err(why) => return self.not_taken(t(why.words()), then),
        };
        if file.keyring().is_none() {
            let mut password = TextEdit::new("");
            password.focused = true;
            let dialog = Unlock {
                file,
                then,
                password,
                error: None,
                busy: None,
            };
            return self.open_over(Dialog::IdentityUnlock(dialog), tx);
        }
        let store = self.store.clone();
        beside(
            self,
            move || store.find_key(&file, true),
            move |s, found, tx| match found {
                Ok(identity) => s.taken(identity, then, tx),
                Err(why) => {
                    log::info!("a sealed file: the keyring is {}", why.name());
                    s.not_taken(t(Problem::Keyring.words()), then);
                }
            },
        );
    }

    fn taken(&mut self, identity: Identity, then: Taken, tx: &mut Tx) {
        match then {
            Taken::Offer => self.offer_identity(identity, tx),
            Taken::First if self.shutter.is_some() => self.shutter_take(Some(identity), tx),
            // Asked for while there was nobody, and the keyring opened
            // meanwhile: who is there now is not replaced unasked.
            Taken::First if !self.my_name.trim().is_empty() => self.offer_identity(identity, tx),
            Taken::First => self.welcome_identity(identity, tx),
        }
    }

    pub(super) fn not_taken(&mut self, why: String, then: Taken) {
        match (then, &mut self.shutter) {
            (Taken::First, Some(s)) => s.error = Some(why),
            (Taken::First, None) if !self.my_name.trim().is_empty() => {
                self.profile_say(NoteAbout::Identity, true, why);
            }
            (Taken::First, None) => self.welcome_said = Some((true, why)),
            (Taken::Offer, _) => self.profile_say(NoteAbout::Identity, true, why),
        }
    }

    fn unlock_go(&mut self, _tx: &mut Tx) {
        let Some(d) = unlock_of(self).filter(|d| d.busy.is_none() && !d.password.text.is_empty())
        else {
            return;
        };
        d.error = None;
        let no = next_no();
        d.busy = Some(no);
        let (file, then) = (d.file.clone(), d.then);
        let password = Zeroizing::new(d.password.text.clone());
        let begun = beside(
            self,
            move || file.open(&password),
            move |s, opened, tx| {
                let Some(d) = unlock_of(s).filter(|d| d.busy == Some(no)) else {
                    return;
                };
                d.busy = None;
                match opened {
                    Ok(identity) => {
                        s.close(tx);
                        s.taken(identity, then, tx);
                    }
                    // To be tried again as often as wanted.
                    Err(why) => {
                        d.error = Some(t(why.words()));
                        d.password.clear();
                        s.trace(|| "password wrong".into());
                    }
                }
            },
        );
        if !begun && let Some(d) = unlock_of(self) {
            d.busy = None;
        }
    }

    pub(super) fn unlock_view(&self, d: &Unlock, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let name = d.file.name();
        let name = if name.is_empty() {
            t("native.identity.unnamed")
        } else {
            name
        };
        col()
            .gap(S4)
            .child(self.title(t("settings.identity.unlockTitle"), cx))
            .child(parts::hint(
                tp("settings.identity.unlockBody", &[("name", &name)]),
                th,
            ))
            .child(secret(
                &d.password,
                "dlg-unlock-password",
                t("settings.identity.password"),
                |s| unlock_of(s).map(|d| &mut d.password),
                Self::unlock_go,
                th,
            ))
            .children(
                d.error
                    .as_ref()
                    .map(|e| parts::error_text(e.clone(), th).key("dlg-unlock-error")),
            )
            .child(parts::hint(t("settings.identity.unlockLost"), th))
            .child(self.go_row(
                "dlg-unlock",
                t(if d.busy.is_some() {
                    "settings.identity.unlocking"
                } else {
                    "settings.identity.unlock"
                }),
                d.busy.is_none() && !d.password.text.is_empty(),
                Self::unlock_go,
            ))
    }

    /// Asks for an identity's file, to be taken as `then` says.
    pub(super) fn choose_identity(&mut self, then: Taken, tx: &mut Tx) {
        tx.open_file(
            // What is in it decides, not its name: both kinds are offered.
            FileDialogOptions::default()
                .filter(t("native.identity.fileKind"), &[IDENTITY_EXT, "json"]),
            move |this: &mut Client, picked, tx| {
                // The word that it is being chosen goes.
                match then {
                    Taken::First => this.welcome_said = None,
                    Taken::Offer => _ = this.profile_note(NoteAbout::Identity, None),
                }
                match picked {
                    Ok(Some(path)) => match read_identity_file(&path) {
                        Ok(text) => this.take_file(&text, then, tx),
                        Err(why) => this.not_taken(why, then),
                    },
                    Ok(None) => {}
                    Err(e) => this.not_taken(super::no_file_window(&e), then),
                }
            },
        );
    }

    // ------------------------------------------------------ the keyring

    /// What the keyring said to the start, after the window stood already.
    pub fn ring_said(&mut self, said: Result<(), Why>, tx: &mut Tx) {
        self.ring_answered(said, None, tx);
    }

    /// The same, to the try `no` or to the start's.
    fn ring_answered(&mut self, said: Result<(), Why>, no: Option<u64>, tx: &mut Tx) {
        self.look_at_keys();
        self.trace(|| format!("keyring {}", said.map_or_else(Why::name, |()| "opens")));
        let Some(s) = &mut self.shutter else {
            return;
        };
        if !s.heard(said, no) {
            return;
        }
        match self.store.identity("") {
            Ok(identity) => self.shutter_up(identity, tx),
            Err(_) => _ = s.heard(Err(Why::Wrong), no),
        }
    }

    pub(super) fn look_at_keys(&mut self) {
        self.keeping = self.store.keeping();
        self.unopened = self.store.unopened();
        self.open_beside = self.store.open_beside();
    }

    fn shutter_again(&mut self, _tx: &mut Tx) {
        let store = self.store.clone();
        let Some(s) = self.shutter.as_mut().filter(|s| s.busy.is_none()) else {
            return;
        };
        let no = next_no();
        s.busy = Some(no);
        s.error = None;
        let begun = beside(
            self,
            move || {
                let said = store.open_ring(true);
                if said.is_ok() {
                    store.once_open();
                }
                said
            },
            move |c, said, tx| c.ring_answered(said, Some(no), tx),
        );
        if !begun && let Some(s) = &mut self.shutter {
            s.busy = None;
        }
    }

    /// `identity` out of a file, or somebody new, is the first from now
    /// on. The sealed one is put aside as it is.
    fn shutter_take(&mut self, identity: Option<Identity>, tx: &mut Tx) {
        let Some(s) = &mut self.shutter else {
            return;
        };
        let was = (s.shut.id.clone(), s.shut.name.clone());
        let done = || -> Result<Identity, String> {
            let mut identity = match identity {
                Some(identity) => identity,
                None => Identity::generate("").map_err(|e| e.to_string())?,
            };
            if identity.id() == was.0 && identity.name.is_empty() {
                identity.name.clone_from(&was.1);
            }
            self.store.take_place(&identity, &was.0)?;
            Ok(identity)
        };
        match done() {
            Ok(identity) => {
                self.shutter_up(identity, tx);
                // Sealed as well, where the keyring takes it.
                self.seal_now(false);
            }
            Err(e) => {
                if let Some(s) = &mut self.shutter {
                    s.error = Some(format!("{} {e}", t("core.keyring.notKept")));
                }
            }
        }
    }

    /// There is somebody to be: the program begins.
    fn shutter_up(&mut self, identity: Identity, tx: &mut Tx) {
        let Some(s) = self.shutter.take() else {
            return;
        };
        self.trace(|| format!("identity {}", identity.id()));
        self.is_now(&identity);
        (s.boot)(identity);
        self.started(s.start, tx);
    }

    /// Seals what is still open, beside the window. With `ask` the system
    /// may put a question to the person.
    fn seal_now(&mut self, ask: bool) {
        if self.sealing {
            return;
        }
        let store = self.store.clone();
        self.sealing = beside(
            self,
            move || store.seal_all(ask),
            move |s, said, _| {
                s.sealing = false;
                s.look_at_keys();
                s.trace(|| format!("sealed {}", said.map_or_else(Why::name, |()| "all")));
                // Still switched off: the line in the settings does not say
                // what went wrong.
                if let Err(why) = said
                    && ask
                    && s.keeping == Some(Keeping::Off)
                {
                    let why = t(&format!("settings.keyring.{}", why.name()));
                    s.profile_say(NoteAbout::Identity, true, why);
                }
            },
        );
    }

    /// Asks whether to switch the sealing off: over the settings, or at the
    /// start (`offered`), where a password had to be entered for it.
    pub(super) fn ask_seal_off(&mut self, offered: bool, tx: &mut Tx) {
        let what = t("settings.keyring.unsealBody");
        let (title, body) = if offered {
            let why = t("core.keyring.offer");
            (t("core.keyring.offerTitle"), format!("{why} {what}"))
        } else {
            (t("settings.keyring.unsealTitle"), what)
        };
        let confirm = super::dialogs::Confirm {
            title,
            body,
            action: t("settings.keyring.unseal"),
            danger: true,
            then: super::dialogs::Then::SealOff,
        };
        self.open_over(Dialog::Confirm(confirm), tx);
    }

    pub(super) fn seal_off(&mut self) {
        if self.sealing {
            return;
        }
        let store = self.store.clone();
        self.sealing = beside(
            self,
            move || store.seal_off(),
            |s, said, _| {
                s.sealing = false;
                s.look_at_keys();
                s.trace(|| format!("sealing off {}", said.is_ok()));
                if let Err(e) = said {
                    let why = format!("{} {e}", t("core.keyring.notKept"));
                    s.profile_say(NoteAbout::Identity, true, why);
                }
            },
        );
    }

    /// The window while the first identity does not open.
    pub(super) fn shutter_view(&self, s: &Shutter) -> El {
        let th = &self.th;
        let mut form = col().w(400.0).gap(S4).children(super::mark_view()).child(
            text(t("core.keyring.title"))
                .font(TEXT_L)
                .color(th.text)
                .wrap(),
        );
        if !s.shut.id.is_empty() {
            let name = if s.shut.name.is_empty() {
                t("native.identity.unnamed")
            } else {
                s.shut.name.clone()
            };
            form = form.child(
                parts::words(
                    tp(
                        "core.keyring.whose",
                        &[("name", &name), ("key", &parts::fingerprint(&s.shut.id))],
                    ),
                    th.text_2,
                )
                .wrap(),
            );
        }
        let again = parts::btn("shut-again", t("core.view.again"), Kind::Primary, th);
        form = form
            .child(
                parts::words(t(&format!("core.keyring.{}", s.shut.why.name())), th.text)
                    .wrap()
                    .key("shut-why")
                    .role("status"),
            )
            .child(parts::hint(t("core.keyring.kept"), th))
            .child(if s.busy.is_some() {
                super::dialogs::faded(again, th)
            } else {
                again.on_press_tx(Self::shutter_again)
            })
            .child(
                parts::btn("shut-file", t("core.keyring.file"), Kind::Plain, th)
                    .on_press_tx(|s: &mut Client, tx| s.choose_identity(Taken::First, tx)),
            );
        let fresh = |s: &mut Client, on: bool| {
            if let Some(s) = &mut s.shutter {
                s.fresh = on;
            }
        };
        form = if s.fresh {
            form.child(
                col()
                    .gap(S2)
                    .padding(S3)
                    .radius(RADIUS_S)
                    .fill(th.danger_soft)
                    .child(parts::words(t("core.keyring.freshAsk"), th.text).wrap())
                    .child(
                        row()
                            .justify_end()
                            .flex_wrap()
                            .gap(S2)
                            .child(
                                parts::btn("shut-stay", t("common.cancel"), Kind::Quiet, th)
                                    .on_press(move |s: &mut Client| fresh(s, false)),
                            )
                            .child(
                                parts::btn(
                                    "shut-fresh-go",
                                    t("core.keyring.freshGo"),
                                    Kind::Danger,
                                    th,
                                )
                                .on_press_tx(|s: &mut Client, tx| s.shutter_take(None, tx)),
                            ),
                    ),
            )
        } else {
            form.child(
                parts::btn("shut-fresh", t("core.keyring.fresh"), Kind::Quiet, th).on_press_tx(
                    move |s: &mut Client, tx| {
                        fresh(s, true);
                        // Where the button was the question stands now: the
                        // keys are on what changes nothing.
                        tx.focus_when_shown("shut-stay", tx.focus_visible());
                    },
                ),
            )
        };
        form = form.children(
            s.error
                .as_ref()
                .map(|e| parts::error_text(e.clone(), th).key("shut-error")),
        );
        row()
            .w_full()
            .h_full()
            .center()
            .fill(th.surface)
            .child(form)
    }

    /// In the settings: how the keys lie on the disk, and what can be done.
    pub(super) fn keeping_view(&self) -> Option<El> {
        let th = &self.th;
        let keeping = self.keeping?;
        let mut said = match keeping {
            Keeping::Sealed => t("settings.keyring.sealed"),
            Keeping::Next => t("settings.keyring.next"),
            Keeping::Boot => t("settings.keyring.boot"),
            Keeping::Unsure => t("settings.keyring.unsure"),
            Keeping::Off => t("settings.keyring.off"),
            Keeping::Unwritten => t("native.keyring.unwritten"),
            Keeping::Folder => t("native.keyring.folder"),
            Keeping::Open(why) => t(&format!("settings.keyring.{}", why.name())),
        };
        said.push(' ');
        said.push_str(&t("settings.keyring.backup"));
        let mut section = col()
            .gap(S3)
            .child(parts::hint(said, th).key("set-id-keeping"));
        if self.unopened > 0 {
            let count = i64::try_from(self.unopened).unwrap_or(i64::MAX);
            section = section.child(
                parts::error_text(tn("native.identity.unopened", count, &[]), th)
                    .key("set-id-unopened"),
            );
        }
        // The first is sealed, and another could not be.
        let beside = if keeping == Keeping::Sealed {
            self.open_beside
        } else {
            0
        };
        if beside > 0 {
            let count = i64::try_from(beside).unwrap_or(i64::MAX);
            section = section.child(
                parts::error_text(tn("native.keyring.beside", count, &[]), th).key("set-id-beside"),
            );
        }
        let to_seal = beside > 0
            || matches!(
                keeping,
                Keeping::Open(_) | Keeping::Unwritten | Keeping::Off
            );
        let press = |button: El, go: fn(El) -> El| {
            if self.sealing {
                super::dialogs::faded(button, th)
            } else {
                go(button)
            }
        };
        let mut buttons = row().gap(S2);
        if to_seal {
            let seal = parts::btn("set-id-seal", t("settings.keyring.seal"), Kind::Plain, th);
            buttons = buttons.child(press(seal, |b| {
                b.on_press(|s: &mut Client| s.seal_now(true))
            }));
        }
        if !matches!(keeping, Keeping::Off | Keeping::Folder) {
            let stop = t("settings.keyring.unseal");
            let stop = parts::btn("set-id-unseal", stop, Kind::Quiet, th);
            buttons = buttons.child(press(stop, |b| {
                b.on_press_tx(|s: &mut Client, tx| s.ask_seal_off(false, tx))
            }));
        }
        if keeping != Keeping::Folder {
            section = section.child(buttons);
        }
        Some(section)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Asked twice at once, by the start and by the person: the first no
    /// ends nothing, and a yes counts from whichever it comes.
    #[test]
    fn a_no_ends_its_own_try_and_a_yes_counts_from_any() {
        let shut = Shut {
            why: Why::Late,
            id: "ab".repeat(32),
            name: "Mo".into(),
        };
        let mut s = Shutter::new(shut, Box::new(drop), Start::default());
        s.busy = Some(7);
        assert!(!s.heard(Err(Why::Locked), None));
        assert_eq!((s.busy, s.shut.why), (Some(7), Why::Late));
        assert!(s.heard(Ok(()), Some(7)));
        assert!(s.heard(Ok(()), None) && s.heard(Ok(()), Some(3)));
        assert!(!s.heard(Err(Why::None), Some(7)));
        assert_eq!((s.busy, s.shut.why), (None, Why::None));
        assert!(!s.heard(Err(Why::Locked), None));
        assert_eq!(s.shut.why, Why::Locked);
    }
}
