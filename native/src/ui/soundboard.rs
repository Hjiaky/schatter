//! The soundboard (`Soundboard.svelte`): sounds one keeps on this device
//! and the server's, played into the call. Pads in the colour someone
//! chose; how loud; a way to add, change and take away.

use gpui::{AnyElement, Context, IntoElement, SharedString, div, prelude::*, px};
use schatter_core::wire::{Request, Role};

use super::i18n::{t, tp};
use super::parts::{self, Kind, tip};
use super::theme::*;
use super::{Client, cut};
use crate::net::{Cmd, SoundFrom};

use gpui::{Entity, Focusable, Window};
use schatter_input::{InputEvent, TextInput};

/// A sound being changed: one's own, or the server's (by id).
#[derive(Clone, PartialEq, Eq)]
pub enum Pad {
    Own(String),
    Server(String),
}

/// The colours a new sound takes in turn, as the web client's.
pub const COLOURS: [&str; 8] = [
    "#b4553d", "#c08a2e", "#5f7a3a", "#3f7d74", "#44689c", "#7a5a9c", "#a14a78", "#6b6257",
];

impl Client {
    /// How many sounds of one's own the role keeps on the server the call
    /// is on.
    fn own_slots(&self) -> usize {
        let Some(s) = self.voice.server.as_deref().and_then(|k| self.server(k)) else {
            return 0;
        };
        let slots = s.soundboard.slots;
        match s.role() {
            Role::Owner | Role::Admin => slots.admin,
            Role::Mod => slots.moderator,
            Role::Member => slots.member,
        }
        .min(64) as usize
    }

    pub(super) fn soundboard(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.board_open {
            return None;
        }
        let th = theme(cx).clone();
        let server = self.voice.server.clone()?;
        let s = self.server(&server)?;
        if !s.has("sound") {
            return None;
        }
        let admin = s.role() >= Role::Admin;
        let max_server = s
            .state
            .as_ref()
            .map_or(256 * 1024, |st| st.server.limits.avatar);
        let server_sounds: Vec<_> = s.soundboard.sounds.iter().take(64).cloned().collect();
        let own = self.store.own_sounds();
        let slots = self.own_slots();
        let edit = self.board_edit;
        let volume = self.prefs.sound_volume;

        let pad = |id: String, name: &str, colour: Option<&str>, usable: bool| {
            // Without a colour of its own: the last of the colours, as on
            // the web.
            let colour = colour
                .and_then(chosen)
                .or_else(|| chosen(COLOURS[COLOURS.len() - 1]))
                .unwrap_or(th.fill_hover);
            div()
                .id(SharedString::from(id))
                .h(px(36.))
                .min_w(px(72.))
                .px(S3)
                .flex()
                .items_center()
                .justify_center()
                .rounded(RADIUS_S)
                .bg(colour)
                .text_color(th.on_media)
                .text_size(FS_S)
                .overflow_hidden()
                .whitespace_nowrap()
                .cursor_pointer()
                .when(!usable, |d| d.opacity(0.4))
                .child(SharedString::from(cut(name, 20)))
                .tooltip(tip(cut(name, 32)))
        };

        let mut volumes = div().flex().items_center().gap(S2);
        for (label, delta) in [("−", -0.1f32), ("+", 0.1)] {
            volumes = volumes.child(
                parts::small_btn(
                    SharedString::from(format!("sv{label}")),
                    label,
                    Kind::Plain,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let v = (this.prefs.sound_volume + delta).clamp(0.1, 1.0);
                    this.prefs.sound_volume = (v * 10.0).round() / 10.0;
                    this.save_prefs();
                    cx.notify();
                })),
            );
            if delta < 0.0 {
                volumes = volumes.child(
                    div()
                        .min_w(px(48.))
                        .flex()
                        .justify_center()
                        .child(format!("{:.0} %", volume * 100.0)),
                );
            }
        }

        // One's own: kept here, as many played as the role has places.
        let mut mine = div().flex().flex_wrap().gap(S1);
        for (i, sound) in own.iter().enumerate() {
            let usable = i < slots;
            let (sound, s2) = (sound.clone(), sound.clone());
            let mut p = pad(
                format!("own-{}", sound.id),
                &sound.name,
                Some(&sound.color),
                usable,
            );
            let open = self
                .board_pad
                .as_ref()
                .is_some_and(|(p, _)| *p == Pad::Own(s2.id.clone()));
            p = if edit {
                p.when(open, |p| p.border_2().border_color(th.text))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_pad(Pad::Own(s2.id.clone()), &s2.name, window, cx)
                    }))
            } else {
                let path = self.store.own_sound_path(&sound);
                p.on_click(cx.listener(move |this, _, _, cx| {
                    if usable {
                        this.send(Cmd::PlaySound {
                            sound: SoundFrom::Own(path.clone()),
                            volume: this.prefs.sound_volume,
                        });
                    }
                    cx.notify();
                }))
            };
            mine = mine.child(p);
        }
        let mut theirs = div().flex().flex_wrap().gap(S1);
        if server_sounds.is_empty() {
            theirs = theirs.child(parts::hint(t("people.sound.noneForRole"), cx));
        }
        for sound in &server_sounds {
            let (k, id, file, name) = (
                server.clone(),
                sound.id.clone(),
                sound.file.clone(),
                sound.name.clone(),
            );
            let open = self
                .board_pad
                .as_ref()
                .is_some_and(|(p, _)| *p == Pad::Server(id.clone()));
            let p = pad(
                format!("srv-{}", sound.id),
                &sound.name,
                sound.color.as_deref(),
                true,
            );
            theirs = theirs.child(if edit && admin {
                p.when(open, |p| p.border_2().border_color(th.text))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_pad(Pad::Server(id.clone()), &name, window, cx)
                    }))
            } else {
                p.on_click(cx.listener(move |this, _, _, cx| {
                    this.send(Cmd::PlaySound {
                        sound: SoundFrom::Server {
                            server: k.clone(),
                            file: file.clone(),
                        },
                        volume: this.prefs.sound_volume,
                    });
                    cx.notify();
                }))
            });
        }
        let (own_editor, server_editor) = match self.board_pad.clone() {
            Some((Pad::Own(id), field)) if edit => {
                let colour = own.iter().find(|s| s.id == id).map(|s| s.color.clone());
                (
                    colour.map(|c| self.pad_editor(Pad::Own(id), &field, Some(c), None, cx)),
                    None,
                )
            }
            Some((Pad::Server(id), field)) if edit && admin => {
                let sound = server_sounds.iter().find(|s| s.id == id);
                (
                    None,
                    sound.map(|s| {
                        self.pad_editor(
                            Pad::Server(id.clone()),
                            &field,
                            s.color.clone(),
                            Some(s.role),
                            cx,
                        )
                    }),
                )
            }
            _ => (None, None),
        };
        let k = server.clone();
        Some(
            parts::float(true, cx)
                .id("soundboard")
                .occlude()
                .mx(S2)
                .mb(S2)
                .p(S3)
                .flex()
                .flex_col()
                .gap(S3)
                .max_h(px(720.))
                .overflow_y_scroll()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(S2)
                        .child(
                            div()
                                .flex_1()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .child(t("people.soundboard")),
                        )
                        .child(
                            parts::small_btn(
                                "board-edit",
                                if edit {
                                    t("common.done")
                                } else {
                                    t("common.edit")
                                },
                                Kind::Quiet,
                                cx,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.board_edit = !this.board_edit;
                                this.board_pad = None;
                                cx.notify();
                            })),
                        )
                        .child(
                            parts::icon_btn("board-close", "x", false, cx)
                                .size(px(28.))
                                .tooltip(tip(t("people.closeSoundboard")))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.board_open = false;
                                    cx.notify();
                                })),
                        ),
                )
                // The sound being changed, where it is seen.
                .children(own_editor)
                .children(server_editor)
                .child(parts::field(t("people.soundboardVolume"), volumes, cx))
                .child(parts::section(
                    format!(
                        "{} · {}",
                        t("people.mySounds"),
                        tp(
                            "people.sound.count",
                            &[
                                ("shown", &own.len().min(slots).to_string()),
                                ("total", &slots.to_string())
                            ]
                        )
                    ),
                    cx,
                ))
                .child(if slots == 0 {
                    parts::hint(t("people.sound.noOwn"), cx).into_any_element()
                } else {
                    mine.into_any_element()
                })
                .when(slots > 0, |d| {
                    d.child(
                        parts::small_btn("own-add", t("people.sound.addMine"), Kind::Plain, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.add_own_sound(cx))),
                    )
                    .child(parts::hint(t("native.sound.ownHere"), cx))
                })
                .child(parts::section(t("people.serverSounds"), cx))
                .child(theirs)
                .when(admin, |d| {
                    d.child(
                        parts::small_btn("srv-add", t("people.sound.addServer"), Kind::Plain, cx)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.add_server_sound(k.clone(), max_server, cx)
                            })),
                    )
                })
                .when(edit, |d| {
                    d.child(parts::hint(t("native.sound.editHint"), cx))
                })
                .into_any_element(),
        )
    }

    /// Opens the editor of a sound, or closes it when it is open.
    fn open_pad(&mut self, pad: Pad, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.board_pad.as_ref().is_some_and(|(p, _)| *p == pad) {
            self.board_pad = None;
            cx.notify();
            return;
        }
        let field = cx.new(|cx| {
            let mut field = TextInput::new(cx, t("common.name")).with_max_len(32);
            field.set_text(name, cx);
            field
        });
        cx.subscribe_in(&field, window, |this, _, e: &InputEvent, _, cx| {
            if matches!(e, InputEvent::Submit(_)) {
                this.change_pad(None, None, cx);
            }
            cx.notify();
        })
        .detach();
        let th = theme(cx).clone();
        field.update(cx, |f, cx| {
            f.set_style(
                schatter_input::InputStyle {
                    text: th.text,
                    placeholder: th.text_3,
                    cursor: th.accent,
                    selection: th.accent_soft,
                },
                cx,
            )
        });
        window.focus(&field.read(cx).focus_handle(cx));
        self.board_pad = Some((pad, field));
        cx.notify();
    }

    /// The name in the field, and a colour or role if given, for the sound
    /// being changed.
    fn change_pad(&mut self, colour: Option<&str>, role: Option<Role>, cx: &mut Context<Self>) {
        let Some((pad, field)) = self.board_pad.clone() else {
            return;
        };
        let typed: String = field
            .read(cx)
            .text()
            .chars()
            .filter(|c| !c.is_control())
            .take(32)
            .collect();
        let typed = typed.trim().to_owned();
        match pad {
            Pad::Own(id) => {
                let Some(sound) = self.store.own_sounds().into_iter().find(|s| s.id == id) else {
                    return;
                };
                let name = if typed.is_empty() {
                    sound.name.clone()
                } else {
                    typed
                };
                let colour = colour.unwrap_or(&sound.color).to_owned();
                if let Err(e) = self.store.update_own_sound(&id, &name, &colour) {
                    self.say_notice(e);
                }
            }
            Pad::Server(id) => {
                let Some(server) = self.voice.server.clone() else {
                    return;
                };
                let Some(sound) = self
                    .server(&server)
                    .and_then(|s| s.soundboard.sounds.iter().find(|s| s.id == id).cloned())
                else {
                    return;
                };
                let name = if typed.is_empty() {
                    sound.name.clone()
                } else {
                    typed
                };
                self.send(Cmd::Request {
                    server,
                    request: Request::SoundUpdate {
                        id,
                        name,
                        color: colour.map(str::to_owned).or(sound.color),
                        role: role.unwrap_or(sound.role),
                    },
                });
            }
        }
        cx.notify();
    }

    fn remove_pad(&mut self, cx: &mut Context<Self>) {
        let Some((pad, _)) = self.board_pad.take() else {
            return;
        };
        match pad {
            Pad::Own(id) => {
                if let Err(e) = self.store.remove_own_sound(&id) {
                    self.say_notice(e);
                }
            }
            Pad::Server(id) => {
                if let Some(server) = self.voice.server.clone() {
                    self.send(Cmd::Request {
                        server,
                        request: Request::SoundDelete { id },
                    });
                }
            }
        }
        cx.notify();
    }

    /// The name, colour and (for the server's) who may play a sound, and
    /// taking it away (`Soundboard.svelte`).
    fn pad_editor(
        &mut self,
        pad: Pad,
        field: &Entity<TextInput>,
        colour: Option<String>,
        role: Option<Role>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let th = theme(cx).clone();
        let mut swatches = div().flex().flex_wrap().gap(S2);
        for c in COLOURS {
            let picked = colour.as_deref() == Some(c);
            swatches = swatches.child(
                div()
                    .id(SharedString::from(format!("pad-colour-{c}")))
                    .size(px(22.))
                    .rounded_full()
                    .cursor_pointer()
                    .bg(chosen(c).unwrap_or(th.fill_hover))
                    .when(picked, |d| d.border_2().border_color(th.text))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.change_pad(Some(c), None, cx)),
                    ),
            );
        }
        let mut editor = div()
            .flex()
            .flex_col()
            .gap(S2)
            .pb(S2)
            .child(
                div()
                    .flex()
                    .gap(S2)
                    .child(parts::input_box(false, cx).flex_1().child(field.clone()))
                    .child(
                        parts::small_btn("pad-save", t("common.save"), Kind::Plain, cx).on_click(
                            cx.listener(|this, _, _, cx| this.change_pad(None, None, cx)),
                        ),
                    ),
            )
            .child(parts::field(t("people.sound.colour"), swatches, cx));
        if let (Pad::Server(_), Some(role)) = (&pad, role) {
            let mut roles = div().flex().flex_col().gap(S1);
            for (label, r) in [
                (t("people.sound.everyone"), Role::Member),
                (t("people.sound.modsUp"), Role::Mod),
                (t("people.sound.admins"), Role::Admin),
            ] {
                roles = roles.child(
                    parts::check(
                        SharedString::from(format!("pad-role-{r:?}")),
                        label,
                        role == r,
                        cx,
                    )
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.change_pad(None, Some(r), cx)),
                    ),
                );
            }
            editor = editor.child(parts::field(t("people.sound.whoMayPlay"), roles, cx));
        }
        editor
            .child(
                div().flex().justify_end().child(
                    parts::small_btn("pad-delete", t("common.delete"), Kind::Danger, cx)
                        .on_click(cx.listener(|this, _, _, cx| this.remove_pad(cx))),
                ),
            )
            .into_any_element()
    }

    fn add_own_sound(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        let store = self.store.clone();
        let colour = COLOURS[store.own_sounds().len() % COLOURS.len()];
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let name = path
                .file_stem()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| t("people.sound.defaultName"));
            let added = cx
                .background_executor()
                .spawn(async move { store.add_own_sound(&path, &name, colour) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if added.is_err() {
                    this.say_notice(tp("people.sound.localTooLarge", &[("mb", "5")]));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn add_server_sound(&mut self, server: String, max: usize, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        let colour = COLOURS[self
            .server(&server)
            .map_or(0, |s| s.soundboard.sounds.len())
            % COLOURS.len()];
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let read = std::fs::metadata(&path)
                .ok()
                .filter(|m| m.len() as usize <= max)
                .and_then(|_| std::fs::read(&path).ok());
            let name: String = path
                .file_stem()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| t("people.sound.defaultName"))
                .chars()
                .take(32)
                .collect();
            let _ = this.update(cx, |this, cx| {
                match read {
                    Some(data) if crate::sounds::decode(&data).is_ok() => {
                        use base64::Engine;
                        this.send(Cmd::Request {
                            server,
                            request: Request::SoundAdd {
                                name,
                                color: Some(colour.into()),
                                role: Role::Member,
                                data: base64::engine::general_purpose::STANDARD.encode(&data),
                            },
                        });
                    }
                    Some(_) => this.say_notice(t("people.sound.notAudio")),
                    None => this.say_notice(tp(
                        "people.sound.serverTooLarge",
                        &[("kb", &(max / 1024).to_string())],
                    )),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
