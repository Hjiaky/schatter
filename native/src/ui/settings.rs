//! The settings (`SettingsDialog.svelte`): profile, voice, screen,
//! messages, look, about. What is set here is this device's, kept in
//! `settings.json`; the name and the picture go to every server.

use gpui::{
    AnyElement, Context, Entity, Focusable, IntoElement, SharedString, Window, div, prelude::*, px,
    relative,
};
use schatter_input::{InputEvent, TextInput};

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
    pub name: Entity<TextInput>,
    /// Waiting for the key to use for push to talk.
    pub capturing: bool,
    /// Waiting for a key that works in other programs: for mute (false)
    /// or deafen (true).
    pub capturing_global: Option<bool>,
    /// The keys the desktop did not give.
    pub refused: Vec<String>,
}

impl SettingsDialog {
    pub fn new(client: &mut Client, window: &mut Window, cx: &mut Context<Client>) -> Self {
        let name = cx.new(|cx| TextInput::new(cx, t("common.name")).with_max_len(32));
        let current = client.my_name.clone();
        name.update(cx, |f, cx| f.set_text(&current, cx));
        cx.subscribe_in(&name, window, |this, _, e: &InputEvent, _, cx| {
            if let InputEvent::Submit(text) = e {
                this.rename(text.clone(), cx);
            }
            // Save shows once the name differs.
            cx.notify();
        })
        .detach();
        Self {
            tab: Tab::Profile,
            name,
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

impl Client {
    fn rename(&mut self, name: String, cx: &mut Context<Self>) {
        let name = name.trim().to_owned();
        if name.is_empty() {
            return;
        }
        self.my_name = name.clone();
        self.send(Cmd::SetName(name));
        self.say_notice(t("common.done"));
        cx.notify();
    }

    /// Asks for a picture, makes it fit (a square for a person, the
    /// shape it has for a server), and sends it.
    pub(super) fn choose_picture(&mut self, whose: PictureFor, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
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
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let square = matches!(whose, PictureFor::Me);
            let made = cx
                .background_executor()
                .spawn(async move { prepare_picture(&path, square, limit.0, limit.1) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match made {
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
                cx.notify();
            });
        })
        .detach();
    }

    /// Writes the identity to a file the web client can import.
    fn export_identity(&mut self, cx: &mut Context<Self>) {
        let Ok(identity) = self.store.identity("") else {
            return;
        };
        let name = format!("schatter-identity-{}.json", &identity.id()[..8]);
        let dir = std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let picked = cx.prompt_for_new_path(&dir, Some(&name));
        let text = identity.export();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = picked.await else {
                return;
            };
            let written = crate::store::write_private(&path, text.as_bytes());
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = written {
                    this.say_notice(e);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Takes an identity from a file (the web client's), and is that
    /// person from now on, on every server.
    fn import_identity(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        let name = self.my_name.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let read = std::fs::metadata(&path)
                .ok()
                .filter(|m| m.len() <= 64 * 1024)
                .and_then(|_| std::fs::read_to_string(&path).ok());
            let _ = this.update(cx, |this, cx| {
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
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn settings_view(
        &mut self,
        d: &SettingsDialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // `.seg.nav`: the pages on one piece of ground, the open one on the
        // surface.
        let mut tabs = parts::seg(cx).flex_col().w(px(168.)).flex_none();
        for (tab, key) in [
            (Tab::Profile, "settings.tab.profile"),
            (Tab::Voice, "settings.tab.voice"),
            (Tab::Screen, "settings.tab.screen"),
            (Tab::Messages, "settings.tab.messages"),
            (Tab::Look, "settings.tab.look"),
            (Tab::About, "settings.tab.about"),
        ] {
            tabs = tabs.child(
                parts::seg_option(
                    SharedString::from(format!("stab-{key}")),
                    t(key),
                    d.tab == tab,
                    cx,
                )
                .flex_none()
                .flex_basis(gpui::Length::Auto)
                .justify_start()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(Dialog::Settings(d)) = &mut this.dialog {
                        d.tab = tab;
                    }
                    this.term_hover = None;
                    // The test is seen on the voice page only.
                    if tab != Tab::Voice && this.mic_testing {
                        this.end_mic_test();
                    }
                    cx.notify();
                })),
            );
        }
        let page = match d.tab {
            Tab::Profile => self.profile_tab(d, window, cx),
            Tab::Voice => self.voice_tab(d, cx),
            Tab::Screen => self.screen_tab(cx),
            Tab::Messages => self.messages_tab(cx),
            Tab::Look => self.look_tab(window, cx),
            Tab::About => self.about_tab(cx),
        };
        div()
            .flex()
            .flex_col()
            .gap(S4)
            .child(self.title(t("settings.title"), cx))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(S5)
                    .h(px(600.))
                    .child(tabs)
                    .child(
                        div()
                            .id("settings-page")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .gap(S5)
                            .overflow_y_scroll()
                            .child(page),
                    ),
            )
            .into_any_element()
    }

    fn profile_tab(
        &mut self,
        d: &SettingsDialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let field = d.name.clone();
        let focused = field.read(cx).focus_handle(cx).is_focused(window);
        let id = self.me.clone();
        let th = theme(cx).clone();
        // `shortId`, as the web client writes a key: its first eight
        // signs in two fours.
        let short = format!(
            "{}·{}",
            id.chars().take(4).collect::<String>(),
            id.chars().skip(4).take(4).collect::<String>()
        );
        let copy = id.clone();
        // Save is offered once the name differs from the one in use.
        let typed = field.read(cx).text();
        let changed = !typed.trim().is_empty() && typed.trim() != self.my_name;
        let name = cut(&self.my_name, 32);
        let picture = self.active.clone().and_then(|key| self.face(&key, &id));
        let has_picture = picture.is_some();
        let section = || div().flex().flex_col().gap(S3);
        div()
            .flex()
            .flex_col()
            .gap(S5)
            .child(
                section()
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .gap(S2)
                            .child(div().flex_1().min_w_0().child(parts::field(
                                t("common.name"),
                                parts::input_box(focused, cx).child(field.clone()),
                                cx,
                            )))
                            .when(changed, |d| {
                                d.child(
                                    parts::btn("rename", t("common.save"), Kind::Primary, cx)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let name = field.read(cx).text();
                                            this.rename(name, cx);
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(S2)
                            .child(parts::avatar(
                                parts::Face {
                                    user: &id,
                                    name: &name,
                                    picture,
                                    size: px(56.),
                                    online: true,
                                    speaking: false,
                                },
                                cx,
                            ))
                            .child(
                                parts::btn(
                                    "pic-choose",
                                    t("settings.picture.choose"),
                                    Kind::Plain,
                                    cx,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| this.choose_picture(PictureFor::Me, cx),
                                )),
                            )
                            .when(has_picture, |d| {
                                d.child(
                                    parts::btn("pic-remove", t("common.remove"), Kind::Quiet, cx)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.send(Cmd::SetAvatar(None));
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                    .child(parts::hint(t("settings.picture.hint"), cx)),
            )
            .child(
                section()
                    .child(
                        div()
                            .text_color(th.text)
                            .child(t("settings.identity.title")),
                    )
                    .child(div().text_size(FS_S).text_color(th.text_3).child(self.term(
                        "key-term",
                        &t("settings.identity.about"),
                        t("settings.identity.keyTip"),
                        FS_S,
                        cx,
                    )))
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .gap(S2)
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .text_color(th.text_2)
                                    .child(div().text_size(FS_S).text_color(th.text_3).child(
                                        self.term(
                                            "pubkey-term",
                                            &t("settings.identity.pubKey"),
                                            t("settings.identity.pubKeyTip"),
                                            FS_S,
                                            cx,
                                        ),
                                    ))
                                    .child(
                                        div()
                                            .font_family(th.mono.clone())
                                            .text_size(FS_S)
                                            .child(SharedString::from(short)),
                                    ),
                            )
                            .child(
                                parts::btn("id-copy", t("common.copy"), Kind::Quiet, cx).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                            copy.clone(),
                                        ));
                                        this.say_notice(t("common.copied"));
                                        cx.notify();
                                    }),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(S2)
                            .child(
                                parts::btn(
                                    "id-export",
                                    t("settings.identity.export"),
                                    Kind::Plain,
                                    cx,
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.export_identity(cx))),
                            )
                            .child(
                                parts::btn(
                                    "id-import",
                                    t("settings.identity.import"),
                                    Kind::Plain,
                                    cx,
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.import_identity(cx))),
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
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn voice_tab(&mut self, d: &SettingsDialog, cx: &mut Context<Self>) -> AnyElement {
        use schatter_gate::{MAX_SENSITIVITY, Mode};
        let gate = self.gate;
        let ptt = self.prefs.push_to_talk;
        let mut modes = parts::seg(cx);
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
                parts::seg_option(
                    SharedString::from(format!("mode-{which}")),
                    label,
                    chosen,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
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
                    cx.notify();
                })),
            );
        }
        let mut sensitivity = parts::seg(cx);
        for n in 0..=MAX_SENSITIVITY {
            sensitivity = sensitivity.child(
                parts::seg_option(
                    SharedString::from(format!("sens-{n}")),
                    n.to_string(),
                    gate.sensitivity == n,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_gate(schatter_gate::Settings {
                        sensitivity: n,
                        ..this.gate
                    });
                    cx.notify();
                })),
            );
        }
        let key_label = if d.capturing {
            t("settings.pressKey")
        } else {
            self.prefs.ptt_key.clone()
        };
        let devices = schatter_audio::names();
        let mut inputs = div().flex().flex_col().gap(S1);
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
                parts::check(SharedString::from(format!("in-{i}")), label, chosen, cx).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.prefs.input_device = name.clone();
                        this.save_prefs();
                        this.send(Cmd::Devices {
                            input: this.prefs.input_device.clone(),
                            output: this.prefs.output_device.clone(),
                        });
                        cx.notify();
                    }),
                ),
            );
        }
        let mut outputs = div().flex().flex_col().gap(S1);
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
                parts::check(SharedString::from(format!("out-{i}")), label, chosen, cx).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.prefs.output_device = name.clone();
                        this.save_prefs();
                        this.send(Cmd::Devices {
                            input: this.prefs.input_device.clone(),
                            output: this.prefs.output_device.clone(),
                        });
                        cx.notify();
                    }),
                ),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(S5)
            .child(parts::field(t("settings.voice.microphone"), inputs, cx))
            .child(parts::field(t("native.device.output"), outputs, cx))
            .child(parts::field(t("settings.voice.othersHearMe"), modes, cx))
            .when(ptt, |d| {
                d.child(parts::field(
                    t("settings.voice.ptt"),
                    parts::btn("ptt-key", key_label, Kind::Plain, cx).on_click(cx.listener(
                        |this, _, _, cx| {
                            if let Some(Dialog::Settings(d)) = &mut this.dialog {
                                d.capturing = true;
                            }
                            cx.notify();
                        },
                    )),
                    cx,
                ))
            })
            .when(!ptt && gate.mode == Mode::Voice, |d| {
                d.child(parts::field(t("native.gate.sensitivity"), sensitivity, cx))
            })
            .child(self.mic_test(cx))
            .child(self.global_keys(d, cx))
            .child(parts::section(t("settings.sound.title"), cx))
            .child(
                parts::check_with(
                    "echo",
                    self.term(
                        "echo-term",
                        &t("settings.sound.echo"),
                        t("settings.sound.echoTip"),
                        FS_M,
                        cx,
                    ),
                    self.prefs.echo_cancellation,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.prefs.echo_cancellation = !this.prefs.echo_cancellation;
                    this.save_prefs();
                    this.send(Cmd::EchoCancellation(this.prefs.echo_cancellation));
                    cx.notify();
                })),
            )
            .child(
                parts::check_with(
                    "clean",
                    self.term(
                        "noise-term",
                        &t("settings.sound.noise"),
                        t("settings.sound.noiseTip"),
                        FS_M,
                        cx,
                    ),
                    gate.clean,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_gate(schatter_gate::Settings {
                        clean: !this.gate.clean,
                        ..this.gate
                    });
                    cx.notify();
                })),
            )
            .child(
                parts::check_with(
                    "gain",
                    self.term(
                        "gain-term",
                        &t("settings.sound.gain"),
                        t("settings.sound.gainTip"),
                        FS_M,
                        cx,
                    ),
                    gate.level,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_gate(schatter_gate::Settings {
                        level: !this.gate.level,
                        ..this.gate
                    });
                    cx.notify();
                })),
            )
            .child(
                parts::check(
                    "join-muted",
                    t("settings.voice.joinMuted"),
                    self.prefs.join_muted,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.prefs.join_muted = !this.prefs.join_muted;
                    this.save_prefs();
                    cx.notify();
                })),
            )
            .child(
                parts::check("sounds", t("settings.tones.toggle"), self.prefs.sounds, cx).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.prefs.sounds = !this.prefs.sounds;
                        this.save_prefs();
                        cx.notify();
                    }),
                ),
            )
            .child(self.volume_row(
                "cue",
                t("settings.tones.volume"),
                self.prefs.cue_volume,
                |p, v| p.cue_volume = v,
                cx,
            ))
            .into_any_element()
    }

    /// The microphone's level as the gate hears it, a test outside a call,
    /// and hearing oneself (`SettingsDialog.svelte`).
    fn mic_test(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let th = theme(cx).clone();
        let in_call = self.voice.connected;
        let live = self.mic.filter(|_| self.mic_testing || in_call);
        // -70 dB is the left end, -10 dB the right, as on the web.
        let fill = live.map_or(0.0, |(db, _)| ((db + 70.0) / 60.0).clamp(0.0, 1.0));
        let open = live.is_some_and(|(_, o)| o);
        let meter = div()
            .id("mic-meter")
            .h(px(8.))
            .w_full()
            .rounded(px(4.))
            .bg(th.fill)
            .overflow_hidden()
            .child(div().h_full().w(gpui::relative(fill)).bg(if open {
                th.accent
            } else {
                th.text_3
            }));
        let gated = !self.prefs.push_to_talk && self.gate.mode == schatter_gate::Mode::Voice;
        let hint = if live.is_some() && gated {
            t("native.mic.level")
        } else if live.is_some() {
            t("native.mic.levelOpen")
        } else {
            t("settings.voice.levelIdle")
        };
        let mut row = div().flex().flex_wrap().items_center().gap(S3);
        if self.mic_testing {
            row = row.child(
                parts::btn("mic-test", t("settings.voice.stopTest"), Kind::Plain, cx).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.end_mic_test();
                        cx.notify();
                    }),
                ),
            );
        } else if !in_call {
            row = row.child(
                parts::btn("mic-test", t("settings.voice.test"), Kind::Plain, cx).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.mic_testing = true;
                        this.send(Cmd::MicTest(true));
                        cx.notify();
                    }),
                ),
            );
        }
        let can_monitor = self.mic_testing || in_call;
        row = row.child(
            parts::check(
                "mic-monitor",
                t("settings.voice.monitor"),
                self.monitoring,
                cx,
            )
            .when(!can_monitor, |c| c.opacity(0.5).cursor_default())
            .when(can_monitor, |c| {
                c.on_click(cx.listener(|this, _, _, cx| {
                    this.monitoring = !this.monitoring;
                    this.send(Cmd::Monitor(this.monitoring));
                    cx.notify();
                }))
            }),
        );
        div()
            .flex()
            .flex_col()
            .gap(S2)
            .child(meter)
            .child(parts::hint(hint, cx))
            .child(row)
    }

    /// Keys that work while another program has the focus: mute, deafen.
    fn global_keys(
        &mut self,
        d: &SettingsDialog,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let mut row = div().flex().flex_col().gap(S2);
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
                label.into_any_element()
            };
            let waiting = d.capturing_global == Some(deafen);
            let shown = if waiting {
                t("settings.pressKey")
            } else {
                value.clone().unwrap_or_else(|| t("settings.keys.none"))
            };
            let taken = value.as_ref().is_some_and(|v| d.refused.contains(v));
            row = row.child(
                div()
                    .flex()
                    .items_center()
                    .gap(S2)
                    .child(div().w(px(120.)).child(label))
                    .child(
                        parts::btn(
                            SharedString::from(format!("gkey-{deafen}")),
                            shown,
                            Kind::Plain,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(Dialog::Settings(d)) = &mut this.dialog {
                                d.capturing_global = Some(deafen);
                            }
                            cx.notify();
                        })),
                    )
                    .when(value.is_some(), |r| {
                        r.child(
                            parts::btn(
                                SharedString::from(format!("gkey-none-{deafen}")),
                                t("settings.keys.none"),
                                Kind::Quiet,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if deafen {
                                        this.prefs.global_deafen = None;
                                    } else {
                                        this.prefs.global_mute = None;
                                    }
                                    this.save_prefs();
                                    this.take_keys();
                                    cx.notify();
                                },
                            )),
                        )
                    })
                    .when(taken, |r| {
                        r.child(parts::error_text(t("settings.keys.taken"), cx))
                    }),
            );
        }
        parts::field(t("settings.keys.title"), row, cx).child(
            div()
                .text_size(FS_S)
                .text_color(theme(cx).text_3)
                .child(self.term(
                    "super-term",
                    &t("settings.keys.rules"),
                    t("settings.keys.superTip"),
                    FS_S,
                    cx,
                )),
        )
    }

    /// A key pressed while the settings wait for one.
    pub(super) fn captured(&mut self, keystroke: &gpui::Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(Dialog::Settings(d)) = &mut self.dialog else {
            return false;
        };
        if d.capturing {
            d.capturing = false;
            if keystroke.key != "escape" {
                self.prefs.ptt_key = keystroke.key.clone();
                self.save_prefs();
            }
            cx.notify();
            return true;
        }
        let Some(deafen) = d.capturing_global else {
            return false;
        };
        if keystroke.key == "escape" {
            d.capturing_global = None;
            cx.notify();
            return true;
        }
        let Some(name) = crate::desktop::global_name(keystroke) else {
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
        cx.notify();
        true
    }

    fn volume_row(
        &self,
        id: &'static str,
        label: String,
        value: f32,
        set: fn(&mut crate::store::Prefs, f32),
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let mut seg = parts::seg(cx);
        for step in [0.05f32, 0.2, 0.4, 0.6, 0.8, 1.0] {
            seg = seg.child(
                parts::seg_option(
                    SharedString::from(format!("{id}-{step}")),
                    format!("{:.0} %", step * 100.0),
                    (value - step).abs() < 0.01,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    set(&mut this.prefs, step);
                    this.save_prefs();
                    if id == "cue" {
                        this.cue(super::Cue::Join);
                    }
                    cx.notify();
                })),
            );
        }
        parts::field(label, seg, cx)
    }

    fn screen_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.prefs.clone();
        let choice = |id: &'static str,
                      options: Vec<(String, String)>,
                      chosen: String,
                      set: fn(&mut crate::store::Prefs, &str),
                      cx: &mut Context<Self>| {
            let mut seg = parts::seg(cx).flex_wrap();
            for (value, label) in options {
                let v = value.clone();
                seg = seg.child(
                    parts::seg_option(
                        SharedString::from(format!("{id}-{value}")),
                        label,
                        chosen == value,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        set(&mut this.prefs, &v);
                        this.save_prefs();
                        cx.notify();
                    })),
                );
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
            cx,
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
            cx,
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
            cx,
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
            cx,
        );
        let targets = schatter_video::capture::targets();
        let mut targets_list = div().flex().flex_col().gap(S1);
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
                parts::check(
                    SharedString::from(format!("target-{value}")),
                    cut(&label, 60),
                    chosen,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.prefs.share_target = value.clone();
                    this.save_prefs();
                    cx.notify();
                })),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(S5)
            .child(parts::field(t("native.share.what"), targets_list, cx))
            .child(parts::field(t("sidebar.share.question"), hint, cx))
            .child(parts::field_with(
                self.term(
                    "res-term",
                    &t("settings.screen.res"),
                    t("settings.screen.resTip"),
                    FS_S,
                    cx,
                ),
                res,
                cx,
            ))
            .child(parts::field_with(
                self.term(
                    "fps-term",
                    &t("settings.screen.fps"),
                    t("settings.screen.fpsTip"),
                    FS_S,
                    cx,
                ),
                fps,
                cx,
            ))
            .child(parts::field_with(
                div()
                    .flex()
                    .child(self.term(
                        "bitrate-term",
                        &t("settings.screen.bitrate"),
                        t("settings.screen.bitrateTip"),
                        FS_S,
                        cx,
                    ))
                    .child(" (Mbit/s)"),
                mbit,
                cx,
            ))
            .child(
                parts::check("pointer", t("native.share.pointer"), p.share_pointer, cx).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.prefs.share_pointer = !this.prefs.share_pointer;
                        this.save_prefs();
                        cx.notify();
                    }),
                ),
            )
            .child(
                parts::check("share-sound", t("native.share.sound"), p.share_sound, cx).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.prefs.share_sound = !this.prefs.share_sound;
                        this.save_prefs();
                        cx.notify();
                    }),
                ),
            )
            .into_any_element()
    }

    fn messages_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.prefs.clone();
        let toggle = |id: &'static str,
                      label: String,
                      on: bool,
                      flip: fn(&mut crate::store::Prefs),
                      cx: &mut Context<Self>| {
            parts::check(id, label, on, cx).on_click(cx.listener(move |this, _, _, cx| {
                flip(&mut this.prefs);
                this.save_prefs();
                cx.notify();
            }))
        };
        let text = theme(cx).text;
        let heading = |key: &str| div().text_color(text).child(t(key));
        // Sections as the web client has them, a heading over each; the
        // tray, which only this program has, with the notifications.
        div()
            .flex()
            .flex_col()
            .gap(S5)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(S3)
                    .child(heading("settings.messages.notifications"))
                    .child(toggle(
                        "notifications",
                        t("settings.messages.notify"),
                        p.notifications,
                        |p| p.notifications = !p.notifications,
                        cx,
                    ))
                    .child(toggle(
                        "preview",
                        t("settings.messages.preview"),
                        p.notify_preview,
                        |p| p.notify_preview = !p.notify_preview,
                        cx,
                    ))
                    .child(parts::hint(t("settings.messages.countHint"), cx))
                    .child(toggle(
                        "tray",
                        t("native.tray.keep"),
                        p.tray,
                        |p| p.tray = !p.tray,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(S3)
                    .child(heading("settings.messages.photos"))
                    .child(toggle(
                        "strip",
                        t("settings.messages.location"),
                        p.strip_location,
                        |p| p.strip_location = !p.strip_location,
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn look_tab(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let p = self.prefs.clone();
        let mut languages = parts::seg(cx);
        for (id, name) in std::iter::once(("system", t("settings.language.system")))
            .chain(LOCALES.iter().map(|(id, n)| (*id, n.to_string())))
        {
            languages = languages.child(
                parts::seg_option(
                    SharedString::from(format!("lang-{id}")),
                    name,
                    p.language == id,
                    cx,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.prefs.language = id.into();
                    this.save_prefs();
                    this.apply_look(window, cx);
                    this.rebuild();
                })),
            );
        }
        // `.themes`: three to a row, each a small picture of the theme in
        // its own colours with its name below; the chosen one ringed.
        let mut themes = div().flex().flex_wrap().gap(S3);
        let made = |id: &str| {
            Theme::new(
                &Look {
                    theme: id.into(),
                    accent: None,
                },
                _window.appearance(),
                &(th.font.clone(), th.mono.clone()),
            )
        };
        let look = |preview: &Theme, rail: bool| {
            div()
                .flex_1()
                .h_full()
                .flex()
                .bg(preview.surface)
                .when(rail, |d| {
                    d.child(div().w(relative(0.1)).h_full().bg(preview.surface_rail))
                        .child(div().w(relative(0.24)).h_full().bg(preview.surface_side))
                })
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .justify_end()
                        .gap(S1)
                        .p(S2)
                        .child(
                            div()
                                .w(relative(0.7))
                                .h(px(4.))
                                .rounded_full()
                                .bg(preview.text_2),
                        )
                        .child(
                            div()
                                .w(relative(0.4))
                                .h(px(8.))
                                .rounded_full()
                                .bg(preview.accent),
                        ),
                )
        };
        for (id, name) in std::iter::once(("system", t("settings.look.system")))
            .chain(THEMES.iter().map(|(id, _)| (*id, t(theme_key(id)))))
        {
            let chosen = p.theme == id;
            // The system's choice: half of each.
            let picture = if id == "system" {
                div()
                    .size_full()
                    .flex()
                    .child(look(&made("moss-dark"), false))
                    .child(look(&made("moss-light"), false))
            } else {
                div().size_full().flex().child(look(&made(id), true))
            };
            themes = themes.child(
                div()
                    .id(SharedString::from(format!("theme-{id}")))
                    .w(px(152.))
                    .flex()
                    .flex_col()
                    .gap(S1)
                    .cursor_pointer()
                    .child(
                        div()
                            .relative()
                            .h(px(56.))
                            .child(
                                div()
                                    .size_full()
                                    .rounded(RADIUS_S)
                                    .overflow_hidden()
                                    .shadow(vec![gpui::BoxShadow {
                                        color: th.ring,
                                        offset: gpui::point(px(0.), px(0.)),
                                        blur_radius: px(0.),
                                        spread_radius: px(1.),
                                    }])
                                    .child(picture),
                            )
                            .when(chosen, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top(px(-4.))
                                        .left(px(-4.))
                                        .right(px(-4.))
                                        .bottom(px(-4.))
                                        .rounded(RADIUS_S + px(4.))
                                        .border_2()
                                        .border_color(th.text_2),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(FS_S)
                            .text_color(if chosen { th.text } else { th.text_2 })
                            .text_center()
                            .child(SharedString::from(name)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.prefs.theme = id.into();
                        this.save_prefs();
                        this.apply_look(window, cx);
                    })),
            );
        }
        let own = p.accent;
        let mut hues = div().flex().flex_wrap().gap(S1);
        if own.is_some() {
            for step in 0..24 {
                let hue = step as f32 * 15.0;
                let colour: gpui::Hsla = oklch(0.7, 0.1, hue).into();
                let chosen = own.is_some_and(|a| (a.hue - hue).abs() < 1.0);
                hues = hues.child(
                    div()
                        .id(SharedString::from(format!("hue-{step}")))
                        .size(px(22.))
                        .rounded_full()
                        .bg(colour)
                        .cursor_pointer()
                        .when(chosen, |d| d.border_2().border_color(th.text))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let chroma = this.prefs.accent.map_or(0.1, |a| a.chroma);
                            this.prefs.accent = Some(Accent { hue, chroma });
                            this.save_prefs();
                            this.apply_look(window, cx);
                        })),
                );
            }
        }
        let mut strengths = parts::seg(cx);
        if let Some(a) = own {
            for c in [0.03f32, 0.06, 0.09, 0.12, 0.15] {
                strengths = strengths.child(
                    parts::seg_option(
                        SharedString::from(format!("chroma-{c}")),
                        format!("{:.0} %", c / MAX_CHROMA * 100.0),
                        (a.chroma - c).abs() < 0.005,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let hue = this.prefs.accent.map_or(130.0, |a| a.hue);
                        this.prefs.accent = Some(Accent { hue, chroma: c });
                        this.save_prefs();
                        this.apply_look(window, cx);
                    })),
                );
            }
        }
        div()
            .flex()
            .flex_col()
            .gap(S5)
            .child(parts::field(t("settings.language.label"), languages, cx))
            .child(parts::field(t("settings.look.theme"), themes, cx))
            .child(
                parts::check_with(
                    "own-accent",
                    self.term(
                        "accent-term",
                        &t("settings.look.accent"),
                        t("settings.look.accentTip"),
                        FS_M,
                        cx,
                    ),
                    own.is_some(),
                    cx,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.prefs.accent = match this.prefs.accent {
                        Some(_) => None,
                        None => Some(Accent {
                            hue: 130.0,
                            chroma: 0.06,
                        }),
                    };
                    this.save_prefs();
                    this.apply_look(window, cx);
                })),
            )
            .when(own.is_some(), |d| {
                d.child(parts::field(t("settings.look.colour"), hues, cx))
                    .child(parts::field(t("settings.look.strength"), strengths, cx))
            })
            .child(
                parts::check("faces", t("settings.look.faces"), p.faces, cx).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.prefs.faces = !this.prefs.faces;
                        this.save_prefs();
                        this.restyle(window, cx);
                    },
                )),
            )
            .into_any_element()
    }

    fn about_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(S3)
            .child(div().text_size(FS_L).child("Schatter"))
            .child(parts::hint(
                format!("schatter-native {}", env!("CARGO_PKG_VERSION")),
                cx,
            ))
            .child(parts::hint(t("native.about.lead"), cx))
            .into_any_element()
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
