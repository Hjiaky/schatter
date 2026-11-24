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
use crate::store::OwnSound;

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
            let colour = colour.and_then(chosen).unwrap_or(th.fill_hover);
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

        let mut volumes = parts::seg(cx);
        for v in [0.2f32, 0.4, 0.6, 0.8, 1.0] {
            volumes = volumes.child(
                parts::seg_option(
                    SharedString::from(format!("sv-{v}")),
                    format!("{:.0} %", v * 100.0),
                    (volume - v).abs() < 0.01,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.prefs.sound_volume = v;
                    this.save_prefs();
                    cx.notify();
                })),
            );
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
            p = if edit {
                p.on_click(cx.listener(move |this, _, _, cx| this.edit_own(&s2, cx)))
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
        for sound in server_sounds {
            let (k, id, file, name, colour, role) = (
                server.clone(),
                sound.id.clone(),
                sound.file.clone(),
                sound.name.clone(),
                sound.color.clone(),
                sound.role,
            );
            let p = pad(
                format!("srv-{}", sound.id),
                &sound.name,
                sound.color.as_deref(),
                true,
            );
            theirs = theirs.child(if edit && admin {
                p.on_click(cx.listener(move |this, _, _, cx| {
                    // In turn: who may play it, then away.
                    let next = match role {
                        Role::Member => Some(Role::Mod),
                        Role::Mod => Some(Role::Admin),
                        _ => None,
                    };
                    let request = match next {
                        Some(role) => Request::SoundUpdate {
                            id: id.clone(),
                            name: name.clone(),
                            color: colour.clone(),
                            role,
                        },
                        None => Request::SoundDelete { id: id.clone() },
                    };
                    this.send(Cmd::Request {
                        server: k.clone(),
                        request,
                    });
                    cx.notify();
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
                .max_h(px(480.))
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

    /// In edit mode a click on one's own sound gives it the next colour,
    /// and after the last colour takes it away.
    fn edit_own(&mut self, sound: &OwnSound, cx: &mut Context<Self>) {
        let at = COLOURS.iter().position(|c| *c == sound.color);
        let result = match at {
            Some(at) if at + 1 >= COLOURS.len() => self.store.remove_own_sound(&sound.id),
            Some(at) => self
                .store
                .update_own_sound(&sound.id, &sound.name, COLOURS[at + 1]),
            None => self
                .store
                .update_own_sound(&sound.id, &sound.name, COLOURS[0]),
        };
        if let Err(e) = result {
            self.say_notice(e);
        }
        cx.notify();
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
