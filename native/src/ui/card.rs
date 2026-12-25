//! What a card is beyond what it says (`PersonCard.svelte`, `people.svelte.ts`,
//! the card section of `SettingsDialog.svelte`): the picture behind one's own
//! card, chosen, cut as the web client cuts it and sent (`set_card`); a card
//! that opens when the pointer rests on someone, and goes when it leaves;
//! and the arrow from a card to whoever it is of.

use rune::{Cx, El, Pixels, SurfaceFit, Tx, col, el, row};
use std::collections::HashMap;

use super::i18n::{t, tp};
use super::members::{Card, CardAnchor};
use super::parts::{self, Kind};
use super::theme::*;
use super::{Client, Dialog};
use crate::fetch::Wanted;
use crate::net::{Cmd, ConnStatus};

// ------------------------------------------------------------ the cut

/// How wide a card's picture is made, at most (`CARD_WIDE` of `look.ts`).
pub const CARD_WIDE: u32 = 900;
/// A card's picture is at least this many times as wide as high, and at
/// most that many (`CARD_SHAPE`).
pub const CARD_SHAPE: (u32, u32) = (2, 4);
/// What a card's picture is held to where no server says less: the
/// bytes, the width and the height (`app.setCard`).
pub const CARD_LIMITS: (usize, u32, u32) = (256 * 1024, 1536, 512);

/// Which part of a picture becomes the picture behind a card, and how
/// large (`cardCut` of `look.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cut {
    pub sx: u32,
    pub sy: u32,
    pub sw: u32,
    pub sh: u32,
    pub dw: u32,
    pub dh: u32,
}

/// The part of a picture `w` by `h` that becomes a card's picture: cut
/// about its middle only as far as the shape asks (too high: to 2:1; too
/// wide: to 4:1), then made smaller until it fits `max_w` by `max_h` and
/// `wide`. `None` where no such picture can be made of it.
pub fn card_cut(w: u32, h: u32, max_w: u32, max_h: u32, wide: u32) -> Option<Cut> {
    if [w, h, max_w, max_h, wide].contains(&0) {
        return None;
    }
    let (least, most) = (u64::from(CARD_SHAPE.0), u64::from(CARD_SHAPE.1));
    let sw = u64::from(w).min(u64::from(h) * most);
    let sh = u64::from(h).min(sw / least);
    if sw < 1 || sh < 1 {
        return None;
    }
    let (swf, shf) = (sw as f64, sh as f64);
    let scale = 1f64
        .min(f64::from(wide) / swf)
        .min(f64::from(max_w) / swf)
        .min(f64::from(max_h) / shf);
    let dw = (swf * scale).floor() as u64;
    // The height follows the width, and is held inside the shape whatever
    // the rounding did.
    let dh = (dw / least)
        .min(dw.div_ceil(most).max((shf * scale).round() as u64))
        .min(u64::from(max_h));
    if dw < 1 || dh < 1 || dw > u64::from(max_w) || dw < dh * least || dw > dh * most {
        return None;
    }
    let to = |n: u64| u32::try_from(n).ok();
    Some(Cut {
        sx: to((u64::from(w) - sw) / 2)?,
        sy: to((u64::from(h) - sh) / 2)?,
        sw: to(sw)?,
        sh: to(sh)?,
        dw: to(dw)?,
        dh: to(dh)?,
    })
}

/// Whether a picture that is sent as it is (a GIF) has the size and shape
/// of a card's picture (`fitsCard`).
pub fn fits_card(w: u32, h: u32, max_w: u32, max_h: u32) -> bool {
    let (w64, h64) = (u64::from(w), u64::from(h));
    w >= 1
        && h >= 1
        && w <= max_w
        && h <= max_h
        && w64 >= h64 * u64::from(CARD_SHAPE.0)
        && w64 <= h64 * u64::from(CARD_SHAPE.1)
}

/// A file chosen for the card made ready to send (`prepareCard`).
pub fn prepare_card(
    path: &std::path::Path,
    max_bytes: usize,
    max_w: u32,
    max_h: u32,
) -> Result<Vec<u8>, String> {
    let too_large = || {
        tp(
            "core.picture.tooLarge",
            &[("size", &(max_bytes / 1024).to_string())],
        )
    };
    let data = crate::store::read_up_to(path, 32 << 20)
        .map_err(|_| t("core.picture.notRead"))?
        .ok_or_else(too_large)?;
    make_card(&data, max_bytes, max_w, max_h)
}

/// A picture's bytes made into the picture behind a card: a wide band, at
/// least twice and at most four times as wide as high, within `max_w` by
/// `max_h` and `max_bytes`. PNG and JPEG are cut about their middle as far
/// as the shape asks, and made smaller, at last as a JPEG, until they fit.
/// A GIF is sent as it is, so it has to fit by itself. Decoded within the
/// bounds of any picture a server sends (`fetch::decode_chosen`).
pub fn make_card(data: &[u8], max_bytes: usize, max_w: u32, max_h: u32) -> Result<Vec<u8>, String> {
    use image::ImageFormat;
    let too_large = || {
        tp(
            "core.picture.tooLarge",
            &[("size", &(max_bytes / 1024).to_string())],
        )
    };
    if !matches!(
        crate::fetch::mime_of(data, "").as_str(),
        "image/png" | "image/jpeg" | "image/gif"
    ) {
        return Err(t("core.picture.type"));
    }
    let (format, picture) =
        crate::fetch::decode_chosen(data).ok_or_else(|| t("core.picture.notRead"))?;
    let (w, h) = (picture.width(), picture.height());
    if format == ImageFormat::Gif {
        if !fits_card(w, h, max_w, max_h) {
            return Err(tp(
                "core.card.gifShape",
                &[
                    ("width", &max_w.to_string()),
                    ("height", &max_h.to_string()),
                ],
            ));
        }
        if data.len() > max_bytes {
            return Err(too_large());
        }
        return Ok(data.to_vec());
    }
    // Smaller, and at last as a JPEG, until it is no heavier than the
    // server takes.
    let tries = [
        (CARD_WIDE, format, 90u8),
        (640, format, 85),
        (CARD_WIDE, ImageFormat::Jpeg, 85),
        (640, ImageFormat::Jpeg, 80),
        (480, ImageFormat::Jpeg, 70),
    ];
    let mut made = Vec::new();
    for (wide, kind, quality) in tries {
        let cut = card_cut(w, h, max_w, max_h, wide).ok_or_else(|| t("core.card.shape"))?;
        let band = picture
            .crop_imm(cut.sx, cut.sy, cut.sw, cut.sh)
            .resize_exact(cut.dw, cut.dh, image::imageops::FilterType::Triangle);
        made.clear();
        let encoded = if kind == ImageFormat::Png {
            band.write_with_encoder(image::codecs::png::PngEncoder::new(&mut made))
        } else {
            band.to_rgb8()
                .write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(
                    &mut made, quality,
                ))
        };
        if encoded.is_err() {
            return Err(t("core.picture.notPrepared"));
        }
        if made.len() <= max_bytes {
            break;
        }
    }
    if made.is_empty() || made.len() > max_bytes {
        return Err(too_large());
    }
    Ok(made)
}

// ---------------------------------------------- what is kept of oneself

/// The pictures of one's identities as they are kept here, by their keys,
/// and what came of the last picture chosen for a card.
#[derive(Default)]
pub struct Own {
    /// The picture of each, as servers are sent it.
    pub avatars: HashMap<String, Pixels>,
    /// The picture behind each one's card, as servers are sent it.
    pub cards: HashMap<String, Pixels>,
    /// Why the picture chosen for the card was not taken.
    pub card_error: Option<String>,
}

impl Own {
    pub fn avatar_of(&self, who: &str) -> Option<Pixels> {
        self.avatars.get(who).cloned()
    }

    pub fn card_of(&self, who: &str) -> Option<&Pixels> {
        self.cards.get(who)
    }

    /// What is kept of `who`'s pictures now (`card`: the one behind its
    /// card); held for one's identities only, at most as many.
    pub fn set(&mut self, who: String, card: bool, picture: Option<Pixels>) {
        let held = if card {
            &mut self.cards
        } else {
            &mut self.avatars
        };
        match picture {
            Some(p) => {
                held.insert(who, p);
            }
            None => {
                held.remove(&who);
            }
        }
    }

    /// Forgets the pictures of identities that are no longer one's own.
    pub fn keep_only(&mut self, keys: &[&str]) {
        self.avatars.retain(|k, _| keys.contains(&k.as_str()));
        self.cards.retain(|k, _| keys.contains(&k.as_str()));
    }
}

impl Client {
    /// The servers in view that take a picture behind a card, and what
    /// the strictest of them takes: bytes, width, height. `None` where none
    /// does (`cardOffered`).
    fn card_limits(&self) -> Option<(usize, u32, u32)> {
        self.servers
            .iter()
            .filter(|s| s.status == ConnStatus::Online && s.has("card"))
            .filter_map(|s| s.state.as_ref().map(|st| st.server.limits))
            .map(|l| (l.card, l.card_width, l.card_height))
            .fold(None, |least, l| {
                let (b, w, h) = least.unwrap_or(CARD_LIMITS);
                Some((b.min(l.0), w.min(l.1), h.min(l.2)))
            })
    }

    /// Asks for a picture for the card; it is made ready off the window's
    /// thread, and sent once it is.
    fn choose_card(&mut self, tx: &mut Tx) {
        let Some(limits) = self.card_limits() else {
            return;
        };
        tx.open_file(
            super::settings::picture_files(),
            move |this: &mut Client, picked, _tx| {
                let Some(path) = this.file_picked(picked) else {
                    return;
                };
                this.own.card_error = None;
                this.trace(|| "card chosen".into());
                this.send(Cmd::MakeCard { path, limits });
            },
        );
    }

    /// What came of a picture chosen for the card: sent, or why not.
    pub(super) fn card_made(&mut self, made: Result<Vec<u8>, String>) {
        match made {
            Ok(data) => {
                self.own.card_error = None;
                let who = self.self_in_view().id.clone();
                self.send(Cmd::SetCard {
                    who,
                    data: Some(data),
                });
            }
            Err(why) => {
                self.trace(|| format!("card refused {why}"));
                self.own.card_error = Some(why);
            }
        }
    }

    /// The picture behind one's card in the profile (`.band`, half the
    /// card's size), with what chooses and removes it; only where a
    /// server in view takes one.
    pub(super) fn card_section(&self) -> Option<El> {
        self.card_limits()?;
        let th = &self.th;
        let drawn = (150.0, 48.0);
        // What the server in view holds, else the copy kept here, else
        // what is worn or the key's own picture (`app.cardPicture`).
        let key = self.active.clone().unwrap_or_default();
        let me = self.me_on(&key);
        let own_card = self.own.card_of(&self.self_in_view().id);
        let held = self.server(&key).is_some_and(|s| {
            s.has("card")
                && s.state
                    .as_ref()
                    .is_some_and(|st| st.me.id == me && st.me.card.is_some())
        });
        let has_picture = held || own_card.is_some();
        // With none chosen, the band is what stands in for one: said, so
        // that it is not taken for a picture set.
        let stand_in = (!has_picture).then(|| {
            let worn = self
                .server(&key)
                .and_then(|s| s.state.as_ref())
                .is_some_and(|st| st.me.id == me && st.me.skin.is_some());
            t(if worn {
                "native.card.worn"
            } else {
                "native.card.fromKey"
            })
        });
        let band = match own_card {
            Some(p) if !held => el()
                .w(drawn.0)
                .h(drawn.1)
                .fill(th.surface_rail)
                .pixels_fit(p, SurfaceFit::Fill),
            _ => self.card_picture(&key, &me, drawn),
        };
        // The buttons stand level with the band and as tall as it; what
        // is said under the band does not move them.
        let mut line = row()
            .items_start()
            .gap(S2)
            .child(
                col()
                    .gap(2.0)
                    .child(
                        el().key("set-card-band")
                            .w(drawn.0)
                            .h(drawn.1)
                            .radius(RADIUS_S)
                            .clip_rounded(RADIUS_S)
                            .fill(th.surface_rail)
                            .child(band),
                    )
                    .children(stand_in.map(|said| {
                        parts::small(said, th.text_3)
                            .key("set-card-default")
                            .w(drawn.0)
                            .truncate()
                    })),
            )
            .child(
                parts::btn(
                    "set-card-choose",
                    t("settings.card.choose"),
                    Kind::Plain,
                    th,
                )
                .h(drawn.1)
                .on_press_tx(|this: &mut Client, tx| this.choose_card(tx)),
            );
        if has_picture {
            line = line.child(
                parts::btn("set-card-remove", t("common.remove"), Kind::Quiet, th)
                    .h(drawn.1)
                    .on_press(|this: &mut Client| {
                        this.own.card_error = None;
                        let who = this.self_in_view().id.clone();
                        this.send(Cmd::SetCard { who, data: None });
                    }),
            );
        }
        Some(
            col()
                .key("set-card")
                .gap(S3)
                .child(parts::heading(t("settings.card.title"), th))
                .child(line)
                .child(parts::hint(
                    t(if has_picture {
                        "settings.card.hintSet"
                    } else {
                        "settings.card.hint"
                    }),
                    th,
                ))
                .children(
                    self.own
                        .card_error
                        .clone()
                        .map(|why| parts::error_text(why, th).key("set-card-error")),
                ),
        )
    }

    /// One's own picture in the profile: what the server in view has, else
    /// the one kept here (`app.picture`).
    pub(super) fn own_face(&self) -> Option<Pixels> {
        self.active
            .as_ref()
            .and_then(|key| self.face(key, &self.me_on(key)))
            .or_else(|| self.own.avatar_of(&self.self_in_view().id))
    }

    /// The picture of a server, as its settings show it beside what
    /// chooses it: at most 120 by 64, in its shape (`.server-icon`).
    pub(super) fn server_icon_preview(&self, key: &str) -> Option<El> {
        let hash = self.server(key)?.state.as_ref()?.server.icon.clone()?;
        let p = self.picture(Wanted::Avatar {
            server: key.to_owned(),
            hash,
        })?;
        let (w, h) = p.size();
        if w == 0 || h == 0 {
            return None;
        }
        let scale = (120.0 / w as f32).min(64.0 / h as f32).min(1.0);
        Some(
            el().key("dlg-icon-preview")
                .w((w as f32 * scale).round().max(1.0))
                .h((h as f32 * scale).round().max(1.0))
                .radius(RADIUS_S)
                .clip_rounded(RADIUS_S)
                .pixels_fit(&p, SurfaceFit::Fill),
        )
    }
}

// --------------------------------------------------- resting on someone

/// How long the pointer rests on someone before their card opens, and how
/// long it may be on its way from them to their card (`REST_MS`,
/// `LEAVE_MS`), in seconds of Rune's clock.
pub const REST: f64 = 0.4;
pub const LEAVE: f64 = 0.24;

/// The pointer on people (`people.rest`, `leave`, `stay`): one for the
/// whole window, whatever the lists hold. It holds whom the pointer rests
/// on and when their card opens, when a card that only passed by goes,
/// and whether the pointer is on that card; one wake of the window is
/// asked for at a time.
#[derive(Default)]
pub struct Rest {
    opening: Option<(Opening, f64)>,
    closing: Option<f64>,
    /// The pointer is on the card, or on the way between it and its
    /// person.
    on_card: bool,
    on_way: bool,
    /// When the wake asked for last comes: none is asked before it did.
    woken_at: f64,
}

/// Someone the pointer rests on: their server, who, and the key of what
/// it rests on, which their card will stand beside.
#[derive(Debug, Clone, PartialEq)]
pub struct Opening {
    pub server: String,
    pub user: String,
    pub anchor: String,
}

/// What the window does with what the pointer did, once its time came.
#[derive(Debug, PartialEq)]
pub enum Due {
    Open(Opening),
    Close,
}

impl Rest {
    /// The pointer came to rest on someone, at `now`. `open` is the card
    /// that is open: whether it stands by this, and whether it was asked
    /// for (pinned); `busy` a menu is open, which passing over someone
    /// does not open a card under.
    pub fn enter(&mut self, who: Opening, now: f64, open: Option<(bool, bool)>, busy: bool) {
        if let Some((true, _)) = open {
            self.closing = None;
            return;
        }
        if busy || matches!(open, Some((_, true))) {
            return;
        }
        self.opening = Some((who, now + REST));
    }

    /// The pointer left a person, or their card, at `now`. `passing`: a
    /// card that only passed by is open.
    pub fn leave(&mut self, now: f64, passing: bool) {
        self.opening = None;
        self.closing = None;
        if passing && !self.on_card && !self.on_way {
            self.closing = Some(now + LEAVE);
        }
    }

    /// The pointer is on the card (`way`: on the way to it), or no longer.
    pub fn on_card(&mut self, way: bool, over: bool, now: f64, passing: bool) {
        if way {
            self.on_way = over;
        } else {
            self.on_card = over;
        }
        if over {
            self.closing = None;
        } else {
            self.leave(now, passing);
        }
    }

    /// Whatever is under way stops: a card was asked for, or put away.
    pub fn stop(&mut self) {
        self.opening = None;
        self.closing = None;
        self.on_card = false;
        self.on_way = false;
    }

    /// What is due at `now`.
    pub fn due(&mut self, now: f64) -> Option<Due> {
        if self.opening.as_ref().is_some_and(|(_, at)| *at <= now) {
            let (who, _) = self.opening.take()?;
            self.closing = None;
            return Some(Due::Open(who));
        }
        if self.closing.is_some_and(|at| at <= now) {
            self.closing = None;
            return Some(Due::Close);
        }
        None
    }

    /// How long until the window should be woken for what is to come;
    /// `None` where nothing is, or a wake is asked for already.
    pub fn wake(&mut self, now: f64) -> Option<std::time::Duration> {
        let next = [self.opening.as_ref().map(|(_, at)| *at), self.closing]
            .into_iter()
            .flatten()
            .fold(f64::INFINITY, f64::min);
        // A thousandth of slack for the sum of two floats.
        if !next.is_finite() || (self.woken_at > now + 0.001 && self.woken_at <= next + 0.001) {
            return None;
        }
        self.woken_at = next;
        Some(std::time::Duration::from_secs_f64(
            (next - now).clamp(0.0, 1.0),
        ))
    }
}

impl Client {
    /// The pointer came onto someone (`anchor`, the key of what it is on)
    /// or left them.
    pub(super) fn rest_on(
        &mut self,
        server: &str,
        user: &str,
        anchor: &str,
        over: bool,
        tx: &mut Tx,
    ) {
        let now = tx.clock();
        if over {
            let open = self
                .card
                .as_ref()
                .map(|c| (c.anchor_key() == Some(anchor), c.pinned));
            let busy = self.menu.is_some() || self.dialog.is_some();
            self.rest.enter(
                Opening {
                    server: server.to_owned(),
                    user: user.to_owned(),
                    anchor: anchor.to_owned(),
                },
                now,
                open,
                busy,
            );
        } else {
            let passing = self.card.as_ref().is_some_and(|c| !c.pinned);
            self.rest.leave(now, passing);
        }
        self.rest_wake(tx);
    }

    /// The pointer came onto a card that is open, or the way to it, or
    /// left it.
    fn rest_on_card(&mut self, way: bool, over: bool, tx: &mut Tx) {
        let passing = self.card.as_ref().is_some_and(|c| !c.pinned);
        self.rest.on_card(way, over, tx.clock(), passing);
        self.rest_wake(tx);
    }

    fn rest_wake(&mut self, tx: &mut Tx) {
        if let Some(after) = self.rest.wake(tx.clock()) {
            tx.wake_after(after);
        }
    }

    /// What the pointer's rest made due: a card opens, or one that passed
    /// by goes. Says whether anything changed.
    pub(super) fn rest_due(&mut self, tx: &mut Tx) -> bool {
        let changed = match self.rest.due(tx.clock()) {
            Some(Due::Open(who)) => {
                // A card asked for meanwhile stays, and a menu is not
                // opened under.
                if self.card.as_ref().is_some_and(|c| c.pinned)
                    || self.menu.is_some()
                    || self.dialog.is_some()
                {
                    false
                } else {
                    self.open_card_as(&who.server, &who.user, CardAnchor::Key(who.anchor), false);
                    true
                }
            }
            Some(Due::Close) => {
                let passing = self.card.as_ref().is_some_and(|c| !c.pinned);
                if passing {
                    self.trace(|| "card passed".into());
                    self.card = None;
                }
                passing
            }
            None => false,
        };
        self.rest_wake(tx);
        changed
    }

    /// Something was done in a card that only passed by: it stays now, and
    /// what it says of when they were last active is asked for.
    pub(super) fn pin_card(&mut self) {
        let Some(card) = self.card.as_mut().filter(|c| !c.pinned) else {
            return;
        };
        card.pinned = true;
        let (key, user) = (card.server.clone(), card.user.clone());
        self.rest.stop();
        self.ask_presence(&key, &user);
    }

    /// Whether the card open stands by `anchor`, and was asked for.
    pub(super) fn card_by(&self, anchor: &str) -> Option<bool> {
        self.card
            .as_ref()
            .filter(|c| c.anchor_key() == Some(anchor))
            .map(|c| c.pinned)
    }
}

/// Makes `el`, which shows `user` of `server` under the key `anchor`,
/// a person the pointer can rest on (`use:person` with `hover`).
pub fn rests(el: El, server: &str, user: &str, anchor: &str) -> El {
    let (server, user, anchor) = (server.to_owned(), user.to_owned(), anchor.to_owned());
    el.on_hover_change(move |s: &mut Client, over, tx| {
        s.rest_on(&server, &user, &anchor, over, tx);
    })
}

// ------------------------------------------------------------- the arrow

/// How far the arrow reaches out of the card (`ARROW`).
pub const ARROW: f32 = 8.0;

/// Which edge of a card faces its person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

/// How far a card stands from its person (`GAP` of `PersonCard`), the
/// arrow in between.
pub const CARD_GAP: f32 = 12.0;
/// How wide a card is.
pub const CARD_WIDTH: f32 = 300.0;
/// How far a card stays from the window's sides (`EDGE`).
const CARD_EDGE: f32 = 8.0;

/// Which side of its person `a` (`[x, y, w, h]` in the window) a card
/// `width` wide stands on in a window `window_w` wide, as `placeCard` of
/// `PersonCard` places it: to the right where there is room, else to the
/// left, else below. Below is Rune's to turn into above where there is no
/// room below and there is above, as the web client does, and Rune keeps
/// it inside the window's sides as the web's `fit` does.
pub fn card_side(a: [f32; 4], width: f32, window_w: f32) -> rune::Side {
    let [ax, _, aw, _] = a;
    if !(ax.is_finite() && aw.is_finite() && width.is_finite() && window_w.is_finite()) {
        return rune::Side::Right;
    }
    if ax + aw + CARD_GAP + width + CARD_EDGE <= window_w {
        rune::Side::Right
    } else if ax - CARD_GAP - width - CARD_EDGE >= 0.0 {
        rune::Side::Left
    } else {
        rune::Side::Bottom
    }
}

/// What lies between a card and its person (`reach` of `PersonCard`): the
/// edge of the card that faces them, how far off they are, where along
/// that edge they are and for how long, and where the arrow stands, if
/// there is one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reach {
    pub edge: Edge,
    pub room: f32,
    pub from: f32,
    pub span: f32,
    pub arrow: Option<f32>,
}

/// Where a card `b` stands to its person `a` (both `[x, y, w, h]` in the
/// window), with corners of `radius`: the arrow points at their middle,
/// also where the window pushed the card along; it keeps off the round
/// corners, and is left out where the card could not get clear of them.
pub fn reach(a: [f32; 4], b: [f32; 4], radius: f32) -> Option<Reach> {
    if a.iter().chain(b.iter()).any(|n| !n.is_finite()) {
        return None;
    }
    let [ax, ay, aw, ah] = a;
    let [bx, by, bw, bh] = b;
    let (edge, room) = if bx >= ax + aw {
        (Edge::Left, bx - (ax + aw))
    } else if bx + bw <= ax {
        (Edge::Right, ax - (bx + bw))
    } else if by >= ay + ah {
        (Edge::Top, by - (ay + ah))
    } else if by + bh <= ay {
        (Edge::Bottom, ay - (by + bh))
    } else {
        return None;
    };
    let beside = matches!(edge, Edge::Left | Edge::Right);
    let length = if beside { bh } else { bw };
    let start = if beside { ay - by } else { ax - bx };
    let size = if beside { ah } else { aw };
    let from = start.max(0.0);
    let span = length.min(start + size) - from;
    if room <= 0.0 || span <= 0.0 {
        return None;
    }
    let middle = start + size / 2.0;
    let corner = radius + ARROW;
    let pointed = room >= ARROW && (0.0..=length).contains(&middle) && length >= 2.0 * corner;
    Some(Reach {
        edge,
        room,
        from,
        span,
        arrow: pointed.then(|| middle.clamp(corner, length - corner)),
    })
}

impl Card {
    /// The key of what the card stands by.
    pub fn anchor_key(&self) -> Option<&str> {
        match &self.anchor {
            CardAnchor::Key(k) => Some(k),
            CardAnchor::Rect(_) => None,
        }
    }
}

impl Client {
    /// The card (`float`, keyed `person-card`) with the arrow that points
    /// at its person, and, while it only passes by, the way between them,
    /// which is the card's for the pointer: on its way over, it has not
    /// left. Only drawn: the pointer goes through the arrow.
    pub(super) fn dress_card(&self, float: El, card: &Card, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let anchor = card.anchor_key().unwrap_or("card-at");
        let reach = cx
            .window_layout(anchor)
            .zip(cx.window_layout("person-card"))
            .and_then(|(a, b)| reach(a, b, RADIUS));
        let mut out = el().key("person-card-by");
        let Some(r) = reach else {
            return out.child(float);
        };
        let size = cx.layout_size("person-card").unwrap_or([300.0, 0.0]);
        if let Some(at) = r.arrow {
            // Half a square on its corner, 8 points out: the card covers
            // the other half.
            let side = ARROW * std::f32::consts::SQRT_2;
            let (x, y) = match r.edge {
                Edge::Left => (0.0, at),
                Edge::Right => (size[0], at),
                Edge::Top => (at, 0.0),
                Edge::Bottom => (at, size[1]),
            };
            out = out.child(
                el().key("card-arrow")
                    .absolute(x - side / 2.0, y - side / 2.0)
                    .size(side, side)
                    .fill(th.surface)
                    .border(1.0, th.line())
                    .rotate(std::f32::consts::FRAC_PI_4),
            );
        }
        out = out.child(float);
        if !card.pinned {
            let (x, y, w, h) = match r.edge {
                Edge::Left => (-r.room, r.from, r.room, r.span),
                Edge::Right => (size[0], r.from, r.room, r.span),
                Edge::Top => (r.from, -r.room, r.span, r.room),
                Edge::Bottom => (r.from, size[1], r.span, r.room),
            };
            out = out.child(
                el().key("card-way")
                    .absolute(x, y)
                    .size(w, h)
                    .on_hover_change(|s: &mut Client, over, tx| s.rest_on_card(true, over, tx)),
            );
        }
        out
    }

    /// The hover of the card itself.
    pub(super) fn card_hover(float: El) -> El {
        float.on_hover_change(|s: &mut Client, over, tx| s.rest_on_card(false, over, tx))
    }

    /// The settings open on the profile (one's own card asks for them).
    pub(super) fn open_profile(&mut self, tx: &mut Tx) {
        self.card = None;
        self.last_settings_tab = super::settings::Tab::Profile;
        let dialog = super::settings::SettingsDialog::new(self);
        self.open(Dialog::Settings(dialog), tx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_cut_to_a_wide_band_as_the_web_client_cuts_it() {
        // Too high: cut to 2:1 about its middle, made 900 wide, within 512.
        let c = card_cut(2000, 2000, 1536, 512, CARD_WIDE).unwrap();
        assert_eq!((c.sx, c.sy, c.sw, c.sh), (0, 500, 2000, 1000));
        assert_eq!((c.dw, c.dh), (900, 450));
        // Too wide: cut to 4:1.
        let c = card_cut(5000, 500, 1536, 512, CARD_WIDE).unwrap();
        assert_eq!((c.sx, c.sy, c.sw, c.sh), (1500, 0, 2000, 500));
        assert_eq!((c.dw, c.dh), (900, 225));
        // In shape and small: as it is.
        let c = card_cut(300, 100, 1536, 512, CARD_WIDE).unwrap();
        assert_eq!((c.sw, c.sh, c.dw, c.dh), (300, 100, 300, 100));
        // A server that takes less: made smaller to its height.
        let c = card_cut(1200, 600, 1536, 200, CARD_WIDE).unwrap();
        assert_eq!((c.dw, c.dh), (400, 200));
        // What no band can be made of.
        assert_eq!(card_cut(1, 1, 1536, 512, CARD_WIDE), None);
        assert_eq!(card_cut(0, 10, 1536, 512, CARD_WIDE), None);
        assert_eq!(card_cut(100, 100, 0, 512, CARD_WIDE), None);
        assert_eq!(
            card_cut(u32::MAX, u32::MAX, 1536, 512, CARD_WIDE).map(|c| c.dw <= 1536),
            Some(true)
        );
        // Whatever it is, what comes out is in shape and within bounds.
        for (w, h) in [(3, 1), (7, 3), (999, 1), (1, 999), (4097, 13), (640, 481)] {
            if let Some(c) = card_cut(w, h, 1536, 512, CARD_WIDE) {
                assert!(c.dw <= 1536 && c.dh <= 512, "{w}x{h}: {c:?}");
                assert!(c.dw >= c.dh * 2 && c.dw <= c.dh * 4, "{w}x{h}: {c:?}");
                assert!(c.sx + c.sw <= w && c.sy + c.sh <= h, "{w}x{h}: {c:?}");
            }
        }
        assert!(fits_card(400, 100, 1536, 512));
        assert!(!fits_card(500, 100, 1536, 512));
        assert!(!fits_card(300, 200, 1536, 512));
        assert!(!fits_card(2000, 600, 1536, 512));
    }

    fn encoded(w: u32, h: u32, format: image::ImageFormat) -> Vec<u8> {
        let picture = image::RgbImage::from_fn(w, h, |x, y| {
            image::Rgb([
                (x * 7 % 256) as u8,
                (y * 13 % 256) as u8,
                ((x ^ y) % 256) as u8,
            ])
        });
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(picture)
            .write_to(&mut out, format)
            .unwrap();
        out.into_inner()
    }

    /// A gradient with some noise in it: heavy as a PNG, light as a JPEG.
    fn noisy(w: u32, h: u32) -> Vec<u8> {
        let mut seed = 7u32;
        let picture = image::RgbImage::from_fn(w, h, |x, y| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let n = ((seed >> 16) % 24) as u8;
            image::Rgb([(x * 200 / w) as u8 + n, (y * 200 / h) as u8 + n, 120u8 + n])
        });
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(picture)
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn a_card_is_made_within_what_the_servers_take() {
        use image::ImageFormat;
        // A square photo: a band of 900 by 450, no heavier than allowed.
        let made = make_card(
            &encoded(1200, 1200, ImageFormat::Jpeg),
            256 * 1024,
            1536,
            512,
        )
        .unwrap();
        let back = image::load_from_memory(&made).unwrap();
        assert_eq!((back.width(), back.height()), (900, 450));
        assert!(made.len() <= 256 * 1024);
        // A PNG stays one where it fits.
        let made = make_card(&encoded(600, 200, ImageFormat::Png), 256 * 1024, 1536, 512).unwrap();
        assert!(made.starts_with(b"\x89PNG"));
        // A noisy PNG too heavy for a small budget ends as a smaller JPEG.
        let png = noisy(1600, 800);
        assert!(png.len() > 256 * 1024);
        let made = make_card(&png, 64 * 1024, 1536, 512).unwrap();
        assert!(made.starts_with(b"\xff\xd8\xff") && made.len() <= 64 * 1024);
        // A GIF goes as it is, in shape, or not at all.
        let gif = encoded(300, 100, ImageFormat::Gif);
        assert_eq!(make_card(&gif, 256 * 1024, 1536, 512).unwrap(), gif);
        let square = encoded(100, 100, ImageFormat::Gif);
        assert!(make_card(&square, 256 * 1024, 1536, 512).is_err());
        assert!(make_card(&gif, 16, 1536, 512).is_err());
        // What is no picture, or one of another kind, or a band that
        // cannot be.
        assert!(make_card(b"hello", 256 * 1024, 1536, 512).is_err());
        assert!(make_card(b"RIFF\0\0\0\0WEBPVP8 ", 256 * 1024, 1536, 512).is_err());
        assert!(make_card(&encoded(1, 1, ImageFormat::Png), 256 * 1024, 1536, 512).is_err());
        // One that says it is larger than any picture is decoded is not.
        let mut huge = encoded(16, 16, ImageFormat::Png);
        huge[16..20].copy_from_slice(&100_000u32.to_be_bytes());
        huge[20..24].copy_from_slice(&50_000u32.to_be_bytes());
        assert!(make_card(&huge, 256 * 1024, 1536, 512).is_err());
    }

    fn who(anchor: &str) -> Opening {
        Opening {
            server: "s".into(),
            user: "u".into(),
            anchor: anchor.into(),
        }
    }

    #[test]
    fn a_card_opens_when_the_pointer_rests_and_goes_when_it_leaves() {
        let mut rest = Rest::default();
        // Passing over someone opens nothing; resting does.
        rest.enter(who("a"), 0.0, None, false);
        assert_eq!(
            rest.wake(0.0),
            Some(std::time::Duration::from_secs_f64(REST))
        );
        // One wake at a time, however often the pointer comes and goes.
        rest.enter(who("b"), 0.1, None, false);
        assert_eq!(rest.wake(0.1), None);
        assert_eq!(rest.due(0.4), None);
        assert!(rest.wake(0.4).is_some());
        assert_eq!(rest.due(0.5), Some(Due::Open(who("b"))));
        assert_eq!(rest.wake(0.5), None);
        // Leaving a card that passed by: it goes after a while, unless the
        // pointer reaches it, or comes back.
        rest.leave(1.0, true);
        rest.on_card(true, true, 1.1, true);
        assert_eq!(rest.due(2.0), None);
        rest.on_card(true, false, 2.0, true);
        rest.on_card(false, true, 2.0, true);
        assert_eq!(rest.due(3.0), None);
        rest.on_card(false, false, 3.0, true);
        assert!(rest.wake(3.0).is_some());
        assert_eq!(rest.due(3.0 + LEAVE), Some(Due::Close));
        rest.leave(4.0, true);
        rest.enter(who("b"), 4.1, Some((true, false)), false);
        assert_eq!(rest.due(5.0), None);
        // A card asked for, or a menu, is not opened over by passing by.
        rest.enter(who("c"), 6.0, Some((false, true)), false);
        rest.enter(who("d"), 6.0, None, true);
        assert_eq!(rest.due(7.0), None);
        // A card asked for does not go when the pointer leaves.
        rest.leave(8.0, false);
        assert_eq!(rest.due(9.0), None);
        assert_eq!(rest.wake(9.0), None);
    }

    /// Right where there is room, else left, else below: the web's order.
    #[test]
    fn a_card_stands_beside_its_person_else_below() {
        use rune::Side;
        let w = 1280.0;
        // A member of the list on the right: to their left.
        assert_eq!(
            card_side([1000.0, 100.0, 240.0, 40.0], 300.0, w),
            Side::Left
        );
        // A row on the left: to its right.
        assert_eq!(card_side([10.0, 100.0, 200.0, 40.0], 300.0, w), Side::Right);
        // Just room on the right (12 + 300 + 8).
        assert_eq!(card_side([320.0, 0.0, 640.0, 40.0], 300.0, w), Side::Right);
        // None on the right, just room on the left (300 + 12 + 8).
        assert_eq!(card_side([320.0, 0.0, 641.0, 40.0], 300.0, w), Side::Left);
        assert_eq!(card_side([319.0, 0.0, 642.0, 40.0], 300.0, w), Side::Bottom);
        // The width of the window taken by the person (a message's
        // author in a narrow window): below.
        assert_eq!(
            card_side([200.0, 300.0, 500.0, 20.0], 300.0, 720.0),
            Side::Bottom
        );
        assert_eq!(card_side([f32::NAN, 0.0, 1.0, 1.0], 300.0, w), Side::Right);
    }

    /// A person's row says to a screen reader, as the web's `person` does,
    /// that it opens something (`aria-haspopup`): a card where a press
    /// opens it, a menu where a press does something else; and whether it
    /// is open (`aria-expanded`). Read from the tree Rune hands AccessKit.
    #[test]
    fn a_persons_row_says_that_it_opens_a_card() {
        use crate::ui::parts::Reach as _;
        fn view(_: &(), _: &mut rune::Cx<()>) -> El {
            col()
                .child(
                    row()
                        .key("member-row")
                        .reachable()
                        .expanded(true)
                        .has_popup(rune::HasPopup::Dialog)
                        .child(rune::text("Olivia")),
                )
                .child(
                    row()
                        .key("dm-row")
                        .reachable()
                        .has_popup(rune::HasPopup::Menu)
                        .child(rune::text("Gus")),
                )
        }
        let spec = rune::AppSpec::new("person", (400.0, 200.0), || (), view);
        let mut rt = rune::App::new(spec).headless_runtime((400.0, 200.0), rune::Env::default());
        rt.frame(0.0);
        let tree = rt.accessibility_json();
        fn find<'a>(v: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
            if v["key"] == key {
                return Some(v);
            }
            v["children"].as_array()?.iter().find_map(|c| find(c, key))
        }
        let member = find(&tree, "member-row").expect("the row in the tree");
        assert_eq!(member["hasPopup"], "dialog", "{member}");
        let states = member["states"].as_array().cloned().unwrap_or_default();
        assert!(states.contains(&"expanded".into()), "{member}");
        let dm = find(&tree, "dm-row").expect("the row in the tree");
        assert_eq!(dm["hasPopup"], "menu", "{dm}");
    }

    #[test]
    fn the_arrow_points_at_the_middle_of_the_person() {
        // A row on the left, the card to its right: the arrow on the
        // card's left edge, at the row's middle.
        let r = reach(
            [10.0, 200.0, 200.0, 40.0],
            [222.0, 150.0, 300.0, 400.0],
            12.0,
        )
        .unwrap();
        assert_eq!(r.edge, Edge::Left);
        assert_eq!(r.room, 12.0);
        assert_eq!((r.from, r.span), (50.0, 40.0));
        assert_eq!(r.arrow, Some(70.0));
        // Flipped to the left of its person.
        let r = reach(
            [800.0, 100.0, 200.0, 40.0],
            [488.0, 100.0, 300.0, 400.0],
            12.0,
        )
        .unwrap();
        assert_eq!(r.edge, Edge::Right);
        // Pushed along so that the person is by a corner: the arrow keeps
        // off it.
        let r = reach(
            [10.0, 100.0, 200.0, 40.0],
            [222.0, 105.0, 300.0, 400.0],
            12.0,
        )
        .unwrap();
        assert_eq!(r.arrow, Some(20.0));
        // Their middle past the card's end: no arrow, the way still there.
        let r = reach([10.0, 0.0, 200.0, 40.0], [222.0, 30.0, 300.0, 400.0], 12.0).unwrap();
        assert_eq!(r.arrow, None);
        assert_eq!((r.from, r.span), (0.0, 10.0));
        // Over its person, or of no size: nothing between them.
        assert_eq!(
            reach([10.0, 0.0, 200.0, 40.0], [100.0, 10.0, 300.0, 400.0], 12.0),
            None
        );
        assert_eq!(
            reach([f32::NAN, 0.0, 1.0, 1.0], [5.0, 0.0, 1.0, 1.0], 12.0),
            None
        );
    }
}
