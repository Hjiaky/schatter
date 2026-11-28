//! The settings (`SettingsDialog.svelte`): profile, voice, screen,
//! messages, look, about. What is set here is this device's, kept in
//! `settings.json`; the name and the picture go to every server.

use rune::{
    Align, Cursor, Cx, El, FileDialogOptions, KeyEvent, ScrollSpec, Shadow, TextEdit, Tx, col, el,
    row, text, text_input,
};

use super::i18n::{LOCALES, t, tp};
use super::parts::{self, Kind};
use super::theme::*;
use super::{Client, Dialog, cut};
use crate::net::{Cmd, Key};
use crate::store::Accent;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Profile,
    Voice,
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
}

impl SettingsDialog {
    pub fn new(client: &Client) -> Self {
        Self {
            tab: Tab::Profile,
            name: TextEdit::new(client.my_name.clone()),
            capturing: false,
            capturing_global: None,
            refused: Vec::new(),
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
/// they were always kept ("f8", "space", "a", "`"). `None` for what is no
/// key to hold: a modifier alone, a media key.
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
        _ => return None,
    })
}

/// The settings dialog that is open, for a handler.
fn settings(s: &mut Client) -> Option<&mut SettingsDialog> {
    match &mut s.dialog {
        Some(Dialog::Settings(d)) => Some(d),
        _ => None,
    }
}

impl Client {
    fn rename(&mut self, name: String, _tx: &mut Tx) {
        let name = name.trim().to_owned();
        if name.is_empty() {
            return;
        }
        self.my_name = name.clone();
        self.send(Cmd::SetName(name));
        self.say_notice(t("common.done"));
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
                .min()
                .unwrap_or((256 * 1024, 1024)),
            PictureFor::Server(key) => self
                .server(key)
                .and_then(|s| s.state.as_ref())
                .map_or((256 * 1024, 1024), |st| {
                    (st.server.limits.avatar, st.server.limits.avatar_side)
                }),
        };
        tx.open_file(
            FileDialogOptions::default(),
            move |this: &mut Client, picked, _tx| {
                let Ok(Some(path)) = picked else {
                    return;
                };
                let square = matches!(whose, PictureFor::Me);
                // shortcut: made ready here, where the window waits for it
                // (a file of at most 32 MB); on a thread of its own once
                // the window has a way to hear from one.
                match prepare_picture(&path, square, limit.0, limit.1) {
                    Ok(data) => match &whose {
                        PictureFor::Me => this.send(Cmd::SetAvatar(Some(data))),
                        PictureFor::Server(key) => {
                            use base64::Engine;
                            let data = base64::engine::general_purpose::STANDARD.encode(&data);
                            this.send(Cmd::Request {
                                server: key.clone(),
                                request: schatter_core::wire::Request::SetIcon { data: Some(data) },
                            });
                        }
                    },
                    Err(why) => this.say_notice(why),
                }
            },
        );
    }

    /// Writes the identity to a file the web client can import.
    fn export_identity(&mut self, tx: &mut Tx) {
        let Ok(identity) = self.store.identity("") else {
            return;
        };
        let name = format!("schatter-identity-{}.json", &identity.id()[..8]);
        let dir = std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let text = identity.export();
        tx.save_file(
            FileDialogOptions {
                directory: Some(dir),
                file_name: Some(name),
                ..FileDialogOptions::default()
            },
            move |this: &mut Client, picked, _tx| {
                let Ok(Some(path)) = picked else {
                    return;
                };
                if let Err(e) = crate::store::write_private(&path, text.as_bytes()) {
                    this.say_notice(e);
                }
            },
        );
    }

    /// Takes an identity from a file (the web client's), and is that
    /// person from now on, on every server.
    fn import_identity(&mut self, tx: &mut Tx) {
        let name = self.my_name.clone();
        tx.open_file(
            FileDialogOptions::default(),
            move |this: &mut Client, picked, _tx| {
                let Ok(Some(path)) = picked else {
                    return;
                };
                let read = std::fs::metadata(&path)
                    .ok()
                    .filter(|m| m.len() <= 64 * 1024)
                    .and_then(|_| std::fs::read_to_string(&path).ok());
                let Some(text) = read else {
                    this.say_notice(t("core.identity.notFile"));
                    return;
                };
                match schatter_core::Identity::import(&text) {
                    Ok(mut identity) => {
                        // The name stays the one in use if the file has none.
                        if identity.name.trim().is_empty() {
                            identity.name = name.clone();
                        }
                        this.me = identity.id().to_owned();
                        this.my_name = identity.name.clone();
                        this.say_notice(tp(
                            "settings.identity.imported",
                            &[("name", &identity.name)],
                        ));
                        this.send(Cmd::SetIdentity(identity));
                    }
                    Err(_) => this.say_notice(t("core.identity.damaged")),
                }
            },
        );
    }

    pub(super) fn settings_view(&self, d: &SettingsDialog, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        // `.seg.nav`: the pages on one piece of ground, the open one on the
        // surface.
        let mut tabs = col().padding(S1).radius(RADIUS_S).fill(th.fill).w(168.0);
        for (tab, key) in [
            (Tab::Profile, "settings.tab.profile"),
            (Tab::Voice, "settings.tab.voice"),
            (Tab::Screen, "settings.tab.screen"),
            (Tab::Messages, "settings.tab.messages"),
            (Tab::Look, "settings.tab.look"),
            (Tab::About, "settings.tab.about"),
        ] {
            tabs = tabs.child(
                // As high as an option is, where there is no room to share.
                parts::seg_option(format!("set-stab-{key}"), t(key), d.tab == tab, th)
                    .min_h(H_ICON)
                    .justify_start()
                    .on_press(move |this: &mut Client| {
                        if let Some(d) = settings(this) {
                            d.tab = tab;
                        }
                        this.term_hover = None;
                        // The test is seen on the voice page only.
                        if tab != Tab::Voice && this.mic_testing {
                            this.end_mic_test();
                        }
                    }),
            );
        }
        let page = match d.tab {
            Tab::Profile => self.profile_tab(d, cx),
            Tab::Voice => self.voice_tab(d, cx),
            Tab::Screen => self.screen_tab(cx),
            Tab::Messages => self.messages_tab(cx),
            Tab::Look => self.look_tab(cx),
            Tab::About => self.about_tab(cx),
        };
        col()
            .gap(S4)
            .child(self.title(t("settings.title"), cx))
            .child(
                row().items_start().gap(S5).h(600.0).child(tabs).child(
                    col()
                        .key("set-page")
                        .grow(1.0)
                        .min_w(0.0)
                        .h_full()
                        .gap(S5)
                        .scroll(ScrollSpec::default())
                        .child(page),
                ),
            )
    }

    fn profile_tab(&self, d: &SettingsDialog, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let id = self.me.clone();
        // `shortId`, as the web client writes a key: its first eight
        // signs in two fours.
        let short = format!(
            "{}·{}",
            id.chars().take(4).collect::<String>(),
            id.chars().skip(4).take(4).collect::<String>()
        );
        let copy = id.clone();
        // Save is offered once the name differs from the one in use.
        let typed = d.name.text.trim();
        let changed = !typed.is_empty() && typed != self.my_name;
        let name = cut(&self.my_name, 32);
        let picture = self.active.as_ref().and_then(|key| self.face(key, &id));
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
                .on_edit(|this: &mut Client| this.edit(|this| settings(this).map(|d| &mut d.name)))
                .on_input_change(|this: &mut Client, _tx| {
                    if let Some(d) = settings(this) {
                        parts::cap(&mut d.name, 32);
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
            name_row = name_row.child(
                parts::btn("set-rename", t("common.save"), Kind::Primary, th).on_press_tx(rename),
            );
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
                parts::btn("set-pic-remove", t("common.remove"), Kind::Quiet, th)
                    .on_press(|this: &mut Client| this.send(Cmd::SetAvatar(None))),
            );
        }
        let section = || col().gap(S3);
        col()
            .gap(S5)
            .child(
                section()
                    .child(name_row)
                    .child(face)
                    .child(parts::hint(t("settings.picture.hint"), th)),
            )
            .child(
                section()
                    .child(parts::words(t("settings.identity.title"), th.text))
                    .child(
                        self.term(
                            "key-term",
                            &t("settings.identity.about"),
                            t("settings.identity.keyTip"),
                            FS_S,
                            cx,
                        )
                        .color(th.text_3)
                        .wrap(),
                    )
                    .child(
                        row()
                            .items_end()
                            .gap(S2)
                            .child(
                                col()
                                    .grow(1.0)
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
                                    .child(text(short).font(TEXT_S.mono()).color(th.text_2)),
                            )
                            .child(
                                parts::btn("set-id-copy", t("common.copy"), Kind::Quiet, th)
                                    .on_press_tx(move |this: &mut Client, tx| {
                                        tx.copy(copy.clone());
                                        this.say_notice(t("common.copied"));
                                    }),
                            ),
                    )
                    .child(
                        row()
                            .gap(S2)
                            .child(
                                parts::btn(
                                    "set-id-export",
                                    t("settings.identity.export"),
                                    Kind::Plain,
                                    th,
                                )
                                .on_press_tx(|this: &mut Client, tx| this.export_identity(tx)),
                            )
                            .child(
                                parts::btn(
                                    "set-id-import",
                                    t("settings.identity.import"),
                                    Kind::Plain,
                                    th,
                                )
                                .on_press_tx(|this: &mut Client, tx| this.import_identity(tx)),
                            ),
                    )
                    // Only here: where the file is, to carry it by hand.
                    .child(parts::hint(
                        tp(
                            "native.identity.file",
                            &[(
                                "path",
                                &self.store.dir().join("identity.json").display().to_string(),
                            )],
                        ),
                        th,
                    )),
            )
    }

    fn voice_tab(&self, d: &SettingsDialog, cx: &mut Cx<Client>) -> El {
        use schatter_gate::{MAX_SENSITIVITY, Mode};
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
        let mut sensitivity = parts::seg(th);
        for n in 0..=MAX_SENSITIVITY {
            sensitivity = sensitivity.child(
                parts::seg_option(
                    format!("set-sens-{n}"),
                    n.to_string(),
                    gate.sensitivity == n,
                    th,
                )
                .on_press(move |this: &mut Client| {
                    this.set_gate(schatter_gate::Settings {
                        sensitivity: n,
                        ..this.gate
                    });
                }),
            );
        }
        let key_label = if d.capturing {
            t("settings.pressKey")
        } else {
            self.prefs.ptt_key.clone()
        };
        let devices = schatter_audio::names();
        let mut inputs = col().gap(S1);
        for (i, name) in std::iter::once(String::new())
            .chain(devices.0.into_iter().take(16))
            .enumerate()
        {
            let chosen = self.prefs.input_device == name;
            let label = if name.is_empty() {
                t("native.device.default")
            } else {
                cut(&name, 60)
            };
            inputs = inputs.child(
                parts::check(format!("set-in-{i}"), label, chosen, th).on_press(
                    move |this: &mut Client| {
                        this.prefs.input_device = name.clone();
                        this.save_prefs();
                        this.send(Cmd::Devices {
                            input: this.prefs.input_device.clone(),
                            output: this.prefs.output_device.clone(),
                        });
                    },
                ),
            );
        }
        let mut outputs = col().gap(S1);
        for (i, name) in std::iter::once(String::new())
            .chain(devices.1.into_iter().take(16))
            .enumerate()
        {
            let chosen = self.prefs.output_device == name;
            let label = if name.is_empty() {
                t("native.device.default")
            } else {
                cut(&name, 60)
            };
            outputs = outputs.child(
                parts::check(format!("set-out-{i}"), label, chosen, th).on_press(
                    move |this: &mut Client| {
                        this.prefs.output_device = name.clone();
                        this.save_prefs();
                        this.send(Cmd::Devices {
                            input: this.prefs.input_device.clone(),
                            output: this.prefs.output_device.clone(),
                        });
                    },
                ),
            );
        }
        let mut page = col()
            .gap(S5)
            .child(parts::field(t("settings.voice.microphone"), inputs, th))
            .child(parts::field(t("native.device.output"), outputs, th))
            .child(parts::field(t("settings.voice.othersHearMe"), modes, th));
        if ptt {
            page = page.child(parts::field(
                t("settings.voice.ptt"),
                parts::btn("set-ptt-key", key_label, Kind::Plain, th)
                    .on_press(|this: &mut Client| {
                        if let Some(d) = settings(this) {
                            d.capturing = true;
                        }
                    })
                    // The button has the keys once it is pressed: the one
                    // it waits for is not to press it again.
                    .on_key(|this: &mut Client, e, tx| this.captured(e, tx)),
                th,
            ));
        }
        if !ptt && gate.mode == Mode::Voice {
            page = page.child(parts::field(t("native.gate.sensitivity"), sensitivity, th));
        }
        page.child(self.mic_test(cx))
            .child(self.global_keys(d, cx))
            .child(parts::section(t("settings.sound.title"), th))
            .child(
                parts::check_with(
                    "set-echo",
                    self.term(
                        "echo-term",
                        &t("settings.sound.echo"),
                        t("settings.sound.echoTip"),
                        FS_M,
                        cx,
                    )
                    .color(th.text_2)
                    .wrap(),
                    self.prefs.echo_cancellation,
                    th,
                )
                .on_press(|this: &mut Client| {
                    this.prefs.echo_cancellation = !this.prefs.echo_cancellation;
                    this.save_prefs();
                    this.send(Cmd::EchoCancellation(this.prefs.echo_cancellation));
                }),
            )
            .child(
                parts::check_with(
                    "set-clean",
                    self.term(
                        "noise-term",
                        &t("settings.sound.noise"),
                        t("settings.sound.noiseTip"),
                        FS_M,
                        cx,
                    )
                    .color(th.text_2)
                    .wrap(),
                    gate.clean,
                    th,
                )
                .on_press(|this: &mut Client| {
                    this.set_gate(schatter_gate::Settings {
                        clean: !this.gate.clean,
                        ..this.gate
                    });
                }),
            )
            .child(
                parts::check_with(
                    "set-gain",
                    self.term(
                        "gain-term",
                        &t("settings.sound.gain"),
                        t("settings.sound.gainTip"),
                        FS_M,
                        cx,
                    )
                    .color(th.text_2)
                    .wrap(),
                    gate.level,
                    th,
                )
                .on_press(|this: &mut Client| {
                    this.set_gate(schatter_gate::Settings {
                        level: !this.gate.level,
                        ..this.gate
                    });
                }),
            )
            .child(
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
            )
            .child(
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
            )
            .child(self.volume_row(
                "cue",
                t("settings.tones.volume"),
                self.prefs.cue_volume,
                |p, v| p.cue_volume = v,
                cx,
            ))
    }

    /// The microphone's level as the gate hears it, a test outside a call,
    /// and hearing oneself (`SettingsDialog.svelte`).
    fn mic_test(&self, _cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let in_call = self.voice.connected;
        let live = self.mic.filter(|_| self.mic_testing || in_call);
        // -70 dB is the left end, -10 dB the right, as on the web.
        let fill = live.map_or(0.0, |(db, _)| ((db + 70.0) / 60.0).clamp(0.0, 1.0));
        let open = live.is_some_and(|(_, o)| o);
        // It changes many times a second: where the level is, at once.
        let meter = el()
            .key("set-mic-meter")
            .h(8.0)
            .w_full()
            .radius(4.0)
            .fill(th.fill)
            .clip_rounded(4.0)
            .instant_changes()
            .child(
                el().h_full()
                    .w_frac(fill)
                    .fill(if open { th.accent } else { th.text_3 }),
            );
        let gated = !self.prefs.push_to_talk && self.gate.mode == schatter_gate::Mode::Voice;
        let hint = if live.is_some() && gated {
            t("native.mic.level")
        } else if live.is_some() {
            t("native.mic.levelOpen")
        } else {
            t("settings.voice.levelIdle")
        };
        let mut controls = row().flex_wrap().center_y().gap(S3);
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
                        this.send(Cmd::MicTest(true));
                    },
                ),
            );
        }
        let can_monitor = self.mic_testing || in_call;
        let monitor = parts::check(
            "set-mic-monitor",
            t("settings.voice.monitor"),
            self.monitoring,
            th,
        );
        controls = controls.child(if can_monitor {
            monitor.on_press(|this: &mut Client| {
                this.monitoring = !this.monitoring;
                this.send(Cmd::Monitor(this.monitoring));
            })
        } else {
            monitor.opacity(0.5).cursor(Cursor::Default)
        });
        col()
            .gap(S2)
            .child(meter)
            .child(parts::hint(hint, th))
            .child(controls)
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
            let taken = value.as_ref().is_some_and(|v| d.refused.contains(v));
            let mut line = row()
                .center_y()
                .gap(S2)
                .child(el().w(120.0).child(label))
                .child(
                    parts::btn(format!("set-gkey-{deafen}"), shown, Kind::Plain, th)
                        .on_press(move |this: &mut Client| {
                            if let Some(d) = settings(this) {
                                d.capturing_global = Some(deafen);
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
                    }),
                );
            }
            if taken {
                line = line.child(parts::error_text(t("settings.keys.taken"), th));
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

    /// A key pressed while the settings wait for one.
    pub(super) fn captured(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        let Some(d) = settings(self) else {
            return false;
        };
        if d.capturing {
            // A modifier alone is no key to hold: wait on.
            let Some(name) = key_name(&e.key) else {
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
            // A key needs Ctrl, Alt or Super, or is F1 to F24: wait on.
            return true;
        };
        d.capturing_global = None;
        if deafen {
            self.prefs.global_deafen = Some(name);
        } else {
            self.prefs.global_mute = Some(name);
        }
        self.save_prefs();
        self.take_keys();
        true
    }

    fn volume_row(
        &self,
        id: &'static str,
        label: String,
        value: f32,
        set: fn(&mut crate::store::Prefs, f32),
        _cx: &mut Cx<Client>,
    ) -> El {
        let th = &self.th;
        let mut seg = parts::seg(th);
        for step in [0.05f32, 0.2, 0.4, 0.6, 0.8, 1.0] {
            seg = seg.child(
                parts::seg_option(
                    format!("set-{id}-{step}"),
                    format!("{:.0} %", step * 100.0),
                    (value - step).abs() < 0.01,
                    th,
                )
                .on_press(move |this: &mut Client| {
                    set(&mut this.prefs, step);
                    this.save_prefs();
                    if id == "cue" {
                        this.cue(super::Cue::Join);
                    }
                }),
            );
        }
        parts::field(label, seg, th)
    }

    fn screen_tab(&self, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let p = &self.prefs;
        let choice = |id: &'static str,
                      options: Vec<(String, String)>,
                      chosen: String,
                      set: fn(&mut crate::store::Prefs, &str)| {
            let mut seg = parts::seg(th).flex_wrap();
            for (value, label) in options {
                let key = format!("set-{id}-{value}");
                let picked = chosen == value;
                seg = seg.child(parts::seg_option(key, label, picked, th).on_press(
                    move |this: &mut Client| {
                        set(&mut this.prefs, &value);
                        this.save_prefs();
                    },
                ));
            }
            seg
        };
        let hint = choice(
            "hint",
            vec![
                ("detail".into(), t("sidebar.share.detail")),
                ("motion".into(), t("sidebar.share.motion")),
            ],
            p.screen_hint.clone(),
            |p, v| p.screen_hint = v.into(),
        );
        let res = choice(
            "res",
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
            p.screen_res.clone(),
            |p, v| p.screen_res = v.into(),
        );
        let fps = choice(
            "fps",
            [15, 30, 60]
                .iter()
                .map(|f| (f.to_string(), format!("{f}")))
                .collect(),
            if p.screen_hint == "motion" {
                p.screen_game_fps
            } else {
                p.screen_fps
            }
            .to_string(),
            |p, v| {
                let n = v.parse().unwrap_or(30);
                if p.screen_hint == "motion" {
                    p.screen_game_fps = n
                } else {
                    p.screen_fps = n
                }
            },
        );
        let mbit = choice(
            "mbit",
            [0u32, 2, 4, 6, 8, 12, 16]
                .iter()
                .map(|m| {
                    (
                        m.to_string(),
                        // The unit once, in the label: seven choices fit
                        // on one line.
                        if *m == 0 {
                            t("settings.screen.auto")
                        } else {
                            m.to_string()
                        },
                    )
                })
                .collect(),
            p.screen_mbit.to_string(),
            |p, v| p.screen_mbit = v.parse().unwrap_or(0),
        );
        let targets = schatter_video::capture::targets();
        let mut targets_list = col().gap(S1);
        for target in targets.into_iter().take(32) {
            use schatter_video::capture::Target;
            let value = target.key();
            let label = match &target {
                Target::Screen => t("native.share.screen"),
                Target::Monitor {
                    n, width, height, ..
                } => tp(
                    "native.share.monitor",
                    &[
                        ("n", &n.to_string()),
                        ("size", &format!("{width} × {height}")),
                    ],
                ),
                Target::Window { title, .. } => title.clone(),
                Target::Portal => t("native.share.portal"),
            };
            let chosen = p.share_target == value;
            targets_list = targets_list.child(
                parts::check(format!("set-target-{value}"), cut(&label, 60), chosen, th).on_press(
                    move |this: &mut Client| {
                        this.prefs.share_target = value.clone();
                        this.save_prefs();
                    },
                ),
            );
        }
        col()
            .gap(S5)
            .child(parts::field(t("native.share.what"), targets_list, th))
            .child(parts::field(t("sidebar.share.question"), hint, th))
            .child(parts::field_with(
                self.term(
                    "res-term",
                    &t("settings.screen.res"),
                    t("settings.screen.resTip"),
                    FS_S,
                    cx,
                )
                .color(th.text_3),
                res,
            ))
            .child(parts::field_with(
                self.term(
                    "fps-term",
                    &t("settings.screen.fps"),
                    t("settings.screen.fpsTip"),
                    FS_S,
                    cx,
                )
                .color(th.text_3),
                fps,
            ))
            .child(parts::field_with(
                row()
                    .child(
                        self.term(
                            "bitrate-term",
                            &t("settings.screen.bitrate"),
                            t("settings.screen.bitrateTip"),
                            FS_S,
                            cx,
                        )
                        .color(th.text_3),
                    )
                    .child(parts::small(" (Mbit/s)", th.text_3)),
                mbit,
            ))
            .child(
                parts::check(
                    "set-pointer",
                    t("native.share.pointer"),
                    p.share_pointer,
                    th,
                )
                .on_press(|this: &mut Client| {
                    this.prefs.share_pointer = !this.prefs.share_pointer;
                    this.save_prefs();
                }),
            )
            .child(
                parts::check(
                    "set-share-sound",
                    t("native.share.sound"),
                    p.share_sound,
                    th,
                )
                .on_press(|this: &mut Client| {
                    this.prefs.share_sound = !this.prefs.share_sound;
                    this.save_prefs();
                }),
            )
    }

    fn messages_tab(&self, _cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let p = &self.prefs;
        let toggle =
            |id: &'static str, label: String, on: bool, flip: fn(&mut crate::store::Prefs)| {
                parts::check(id, label, on, th).on_press(move |this: &mut Client| {
                    flip(&mut this.prefs);
                    this.save_prefs();
                })
            };
        let heading = |key: &str| parts::words(t(key), th.text);
        // Sections as the web client has them, a heading over each; the
        // tray, which only this program has, with the notifications.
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
                    .child(toggle(
                        "set-preview",
                        t("settings.messages.preview"),
                        p.notify_preview,
                        |p| p.notify_preview = !p.notify_preview,
                    ))
                    .child(parts::hint(t("settings.messages.countHint"), th))
                    .child(toggle("set-tray", t("native.tray.keep"), p.tray, |p| {
                        p.tray = !p.tray
                    })),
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

    fn look_tab(&self, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let p = &self.prefs;
        let mut languages = parts::seg(th);
        for (id, name) in std::iter::once(("system", t("settings.language.system")))
            .chain(LOCALES.iter().map(|(id, n)| (*id, n.to_string())))
        {
            languages = languages.child(
                parts::seg_option(format!("set-lang-{id}"), name, p.language == id, th)
                    .on_press_tx(move |this: &mut Client, tx| {
                        this.prefs.language = id.into();
                        this.save_prefs();
                        this.apply_look(tx);
                        this.rebuild();
                    }),
            );
        }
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
            let mut picture = row().grow(1.0).h_full().fill(preview.surface);
            if rail {
                picture = picture
                    .child(el().w_frac(0.1).h_full().fill(preview.surface_rail))
                    .child(el().w_frac(0.24).h_full().fill(preview.surface_side));
            }
            picture.child(
                col()
                    .grow(1.0)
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
                .clip_rounded(RADIUS_S)
                .box_shadow(Shadow {
                    spread: 1.0,
                    color: th.ring,
                    ..Shadow::default()
                });
            // The system's choice: half of each.
            let picture = if id == "system" {
                picture
                    .child(look(&made("moss-dark"), false))
                    .child(look(&made("moss-light"), false))
            } else {
                picture.child(look(&made(id), true))
            };
            let mut frame = el().h(56.0).child(picture);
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
        let mut hues = row().flex_wrap().gap(S1);
        if own.is_some() {
            for step in 0..24 {
                let hue = step as f32 * 15.0;
                let chosen = own.is_some_and(|a| (a.hue - hue).abs() < 1.0);
                let mut dot = el()
                    .key(format!("set-hue-{step}"))
                    .size(22.0, 22.0)
                    .radius(11.0)
                    .fill(oklch(0.7, 0.1, hue).colour())
                    .cursor(Cursor::Pointer)
                    .on_press_tx(move |this: &mut Client, tx| {
                        let chroma = this.prefs.accent.map_or(0.1, |a| a.chroma);
                        this.prefs.accent = Some(Accent { hue, chroma });
                        this.save_prefs();
                        this.apply_look(tx);
                    });
                if chosen {
                    dot = dot.border(2.0, th.text);
                }
                hues = hues.child(dot);
            }
        }
        let mut strengths = parts::seg(th);
        if let Some(a) = own {
            for c in [0.03f32, 0.06, 0.09, 0.12, 0.15] {
                strengths = strengths.child(
                    parts::seg_option(
                        format!("set-chroma-{c}"),
                        format!("{:.0} %", c / MAX_CHROMA * 100.0),
                        (a.chroma - c).abs() < 0.005,
                        th,
                    )
                    .on_press_tx(move |this: &mut Client, tx| {
                        let hue = this.prefs.accent.map_or(130.0, |a| a.hue);
                        this.prefs.accent = Some(Accent { hue, chroma: c });
                        this.save_prefs();
                        this.apply_look(tx);
                    }),
                );
            }
        }
        let mut page = col()
            .gap(S5)
            .child(parts::field(t("settings.language.label"), languages, th))
            .child(parts::field(t("settings.look.theme"), themes, th))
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
                    this.prefs.accent = match this.prefs.accent {
                        Some(_) => None,
                        None => Some(Accent {
                            hue: 130.0,
                            chroma: 0.06,
                        }),
                    };
                    this.save_prefs();
                    this.apply_look(tx);
                }),
            );
        if own.is_some() {
            page = page
                .child(parts::field(t("settings.look.colour"), hues, th))
                .child(parts::field(t("settings.look.strength"), strengths, th));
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
    }

    fn about_tab(&self, _cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        col()
            .gap(S3)
            .child(text("Schatter").font(TEXT_L).color(th.text))
            .child(parts::hint(
                format!("schatter-native {}", env!("CARGO_PKG_VERSION")),
                th,
            ))
            .child(parts::hint(t("native.about.lead"), th))
    }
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
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > 32 << 20 {
        return Err(tp(
            "core.picture.tooLarge",
            &[("size", &(max_bytes / 1024).to_string())],
        ));
    }
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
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
        _ => "settings.theme.mossDark",
    }
}

#[cfg(test)]
mod tests {
    use super::key_name;
    use rune::Key;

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
