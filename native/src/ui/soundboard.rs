//! The soundboard (`Soundboard.svelte`): sounds one keeps on this device
//! and the server's, played into the call. Pads in the colour someone
//! chose; how loud; a way to add, change and take away.

use rune::{
    Align, Cursor, Cx, El, FileDialogOptions, ScrollSpec, Side, TextEdit, Tx, col, el, row, text,
    text_input,
};
use schatter_core::wire::{Request, Role};

use super::i18n::{t, tp};
use super::parts::{self, Kind, Named};
use super::theme::*;
use super::{Client, cut};
use crate::net::{Cmd, SoundFrom};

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
            Role::Member | Role::Regular => slots.member,
            Role::Unknown => 0,
        }
        .min(64) as usize
    }

    pub(super) fn soundboard(&self, cx: &mut Cx<Client>) -> Option<El> {
        if !self.board_open {
            return None;
        }
        let th = &self.th;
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

        // `.pads`: as many 72 pixels or more wide as the panel holds,
        // eight apart.
        const WIDTH: f32 = 360.0;
        let inner = WIDTH - 2.0 * S4;
        let columns = ((inner + S2) / (72.0 + S2)).floor().max(1.0);
        let pad_w = (inner - (columns - 1.0) * S2) / columns;
        let pad = |id: String, name: &str, colour: Option<&str>, usable: bool, open: bool| {
            // Without a colour of its own: the last of the colours, as on
            // the web.
            let colour = colour
                .and_then(chosen)
                .or_else(|| chosen(COLOURS[COLOURS.len() - 1]))
                .unwrap_or(th.fill_hover);
            let mut pad = row()
                .key(id)
                .role("button")
                .w(pad_w)
                .h(44.0)
                .px(S2)
                .center()
                .radius(RADIUS_S)
                .fill(colour)
                .cursor(Cursor::Pointer)
                .child(
                    text(cut(name, 32))
                        .font(weight(TEXT_S, MEDIUM))
                        .color(th.on_media)
                        .truncate()
                        .min_w(0.0),
                )
                .help(cut(name, 32));
            if !usable {
                pad = pad.opacity(0.45);
            }
            // The one being changed: a line around it, two pixels off.
            if open {
                pad = pad.outline(2.0, 2.0, th.text);
            }
            pad
        };
        let add = |id: &str, label: String| {
            row()
                .key(id.to_owned())
                .role("button")
                .w(pad_w)
                .h(44.0)
                .center()
                .radius(RADIUS_S)
                .fill(th.fill)
                .hover_fill(th.fill_hover)
                .cursor(Cursor::Pointer)
                .named(label)
                .child(super::icons::icon("plus", 18.0, th.text_2))
        };

        // One's own: kept here, as many played as the role has places.
        let mut mine = row().flex_wrap().gap(S2);
        for (i, sound) in own.iter().enumerate() {
            let usable = i < slots;
            let s2 = sound.clone();
            let open = edit
                && self
                    .board_pad
                    .as_ref()
                    .is_some_and(|(p, _)| *p == Pad::Own(s2.id.clone()));
            let p = pad(
                format!("board-own-{}", sound.id),
                &sound.name,
                Some(&sound.color),
                edit || usable,
                open,
            );
            mine = mine.child(if edit {
                p.on_press_tx(move |this: &mut Client, tx| {
                    this.open_pad(Pad::Own(s2.id.clone()), &s2.name, tx)
                })
            } else {
                let path = self.store.own_sound_path(sound);
                p.on_press(move |this: &mut Client| {
                    if usable {
                        this.send(Cmd::PlaySound {
                            sound: SoundFrom::Own(path.clone()),
                            volume: this.prefs.sound_volume,
                        });
                    }
                })
            });
        }
        if own.len() < slots {
            mine = mine.child(
                add("board-own-add", t("people.sound.addMine"))
                    .on_press_tx(|this: &mut Client, tx| this.add_own_sound(tx)),
            );
        }
        let k = server.clone();
        let mut theirs = row().flex_wrap().gap(S2);
        for sound in &server_sounds {
            let (k, id, file, name) = (
                server.clone(),
                sound.id.clone(),
                sound.file.clone(),
                sound.name.clone(),
            );
            let open = edit
                && admin
                && self
                    .board_pad
                    .as_ref()
                    .is_some_and(|(p, _)| *p == Pad::Server(id.clone()));
            let p = pad(
                format!("board-srv-{}", sound.id),
                &sound.name,
                sound.color.as_deref(),
                !edit || admin,
                open,
            );
            theirs = theirs.child(if edit && admin {
                p.on_press_tx(move |this: &mut Client, tx| {
                    this.open_pad(Pad::Server(id.clone()), &name, tx)
                })
            } else {
                p.on_press(move |this: &mut Client| {
                    this.send(Cmd::PlaySound {
                        sound: SoundFrom::Server {
                            server: k.clone(),
                            file: file.clone(),
                        },
                        volume: this.prefs.sound_volume,
                    });
                })
            });
        }
        if admin {
            theirs = theirs.child(
                add("board-srv-add", t("people.sound.addServer")).on_press_tx(
                    move |this: &mut Client, tx| this.add_server_sound(k.clone(), max_server, tx),
                ),
            );
        }
        let own_editor = match &self.board_pad {
            Some((Pad::Own(id), field)) if edit => own.iter().find(|s| s.id == *id).map(|s| {
                self.pad_editor(Pad::Own(id.clone()), field, Some(s.color.clone()), None, cx)
            }),
            _ => None,
        };
        let server_editor = match &self.board_pad {
            Some((Pad::Server(id), field)) if edit && admin => {
                server_sounds.iter().find(|s| s.id == *id).map(|s| {
                    self.pad_editor(
                        Pad::Server(id.clone()),
                        field,
                        s.color.clone(),
                        Some(s.role),
                        cx,
                    )
                })
            }
            _ => None,
        };
        let heading = |label: String| text(label).font(TEXT_M).color(th.text);
        // `.top`: the name, the volume, Edit and closing.
        let top = row()
            .center_y()
            .gap(S2)
            .child(heading(t("people.soundboard")))
            .child(
                row()
                    .grow(1.0)
                    .min_w(0.0)
                    .center_y()
                    .gap(S2)
                    .child(super::icons::icon("speaker", 16.0, th.text_2))
                    .child(
                        parts::slider("board-volume", volume, th)
                            .label(t("people.soundboardVolume"))
                            .grow(1.0)
                            .w(0.0)
                            .min_w(0.0)
                            .on_drag(|this: &mut Client, drag: &mut rune::Drag, _tx| {
                                let v = parts::slider_part(drag.x, drag.w);
                                this.set_sound_volume(v);
                            })
                            .on_step(|this: &mut Client, by, _tx| {
                                this.set_sound_volume(this.prefs.sound_volume + by as f32 * 0.05);
                            }),
                    ),
            )
            .child(
                parts::btn(
                    "board-edit",
                    if edit {
                        t("common.done")
                    } else {
                        t("common.edit")
                    },
                    if edit { Kind::Primary } else { Kind::Plain },
                    th,
                )
                .on_press(|this: &mut Client| {
                    this.board_edit = !this.board_edit;
                    this.board_pad = None;
                }),
            )
            .child(
                parts::icon_btn("board-close", "x", false, th)
                    .named(t("people.closeSoundboard"))
                    .on_press(|this: &mut Client| this.board_open = false),
            );
        let mine_section = col()
            .gap(S2)
            .child(
                row()
                    .gap(S1)
                    .center_y()
                    .child(heading(t("people.mine")))
                    .child(parts::hint(
                        tp(
                            "people.sound.count",
                            &[
                                ("shown", &own.len().min(slots).to_string()),
                                ("total", &slots.to_string()),
                            ],
                        ),
                        th,
                    )),
            )
            .child(mine)
            .child(parts::hint(
                if slots == 0 && own.is_empty() {
                    t("people.sound.noOwn")
                } else {
                    t("native.sound.ownHere")
                },
                th,
            ))
            .children(own_editor);
        let mut server_section = col()
            .gap(S2)
            .child(heading(t("people.server")))
            .child(theirs);
        if server_sounds.is_empty() && !admin {
            server_section = server_section.child(parts::hint(t("people.sound.noneForRole"), th));
        }
        let board = parts::float(false, th)
            .key("soundboard")
            .w(WIDTH)
            .max_h(560.0)
            .pt(S3)
            .px(S4)
            .pb(S4)
            .gap(S3)
            .fill(th.surface)
            .scroll(ScrollSpec::default())
            .child(top)
            .child(
                col()
                    .gap(S4)
                    .child(mine_section)
                    .child(server_section.children(server_editor)),
            )
            .raise()
            .on_background_press(|_: &mut Client| {})
            // A press anywhere else puts it away.
            .on_any_press(|this: &mut Client, _, p: rune::PointerEvent, _: &mut Tx| {
                if p.x < 0.0 || p.y < 0.0 || p.x > p.w || p.y > p.h {
                    this.board_open = false;
                }
            });
        // Beside the voice panel, its foot with the panel's.
        Some(board.anchored("voice-panel", Side::Right, Align::End, S3))
    }

    fn set_sound_volume(&mut self, v: f32) {
        let v = if v.is_finite() {
            (v.clamp(0.0, 1.0) * 20.0).round() / 20.0
        } else {
            1.0
        };
        if self.prefs.sound_volume != v {
            self.prefs.sound_volume = v;
            self.save_prefs();
        }
    }

    fn open_pad(&mut self, pad: Pad, name: &str, tx: &mut Tx) {
        if self.board_pad.as_ref().is_some_and(|(p, _)| *p == pad) {
            self.board_pad = None;
            return;
        }
        let mut field = TextEdit::new(cut(name, 32));
        field.focused = true;
        tx.focus("board-pad-name", false);
        self.board_pad = Some((pad, field));
    }

    /// The name in the field, and a colour or role if given, for the sound
    /// being changed.
    fn change_pad(&mut self, colour: Option<&str>, role: Option<Role>, _tx: &mut Tx) {
        let Some((pad, field)) = &self.board_pad else {
            return;
        };
        let pad = pad.clone();
        let typed: String = field
            .text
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
    }

    fn remove_pad(&mut self, _tx: &mut Tx) {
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
    }

    /// The name, colour and (for the server's) who may play a sound, and
    /// taking it away (`Soundboard.svelte`).
    fn pad_editor(
        &self,
        pad: Pad,
        field: &TextEdit,
        colour: Option<String>,
        role: Option<Role>,
        _cx: &mut Cx<Client>,
    ) -> El {
        let th = &self.th;
        let mut swatches = row().flex_wrap().gap(S2);
        for c in COLOURS {
            let mut swatch = el()
                .key(format!("board-pad-colour-{c}"))
                .size(22.0, 22.0)
                .radius(11.0)
                .cursor(Cursor::Pointer)
                .fill(chosen(c).unwrap_or(th.fill_hover))
                .on_press_tx(move |this: &mut Client, tx| this.change_pad(Some(c), None, tx));
            if colour.as_deref() == Some(c) {
                swatch = swatch.border(2.0, th.text);
            }
            swatches = swatches.child(swatch);
        }
        let name = parts::input(
            text_input(field, TEXT_M)
                .key("board-pad-name")
                .single_line()
                .placeholder(t("common.name"), th.text_3)
                .on_edit(|this: &mut Client| {
                    this.edit(|this| this.board_pad.as_mut().map(|(_, field)| field))
                })
                .on_input_change(|this: &mut Client, _tx| {
                    if let Some((_, field)) = &mut this.board_pad {
                        parts::cap(field, 32);
                    }
                })
                .on_submit(|this: &mut Client, tx| this.change_pad(None, None, tx)),
            th,
        );
        let mut editor = col()
            .gap(S2)
            .pb(S2)
            .child(
                row()
                    .gap(S2)
                    .child(el().grow(1.0).min_w(0.0).child(name))
                    .child(
                        parts::small_btn("board-pad-save", t("common.save"), Kind::Plain, th)
                            .on_press_tx(|this: &mut Client, tx| this.change_pad(None, None, tx)),
                    ),
            )
            .child(parts::field(t("people.sound.colour"), swatches, th));
        if let (Pad::Server(_), Some(role)) = (&pad, role) {
            let mut roles = col().gap(S1);
            for (label, r) in [
                (t("people.sound.everyone"), Role::Member),
                (t("people.sound.modsUp"), Role::Mod),
                (t("people.sound.admins"), Role::Admin),
            ] {
                roles = roles.child(
                    parts::check(format!("board-pad-role-{r:?}"), label, role == r, th)
                        .on_press_tx(move |this: &mut Client, tx| {
                            this.change_pad(None, Some(r), tx)
                        }),
                );
            }
            editor = editor.child(parts::field(t("people.sound.whoMayPlay"), roles, th));
        }
        editor.child(
            row().justify_end().child(
                parts::small_btn("board-pad-delete", t("common.delete"), Kind::Danger, th)
                    .on_press_tx(|this: &mut Client, tx| this.remove_pad(tx)),
            ),
        )
    }

    fn add_own_sound(&mut self, tx: &mut Tx) {
        let store = self.store.clone();
        let colour = COLOURS[store.own_sounds().len() % COLOURS.len()];
        tx.open_file(
            FileDialogOptions::default(),
            move |this: &mut Client, picked, _tx| {
                let Ok(Some(path)) = picked else {
                    return;
                };
                let name = path
                    .file_stem()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| t("people.sound.defaultName"));
                // shortcut: taken in here, where the window waits for it (the
                // store takes at most 5 MB); on a thread of its own once the
                // window has a way to hear from one.
                if store.add_own_sound(&path, &name, colour).is_err() {
                    this.say_notice(tp("people.sound.localTooLarge", &[("mb", "5")]));
                }
            },
        );
    }

    fn add_server_sound(&mut self, server: String, max: usize, tx: &mut Tx) {
        let colour = COLOURS[self
            .server(&server)
            .map_or(0, |s| s.soundboard.sounds.len())
            % COLOURS.len()];
        tx.open_file(
            FileDialogOptions::default(),
            move |this: &mut Client, picked, _tx| {
                let Ok(Some(path)) = picked else {
                    return;
                };
                let read = crate::store::read_up_to(&path, max as u64).ok().flatten();
                let name: String = path
                    .file_stem()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| t("people.sound.defaultName"))
                    .chars()
                    .take(32)
                    .collect();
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
            },
        );
    }
}
