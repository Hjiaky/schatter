//! The soundboard (`Soundboard.svelte`): sounds one keeps on this device
//! and the server's, played into the call. Pads in the colour someone
//! chose; how loud; a way to add, change and take away.

use rune::{
    Align, Cursor, Cx, Drag, El, FileDialogOptions, Phase, ScrollSpec, Side, TextEdit, Tx, col, el,
    row, text, text_input,
};
use schatter_core::wire::{Request, Role};

use super::i18n::{t, tp};
use super::parts::{self, Kind, Named, Reach};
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

/// The soundboard's volume for a part of the slider: whole per cents.
fn sound_volume(part: f32) -> f32 {
    if !part.is_finite() {
        return 0.0;
    }
    (part.clamp(0.0, 1.0) * 100.0).round() / 100.0
}

/// The colours offered for a sound: those above, then twelve hues in
/// three lightnesses. The web client takes any colour at all, which the
/// field under them does here too.
pub fn palette() -> Vec<String> {
    let mut out: Vec<String> = COLOURS.iter().map(|c| (*c).to_owned()).collect();
    for lightness in [0.34f32, 0.5, 0.66] {
        for step in 0..12 {
            let hex = hsl_hex(step as f32 * 30.0, 0.5, lightness);
            if !out.contains(&hex) {
                out.push(hex);
            }
        }
    }
    out
}

/// `#rrggbb` of a colour by hue (degrees), saturation and lightness (0 to 1).
fn hsl_hex(hue: f32, saturation: f32, lightness: f32) -> String {
    let c = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let x = c * (1.0 - ((hue / 60.0) % 2.0 - 1.0).abs());
    let m = lightness - c / 2.0;
    let (r, g, b) = match (hue / 60.0) as u32 % 6 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let byte = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    format!("#{:02x}{:02x}{:02x}", byte(r), byte(g), byte(b))
}

/// What was typed as a colour, if it is one: `#rrggbb`, with or without
/// the `#`, in the form that is kept.
pub fn hex_colour(typed: &str) -> Option<String> {
    let typed = typed.trim();
    let digits = typed.strip_prefix('#').unwrap_or(typed);
    (digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| format!("#{}", digits.to_ascii_lowercase()))
}

/// The place of the three a sound's role is shown in: an owner's or a
/// regular's, which the editor offers no place for, under the nearest.
fn who_may_play(role: Role) -> Role {
    match role {
        Role::Mod => Role::Mod,
        Role::Admin | Role::Owner => Role::Admin,
        Role::Member | Role::Regular | Role::Unknown => Role::Member,
    }
}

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
        let name_limit = self.name_limit(&server, super::dialogs::NameOf::Person);
        let server_sounds: Vec<_> = s.soundboard.sounds.iter().take(64).cloned().collect();
        let own = self.store.own_sounds();
        let slots = self.own_slots();
        let edit = self.board_edit;
        let volume = self.prefs.sound_volume;
        // Whether a sound can be played into the call just now, and if
        // not, why (`Soundboard.svelte`).
        let silenced = self.silenced().is_some();
        let can_play = self.voice.connected && !silenced;
        let playing = self.board_playing.as_deref();
        // The channel of the call, which hears what is played.
        let channel_name = self
            .voice
            .channel
            .as_deref()
            .and_then(|c| s.state.as_ref()?.channel(c))
            .map(|c| c.name.clone())
            .unwrap_or_default();

        // `.pads`: as many 72 pixels or more wide as the panel holds,
        // eight apart.
        const WIDTH: f32 = 360.0;
        let inner = WIDTH - 2.0 * S4;
        let columns = ((inner + S2) / (72.0 + S2)).floor().max(1.0);
        let pad_w = (inner - (columns - 1.0) * S2) / columns;
        let pad = |id: String,
                   name: &str,
                   colour: Option<&str>,
                   usable: bool,
                   open: bool,
                   lit: bool,
                   help: Option<String>| {
            // Without a colour of its own: the last of the colours, as on
            // the web.
            let colour = colour
                .and_then(chosen)
                .or_else(|| chosen(COLOURS[COLOURS.len() - 1]))
                .unwrap_or(th.fill_hover);
            let mut pad = row()
                .key(id)
                .reachable()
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
                        // Dark on a pale colour, white on a deep one.
                        .color(parts::ink_on(colour))
                        .truncate()
                        .min_w(0.0),
                )
                // Said by its name, not only by the words inside it, which
                // a screen reader may not reach while the board changes.
                .label(cut(name, 32))
                .help(help.unwrap_or_else(|| cut(name, 32)));
            if !usable {
                pad = pad.opacity(0.45);
            }
            // The one being changed, or the one that plays: a line around
            // it, two pixels off.
            if open || lit {
                pad = pad.outline(2.0, 2.0, th.text);
            }
            pad
        };
        let add = |id: &str, label: String| {
            row()
                .key(id.to_owned())
                .reachable()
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
            let path = self.store.own_sound_path(sound);
            let lit = playing == Some(SoundFrom::Own(path.clone()).key().as_str());
            // Beyond what the role keeps here: dimmed, and says so.
            let p = pad(
                format!("board-own-{}", sound.id),
                &sound.name,
                Some(&sound.color),
                (usable && can_play) || edit,
                open,
                lit,
                (!usable).then(|| t("people.sound.fewerSlots")),
            );
            mine = mine.child(if edit {
                p.on_press_tx(move |this: &mut Client, tx| {
                    this.open_pad(Pad::Own(s2.id.clone()), &s2.name, tx)
                })
            } else {
                p.on_press(move |this: &mut Client| {
                    if usable && can_play {
                        this.send(Cmd::PlaySound {
                            sound: SoundFrom::Own(path.clone()),
                            volume: this.prefs.sound_volume,
                        });
                    }
                })
            });
        }
        // Only while the role has a place left, as on the web.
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
            let lit = playing
                == Some(
                    SoundFrom::Server {
                        server: k.clone(),
                        file: file.clone(),
                    }
                    .key()
                    .as_str(),
                );
            let p = pad(
                format!("board-srv-{}", sound.id),
                &sound.name,
                sound.color.as_deref(),
                can_play || (edit && admin),
                open,
                lit,
                None,
            );
            theirs = theirs.child(if edit && admin {
                p.on_press_tx(move |this: &mut Client, tx| {
                    this.open_pad(Pad::Server(id.clone()), &name, tx)
                })
            } else {
                p.on_press(move |this: &mut Client| {
                    if !can_play {
                        return;
                    }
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
                    move |this: &mut Client, tx| {
                        this.add_server_sound(k.clone(), max_server, name_limit, tx)
                    },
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
        // 0 to 100 %, as the web client's slider; a sound that plays goes
        // on at the new volume.
        let volumes = parts::slider("board-volume", volume, th)
            .label(t("people.soundboardVolume"))
            .grow(1.0)
            .w(0.0)
            .min_w(0.0)
            .on_drag(move |this: &mut Client, drag: &mut Drag, _tx| {
                if drag.phase == Phase::Down {
                    drag.data = this.prefs.sound_volume;
                }
                if drag.phase == Phase::Up && drag.cancelled() {
                    this.prefs.sound_volume = drag.data;
                    this.send(Cmd::SoundVolume(drag.data));
                    return;
                }
                this.prefs.sound_volume = sound_volume(parts::slider_part(drag.x, drag.w));
                this.send(Cmd::SoundVolume(this.prefs.sound_volume));
                if drag.phase == Phase::Up {
                    this.save_prefs();
                }
            })
            .on_step(move |this: &mut Client, by, _tx| {
                let part = this.prefs.sound_volume + by as f32 / 20.0;
                this.prefs.sound_volume = sound_volume(part.clamp(0.0, 1.0));
                this.send(Cmd::SoundVolume(this.prefs.sound_volume));
                this.save_prefs();
            });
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
                    .child(volumes),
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
                    this.board_delete = false;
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
        let body = col()
            .gap(S4)
            .child(mine_section)
            .child(server_section.children(server_editor));
        let board = parts::float(false, th)
            .key("soundboard")
            .w(WIDTH)
            // Room for a sound's editor with its palette and who may play it.
            .max_h(720.0)
            .pt(S3)
            .px(S4)
            .pb(S4)
            .gap(S3)
            .fill(th.surface)
            .scroll(ScrollSpec::default())
            .child(top)
            // Why nothing can be played now, and what to do about it; or,
            // when it can, who hears it.
            .child(if can_play {
                parts::hint(
                    tp(
                        "native.sound.playsTo",
                        &[("channel", &cut(&channel_name, 64))],
                    ),
                    th,
                )
                .key("board-to")
            } else {
                parts::hint(
                    if silenced {
                        t("people.sound.silenced")
                    } else {
                        t("people.sound.join")
                    },
                    th,
                )
                .key("board-idle")
            })
            .child(body)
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

    /// Opens the editor of a sound, or closes it when it is open.
    fn open_pad(&mut self, pad: Pad, name: &str, tx: &mut Tx) {
        self.board_delete = false;
        if self.board_pad.as_ref().is_some_and(|(p, _)| *p == pad) {
            self.board_pad = None;
            return;
        }
        // Its colour in the field for one, as it is kept.
        let colour = match &pad {
            Pad::Own(id) => self
                .store
                .own_sounds()
                .into_iter()
                .find(|s| s.id == *id)
                .map(|s| s.color),
            Pad::Server(id) => self
                .voice
                .server
                .as_deref()
                .and_then(|k| self.server(k))
                .and_then(|s| s.soundboard.sounds.iter().find(|s| s.id == *id))
                .and_then(|s| s.color.clone()),
        };
        self.board_hex = TextEdit::new(
            colour
                .unwrap_or_default()
                .chars()
                .take(7)
                .collect::<String>(),
        );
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
        if let Some(c) = colour {
            self.board_hex = TextEdit::new(c.to_owned());
        }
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
                // What the server would refuse in a new name is said here
                // and not sent.
                let limit = self.name_limit(&server, super::dialogs::NameOf::Person);
                let name = if typed.is_empty() {
                    sound.name.clone()
                } else {
                    crate::names::clean(&typed)
                };
                if let Some(problem) = crate::names::error(&name, limit) {
                    self.say_notice(problem);
                    return;
                }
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
        self.board_delete = false;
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
        // One of them, said as one (a radio each, named by its colour);
        // the chosen one with a line around it, two pixels off.
        let mut swatches = row()
            .flex_wrap()
            .gap(S2)
            .padding(S1)
            .role("radiogroup")
            .label(t("people.sound.colour"));
        for c in palette() {
            let chosen_now = c.clone();
            let on = colour.as_deref() == Some(c.as_str());
            let mut swatch = el()
                .key(format!("board-pad-colour-{c}"))
                .role("radio")
                .checked(on)
                .focusable(true)
                .label(c.clone())
                .size(24.0, 24.0)
                .radius(12.0)
                .cursor(Cursor::Pointer)
                .fill(chosen(&c).unwrap_or(th.fill_hover))
                .on_press_tx(move |this: &mut Client, tx| {
                    this.change_pad(Some(&chosen_now), None, tx)
                });
            if on {
                swatch = swatch.outline(2.0, 2.0, th.text);
            }
            swatches = swatches.child(swatch);
        }
        // Any colour at all, as the web's colour field takes.
        let hex = parts::input(
            text_input(&self.board_hex, TEXT_M)
                .key("board-pad-hex")
                .single_line()
                .placeholder(t("native.sound.hexColour"), th.text_3)
                .label(t("native.sound.hexColour"))
                .on_edit(|this: &mut Client| this.edit(|this| Some(&mut this.board_hex)))
                .on_input_change(|this: &mut Client, _tx| {
                    parts::cap(&mut this.board_hex, 7);
                })
                .on_submit(|this: &mut Client, tx| {
                    if let Some(c) = hex_colour(&this.board_hex.text) {
                        this.change_pad(Some(&c), None, tx);
                    }
                }),
            th,
        );
        let name = parts::input(
            text_input(field, TEXT_M)
                .key("board-pad-name")
                .single_line()
                .placeholder(t("common.name"), th.text_3)
                .label(t("common.name"))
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
                    .center_y()
                    .child(el().grow(1.0).min_w(0.0).child(name))
                    .child(
                        parts::btn("board-pad-save", t("common.save"), Kind::Plain, th)
                            .on_press_tx(|this: &mut Client, tx| this.change_pad(None, None, tx)),
                    ),
            )
            .child(parts::field(t("people.sound.colour"), swatches, th))
            .child(hex);
        if let (Pad::Server(_), Some(role)) = (&pad, role) {
            // One of three, all in view (`.seg`).
            let mut roles = parts::seg(th)
                .role("radiogroup")
                .label(t("people.sound.whoMayPlay"));
            for (label, r) in [
                (t("people.sound.everyone"), Role::Member),
                (t("people.sound.modsUp"), Role::Mod),
                (t("people.sound.admins"), Role::Admin),
            ] {
                roles = roles.child(
                    parts::seg_option_in(
                        format!("board-pad-role-{r:?}"),
                        label,
                        who_may_play(role) == r,
                        true,
                        th,
                    )
                    .on_press_tx(move |this: &mut Client, tx| this.change_pad(None, Some(r), tx)),
                );
            }
            editor = editor.child(parts::field(t("people.sound.whoMayPlay"), roles, th));
        }
        // Deleting asks first, in place: a server's sound goes for
        // everyone on it.
        if self.board_delete {
            let ask = if matches!(pad, Pad::Server(_)) {
                t("native.sound.deleteAsk")
            } else {
                t("native.sound.deleteOwnAsk")
            };
            editor.child(
                row()
                    .key("board-pad-ask")
                    .gap(S2)
                    .center_y()
                    .flex_wrap()
                    .child(
                        parts::words(ask, th.text)
                            .wrap()
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0),
                    )
                    .child(
                        parts::small_btn("board-pad-delete", t("common.delete"), Kind::Danger, th)
                            .on_press_tx(|this: &mut Client, tx| this.remove_pad(tx)),
                    )
                    .child(
                        parts::small_btn("board-pad-keep", t("native.sound.keep"), Kind::Quiet, th)
                            .on_press(|this: &mut Client| this.board_delete = false),
                    ),
            )
        } else {
            editor.child(
                row().justify_end().child(
                    parts::small_btn("board-pad-delete", t("common.delete"), Kind::Danger, th)
                        .on_press(|this: &mut Client| this.board_delete = true),
                ),
            )
        }
    }

    fn add_own_sound(&mut self, tx: &mut Tx) {
        let store = self.store.clone();
        let colour = COLOURS[store.own_sounds().len() % COLOURS.len()];
        tx.open_file(
            FileDialogOptions::default(),
            move |this: &mut Client, picked, _tx| {
                let Some(path) = this.file_picked(picked) else {
                    return;
                };
                let name = path
                    .file_stem()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| t("people.sound.defaultName"));
                // shortcut: taken in here, where the window waits for it (the
                // store takes at most 5 MB); on a thread of its own once the
                // window has a way to hear from one.
                let name = crate::names::clean(&name);
                let name = if name.is_empty() {
                    t("people.sound.defaultName")
                } else {
                    name
                };
                if let Err(why) = store.add_own_sound(&path, &name, colour) {
                    use crate::store::OwnSoundError::*;
                    this.say_notice(match why {
                        TooMany => t("native.sound.tooMany"),
                        TooLarge => tp(
                            "people.sound.localTooLarge",
                            &[("mb", &(crate::sounds::MAX_BYTES / 1024 / 1024).to_string())],
                        ),
                        NotAudio => t("people.sound.notAudio"),
                        Kept(why) => tp("native.sound.notStored", &[("why", &cut(&why, 120))]),
                    });
                }
            },
        );
    }

    fn add_server_sound(&mut self, server: String, max: usize, limit: usize, tx: &mut Tx) {
        let colour = COLOURS[self
            .server(&server)
            .map_or(0, |s| s.soundboard.sounds.len())
            % COLOURS.len()];
        tx.open_file(
            FileDialogOptions::default(),
            move |this: &mut Client, picked, _tx| {
                let Some(path) = this.file_picked(picked) else {
                    return;
                };
                let read = crate::store::read_up_to(&path, max as u64).ok().flatten();
                // Named after its file, as far as that is a name the server
                // takes; it can be renamed.
                let given: String = crate::names::clean(
                    &path
                        .file_stem()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                )
                .chars()
                .take(limit)
                .collect();
                let given = crate::names::clean(&given);
                let name = if crate::names::problem(&given, limit).is_some() {
                    t("people.sound.defaultName")
                } else {
                    given
                };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_palette_has_more_than_the_eight_and_each_is_a_colour() {
        let all = palette();
        assert!(all.len() > 8 + 24, "{} colours", all.len());
        assert_eq!(&all[..8], &COLOURS.map(String::from));
        let mut seen = std::collections::BTreeSet::new();
        for c in &all {
            assert!(chosen(c).is_some(), "{c} is no colour");
            assert!(seen.insert(c.clone()), "{c} twice");
        }
    }

    #[test]
    fn a_typed_colour_is_taken_in_the_form_that_is_kept() {
        assert_eq!(hex_colour("#B4553D").as_deref(), Some("#b4553d"));
        assert_eq!(hex_colour(" 44689c ").as_deref(), Some("#44689c"));
        for bad in ["", "#", "#fff", "#12345g", "#1234567", "red", "##112233"] {
            assert_eq!(hex_colour(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_sounds_role_is_one_of_the_three_offered() {
        let offered = [Role::Member, Role::Mod, Role::Admin];
        for role in [
            Role::Member,
            Role::Regular,
            Role::Mod,
            Role::Admin,
            Role::Owner,
            Role::Unknown,
        ] {
            let shown = who_may_play(role);
            assert!(offered.contains(&shown), "{role:?}");
        }
        assert_eq!(who_may_play(Role::Mod), Role::Mod);
        assert_eq!(who_may_play(Role::Owner), Role::Admin);
        assert_eq!(who_may_play(Role::Regular), Role::Member);
    }

    #[test]
    fn hues_come_out_as_they_should() {
        assert_eq!(hsl_hex(0.0, 1.0, 0.5), "#ff0000");
        assert_eq!(hsl_hex(120.0, 1.0, 0.5), "#00ff00");
        assert_eq!(hsl_hex(240.0, 1.0, 0.5), "#0000ff");
        assert_eq!(hsl_hex(0.0, 0.0, 1.0), "#ffffff");
    }
}
