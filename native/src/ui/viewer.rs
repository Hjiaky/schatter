//! The picture viewer (`Lightbox.svelte`, its arithmetic `zoom.ts`): a
//! picture of a message large, over the whole window, on black. It fits
//! the window at first; it is zoomed with the buttons, the keys (+, −, 0),
//! the wheel and a double click, and moved by dragging once it is larger
//! than the window. The other pictures of the same message are a step to
//! either side (the arrows, ← and →). It is saved from here, opened in the
//! browser where it is on a server, and closed with Escape, the button or
//! a click beside it.
//!
//! The whole picture is fetched (or, for an ephemeral message, decoded
//! from what came) when it is shown, and kept as the window keeps
//! pictures (`Pictures`): the first to go when room is short. Until it is
//! there, its thumbnail stands in its place at the size its sender gave.

use rune::{
    Cursor, Cx, Drag, El, Key as Pressed, KeyEvent, Phase, SurfaceFit, Tx, WheelEvent, col, el,
    row, text,
};

use super::i18n::{t, tp};
use super::icons::icon;
use super::parts::{self, Named, small};
use super::theme::*;
use super::{Client, Dialog, cut};
use crate::fetch::Wanted;
use crate::net::Key;

// ------------------------------------------------------- the arithmetic

/// Where a picture of natural size `w` × `h` stands in a stage of
/// `sw` × `sh`: drawn `scale` times its size, its top left at (`x`, `y`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub scale: f32,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// The picture's natural size.
    pub w: f32,
    pub h: f32,
    /// The stage's.
    pub sw: f32,
    pub sh: f32,
}

/// The most a picture is enlarged: eight times its own pixels.
pub const MAX_SCALE: f32 = 8.0;
/// One step of the buttons and keys.
pub const STEP: f32 = 1.25;

fn finite(n: f32, or: f32) -> f32 {
    if n.is_finite() { n } else { or }
}

impl Frame {
    fn usable(&self) -> bool {
        [self.w, self.h, self.sw, self.sh]
            .iter()
            .all(|n| n.is_finite() && *n > 0.0)
    }

    /// The scale at which the whole picture fits; a small one is not
    /// blown up.
    pub fn fit_scale(&self) -> f32 {
        if !self.usable() {
            return 1.0;
        }
        1f32.min(self.sw / self.w).min(self.sh / self.h)
    }

    pub fn clamp_scale(&self, scale: f32) -> f32 {
        let lo = self.fit_scale();
        finite(scale, lo).clamp(lo, MAX_SCALE.max(lo))
    }

    /// Keeps the picture where it can be found: a side smaller than the
    /// stage is centred, a larger one covers it edge to edge and cannot be
    /// pulled away from it.
    pub fn clamp(&self, v: View) -> View {
        let scale = self.clamp_scale(v.scale);
        let axis = |at: f32, size: f32, stage: f32| {
            let drawn = size * scale;
            if !drawn.is_finite() || !stage.is_finite() {
                return 0.0;
            }
            if drawn <= stage {
                (stage - drawn) / 2.0
            } else {
                finite(at, 0.0).clamp(stage - drawn, 0.0)
            }
        };
        View {
            scale,
            x: axis(v.x, self.w, self.sw),
            y: axis(v.y, self.h, self.sh),
        }
    }

    /// The whole picture, centred.
    pub fn fit(&self) -> View {
        self.clamp(View {
            scale: self.fit_scale(),
            x: 0.0,
            y: 0.0,
        })
    }

    /// Scaled to `scale`, the point (`px`, `py`) of the stage staying over
    /// the same spot of the picture.
    pub fn zoom_to(&self, v: View, scale: f32, px: f32, py: f32) -> View {
        let next = self.clamp_scale(scale);
        let k = next / if v.scale > 0.0 { v.scale } else { next };
        let (px, py) = (finite(px, 0.0), finite(py, 0.0));
        self.clamp(View {
            scale: next,
            x: px - (px - v.x) * k,
            y: py - (py - v.y) * k,
        })
    }

    pub fn zoom_by(&self, v: View, factor: f32, px: f32, py: f32) -> View {
        self.zoom_to(v, v.scale * finite(factor, 1.0), px, py)
    }

    /// Moved by (`dx`, `dy`), as far as the picture can go.
    pub fn pan_by(&self, v: View, dx: f32, dy: f32) -> View {
        self.clamp(View {
            scale: v.scale,
            x: v.x + finite(dx, 0.0),
            y: v.y + finite(dy, 0.0),
        })
    }

    /// Whether it is larger than its fit, so that it can be moved.
    pub fn zoomed_in(&self, v: View) -> bool {
        v.scale > self.fit_scale() * 1.001
    }

    /// A double click: from the fit to the picture's own pixels (twice
    /// that for one that fits at its own size), around the point clicked;
    /// from anything larger back to the fit.
    pub fn toggle_at(&self, v: View, px: f32, py: f32) -> View {
        if self.zoomed_in(v) {
            return self.fit();
        }
        let fit = self.fit_scale();
        self.zoom_to(v, if fit < 0.999 { 1.0 } else { fit * 2.0 }, px, py)
    }
}

/// How much one turn of the wheel scales. Rune gives how far the content
/// would move, down positive (the browser's `deltaY` the other way round);
/// a pinch on a trackpad comes with Ctrl, in finer steps.
pub fn wheel_factor(dy: f32, pinch: bool) -> f32 {
    let d = finite(-dy, 0.0).clamp(-400.0, 400.0);
    (-d * if pinch { 0.01 } else { 0.002 }).exp()
}

// ------------------------------------------------------- the viewer

/// How a picture of the viewer, or a film shown large, is saved.
#[derive(Clone, Debug)]
pub enum Save {
    /// A file on the server, checked against its hash as it comes.
    File {
        server: Key,
        hash: String,
        size: u64,
    },
    /// What came of an ephemeral message, looked up when it is saved.
    Eph {
        server: Key,
        id: String,
        author: String,
        file: usize,
    },
}

/// A picture the viewer can show.
#[derive(Clone, Debug)]
pub struct ViewPic {
    pub whole: Wanted,
    /// A small version, shown while the whole one comes.
    pub preview: Option<Wanted>,
    pub name: String,
    pub size: u64,
    /// The size its sender gave, for the stand-in: it may be wrong.
    pub given: Option<(u32, u32)>,
    pub save: Save,
}

/// The largest side a size given by a sender is taken as, for the
/// stand-in alone.
const MAX_GIVEN: u32 = 1 << 16;

/// A size a sender gave, if it is one a picture can have.
pub fn given(w: Option<u32>, h: Option<u32>) -> Option<(u32, u32)> {
    match (w, h) {
        (Some(w), Some(h)) if (1..=MAX_GIVEN).contains(&w) && (1..=MAX_GIVEN).contains(&h) => {
            Some((w, h))
        }
        _ => None,
    }
}

/// The viewer, open.
pub struct Viewer {
    pub pictures: Vec<ViewPic>,
    pub at: usize,
    /// Moved or zoomed by hand; `None`: fitted to the stage.
    view: Option<View>,
    /// The view a drag started from.
    dragged: Option<View>,
    /// The stage's size, as it was last laid out.
    stage: (f32, f32),
    /// The picture it was opened from: the keys go back to it when the
    /// viewer is closed, as the web's `Lightbox` gives focus back.
    pub opener: Option<String>,
}

/// Pictures one viewer steps through, at most: a message names twenty
/// files at most, and an ephemeral one fewer.
const MAX_PICTURES: usize = 32;

impl Viewer {
    pub fn new(mut pictures: Vec<ViewPic>, at: usize) -> Option<Viewer> {
        pictures.truncate(MAX_PICTURES);
        if pictures.is_empty() {
            return None;
        }
        Some(Viewer {
            at: at.min(pictures.len() - 1),
            pictures,
            view: None,
            dragged: None,
            stage: (0.0, 0.0),
            opener: None,
        })
    }

    /// Opened from the element with this key.
    pub fn from(mut self, key: String) -> Self {
        self.opener = Some(key);
        self
    }

    pub fn shown(&self) -> Option<&ViewPic> {
        self.pictures.get(self.at)
    }

    /// Whether its pictures are an ephemeral message's.
    pub fn ephemeral(&self) -> bool {
        self.pictures
            .iter()
            .any(|p| matches!(p.whole, Wanted::Eph { .. }))
    }

    /// One picture on, or back; at either end it stays.
    pub fn step(&mut self, by: isize) {
        let next = self.at.checked_add_signed(by);
        if let Some(next) = next.filter(|n| *n < self.pictures.len()) {
            self.at = next;
            self.view = None;
            self.dragged = None;
        }
    }

    fn frame(&self, natural: Option<(u32, u32)>) -> Option<Frame> {
        let (w, h) = natural?;
        let frame = Frame {
            w: w as f32,
            h: h as f32,
            sw: self.stage.0,
            sh: self.stage.1,
        };
        frame.usable().then_some(frame)
    }

    fn view_in(&self, frame: Frame) -> View {
        match self.view {
            Some(v) => frame.clamp(v),
            None => frame.fit(),
        }
    }

    /// Shows `next`: kept as moved by hand only while it is larger than
    /// the fit, so that a new stage size fits it again otherwise.
    fn show(&mut self, frame: Frame, next: View) {
        self.view = frame.zoomed_in(next).then_some(next);
    }
}

impl Client {
    /// The size the picture shown is laid out at: its own once it is
    /// here, else what its sender gave, else its thumbnail's.
    fn natural(&self, p: &ViewPic) -> Option<(u32, u32)> {
        self.picture_source(&p.whole)
            .or(p.given)
            .or_else(|| p.preview.as_ref().and_then(|w| self.picture_source(w)))
    }

    /// The viewer's frame for what it shows now.
    fn viewer_frame(&self) -> Option<(Frame, View)> {
        let Some(Dialog::Picture(v)) = &self.dialog else {
            return None;
        };
        let frame = v.frame(self.natural(v.shown()?))?;
        Some((frame, v.view_in(frame)))
    }

    /// Zooms around the middle of the stage, by `factor`; `None`: back to
    /// the fit.
    fn viewer_zoom(&mut self, factor: Option<f32>) {
        let Some((frame, view)) = self.viewer_frame() else {
            return;
        };
        if let Some(Dialog::Picture(v)) = &mut self.dialog {
            match factor {
                Some(f) => {
                    let next = frame.zoom_by(view, f, frame.sw / 2.0, frame.sh / 2.0);
                    v.show(frame, next);
                }
                None => v.view = None,
            }
        }
    }

    /// The viewer's keys: ← → step, + − zoom, 0 fits. Escape is the
    /// window's, which closes what is open.
    pub(super) fn viewer_key(&mut self, e: &KeyEvent) -> bool {
        if !matches!(self.dialog, Some(Dialog::Picture(_))) || e.mods.cmd || e.mods.alt {
            return false;
        }
        match &e.key {
            Pressed::Left | Pressed::Right => {
                if let Some(Dialog::Picture(v)) = &mut self.dialog {
                    v.step(if matches!(e.key, Pressed::Left) {
                        -1
                    } else {
                        1
                    });
                }
            }
            Pressed::Text(s) => match s.as_str() {
                "+" | "=" => self.viewer_zoom(Some(STEP)),
                "-" | "_" | "−" => self.viewer_zoom(Some(1.0 / STEP)),
                "0" => self.viewer_zoom(None),
                _ => return false,
            },
            _ => return false,
        }
        self.trace(|| match &self.dialog {
            Some(Dialog::Picture(v)) => format!(
                "viewer {} {}",
                v.at,
                self.viewer_frame()
                    .map_or(100, |(_, view)| (view.scale * 100.0).round() as i64)
            ),
            _ => String::new(),
        });
        true
    }

    /// Saves the picture shown, where the person says.
    fn viewer_save(&mut self, tx: &mut Tx) {
        let Some(Dialog::Picture(v)) = &self.dialog else {
            return;
        };
        let Some(p) = v.shown() else { return };
        let (save, name) = (p.save.clone(), p.name.clone());
        self.save_as(save, name, tx);
    }

    /// Saves what `save` says as `name`, where the person says.
    pub(super) fn save_as(&mut self, save: Save, name: String, tx: &mut Tx) {
        match save {
            Save::File { server, hash, size } => self.save_file(server, hash, name, size, tx),
            Save::Eph {
                server,
                id,
                author,
                file,
            } => {
                if let Some(data) = self.eph_data(&server, &id, &author, file) {
                    self.save_eph(name, data, tx);
                }
            }
        }
    }

    /// Opens the picture shown in the system's picture viewer, from a copy
    /// fetched again, checked and kept in the program's folder
    /// ([`crate::net::Cmd::OpenPicture`]): what is on a server only; what
    /// only this window holds (a message that goes) is not written down.
    fn viewer_open(&mut self) {
        let Some(Dialog::Picture(v)) = &self.dialog else {
            return;
        };
        let Some(ViewPic {
            name,
            save: Save::File { server, hash, size },
            ..
        }) = v.shown()
        else {
            return;
        };
        let cmd = crate::net::Cmd::OpenPicture {
            server: server.clone(),
            hash: hash.clone(),
            name: name.clone(),
            size: *size,
        };
        self.trace(|| "viewer open".to_owned());
        self.send(cmd);
    }

    /// The viewer, over the whole window.
    pub(super) fn viewer_view(&self, v: &Viewer, _cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let Some(p) = v.shown() else {
            return el();
        };
        let natural = self.natural(p);
        let frame = v.frame(natural);
        let view = frame.map(|f| v.view_in(f));
        let zoomed = matches!((frame, view), (Some(f), Some(v)) if f.zoomed_in(v));
        let whole = self.picture(p.whole.clone());
        let failed = whole.is_none() && self.picture_failed(&p.whole);
        let shown = whole
            .clone()
            .or_else(|| p.preview.as_ref().and_then(|w| self.picture(w.clone())));
        let count = v.pictures.len();
        let on_media = th.on_media;
        let tool = |key: &str, name: &str, words: String| {
            parts::icon_btn_c(key.to_owned(), name, on_media, th)
                .hover_fill(on_media.alpha(0.14))
                .named(words)
        };

        // `header`: its name and size, where it is among the others; the
        // tools.
        let mut facts = super::chat::size(p.size);
        if count > 1 {
            facts.push_str(" · ");
            facts.push_str(&tp(
                "chat.viewer.position",
                &[
                    ("index", &(v.at + 1).to_string()),
                    ("count", &count.to_string()),
                ],
            ));
        }
        let scale = view.map_or(100, |v| (v.scale * 100.0).round() as i64);
        let mut out_btn = tool("viewer-out", "minus", t("chat.viewer.zoomOut"));
        out_btn = if zoomed {
            out_btn.on_press(|s: &mut Client| s.viewer_zoom(Some(1.0 / STEP)))
        } else {
            out_btn.disabled(true).opacity(0.4).cursor(Cursor::Default)
        };
        let mut tools = row()
            .center_y()
            .gap(S1)
            .child(out_btn)
            .child(
                row()
                    .key("viewer-scale")
                    .role("button")
                    .focusable(true)
                    .press_on_return()
                    .center()
                    .min_w(4.5 * FS_S)
                    .h(H_ICON)
                    .px(S2)
                    .radius(RADIUS_S)
                    .hover_fill(on_media.alpha(0.14))
                    .cursor(Cursor::Pointer)
                    .named(t("chat.viewer.fit"))
                    .on_press(|s: &mut Client| s.viewer_zoom(None))
                    .child(small(
                        tp("chat.viewer.scale", &[("percent", &scale.to_string())]),
                        on_media,
                    )),
            )
            .child(
                tool("viewer-in", "plus", t("chat.viewer.zoomIn"))
                    .on_press(|s: &mut Client| s.viewer_zoom(Some(STEP))),
            )
            .child(
                tool(
                    "viewer-download",
                    "download",
                    tp("chat.file.download", &[("name", &p.name)]),
                )
                .on_press_tx(|s: &mut Client, tx| s.viewer_save(tx)),
            );
        if matches!(p.save, Save::File { .. }) {
            tools = tools.child(
                // native: the web's hands the browser an address with this
                // member's file key in it; this opens a checked copy kept
                // here, and no address leaves the program.
                tool("viewer-external", "external", t("native.viewer.open"))
                    .help(t("native.viewer.openHint"))
                    .on_press(|s: &mut Client| s.viewer_open()),
            );
        }
        tools = tools.child(
            tool("viewer-close", "x", t("common.close"))
                .on_press_tx(|s: &mut Client, tx| s.close(tx)),
        );
        let header = row()
            .center_y()
            .gap(S3)
            .py(S2)
            .pl(S4)
            .pr(S2)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .child(
                        text(cut(&p.name, 200))
                            .font(weight(TEXT_M, MEDIUM))
                            .color(on_media)
                            .truncate(),
                    )
                    .child(small(facts, on_media.alpha(0.72))),
            )
            .child(tools);

        // The stage: the picture, moved and scaled; what it says while it
        // comes; the turns to either side.
        let mut stage = el()
            .key("viewer-stage")
            .grow(1.0)
            .min_h(0.0)
            .w_full()
            .clip_rounded(0.0)
            .on_layout(|s: &mut Client, rect: [f32; 4]| {
                if let Some(Dialog::Picture(v)) = &mut s.dialog {
                    let size = (rect[2], rect[3]);
                    if size.0.is_finite() && size.1.is_finite() && size != v.stage {
                        v.stage = size;
                    }
                }
            })
            // A press beside the picture closes, as a tap does on the web.
            .on_background_press_tx(|s: &mut Client, tx| s.close(tx))
            .on_wheel(|s: &mut Client, e: WheelEvent, _tx| {
                let Some((frame, view)) = s.viewer_frame() else {
                    return true;
                };
                let next = frame.zoom_by(view, wheel_factor(e.dy, e.mods.ctrl), e.x, e.y);
                if let Some(Dialog::Picture(v)) = &mut s.dialog {
                    v.show(frame, next);
                }
                true
            });
        if let (Some(f), Some(view), Some(pixels)) = (frame, view, &shown) {
            let drag = move |s: &mut Client, d: &mut Drag, _tx: &mut Tx| {
                let Some((frame, view)) = s.viewer_frame() else {
                    return;
                };
                let Some(Dialog::Picture(v)) = &mut s.dialog else {
                    return;
                };
                match d.phase {
                    Phase::Down => v.dragged = Some(view),
                    Phase::Move => {
                        if let Some(from) = v.dragged.filter(|_| frame.zoomed_in(view)) {
                            let next = frame.pan_by(from, d.dx, d.dy);
                            v.show(frame, next);
                        }
                    }
                    _ => v.dragged = None,
                }
            };
            stage = stage.child(
                el().key("viewer-picture")
                    // Zoomed, moved and stepped at once, as on the web: a
                    // spring would trail the pointer.
                    .instant_changes()
                    .pin(Some(view.x), Some(view.y), None, None)
                    .size(f.w * view.scale, f.h * view.scale)
                    .pixels_fit(pixels, SurfaceFit::Fill)
                    .cursor(if zoomed {
                        Cursor::Grab
                    } else {
                        Cursor::Default
                    })
                    .on_background_press(|_: &mut Client| {})
                    .on_double_press_tx(|s: &mut Client, tx| {
                        let Some((frame, view)) = s.viewer_frame() else {
                            return;
                        };
                        // Where on the stage: the picture's own point, placed.
                        let (px, py) = tx
                            .press_point()
                            .map_or((frame.sw / 2.0, frame.sh / 2.0), |p| {
                                (view.x + p.x, view.y + p.y)
                            });
                        let next = frame.toggle_at(view, px, py);
                        if let Some(Dialog::Picture(v)) = &mut s.dialog {
                            v.show(frame, next);
                        }
                    })
                    .on_drag(drag),
            );
        }
        let status = if failed {
            Some(t("core.picture.notRead"))
        } else if whole.is_none() {
            Some(t("chat.loading"))
        } else {
            None
        };
        if let Some(status) = status {
            stage = stage.child(
                row()
                    .pin(Some(0.0), None, Some(0.0), Some(S4))
                    .justify_center()
                    .child(small(status, on_media)),
            );
        }
        if count > 1 {
            let turn = |key: &str, name: &str, words: String, by: isize, there: bool| {
                let b = row()
                    .key(key.to_owned())
                    .role("button")
                    .center()
                    .size(H_CONTROL, H_CONTROL)
                    .radius(H_CONTROL / 2.0)
                    .fill(th.media_scrim)
                    .cursor(Cursor::Pointer)
                    .named(words)
                    .child(icon(name, 22.0, on_media));
                if there {
                    b.focusable(true)
                        .press_on_return()
                        .on_press(move |s: &mut Client| {
                            if let Some(Dialog::Picture(v)) = &mut s.dialog {
                                v.step(by);
                            }
                        })
                } else {
                    // At the end: not there, and nothing to press.
                    b.opacity(0.0).disabled(true)
                }
            };
            let middle = (v.stage.1 - H_CONTROL) / 2.0;
            stage = stage
                .child(
                    turn(
                        "viewer-previous",
                        "left",
                        t("chat.viewer.previous"),
                        -1,
                        v.at > 0,
                    )
                    .pin(Some(S3), Some(middle.max(0.0)), None, None),
                )
                .child(
                    turn(
                        "viewer-next",
                        "right",
                        t("chat.viewer.next"),
                        1,
                        v.at + 1 < count,
                    )
                    .pin(None, Some(middle.max(0.0)), Some(S3), None),
                );
        }
        col()
            .key("viewer")
            .label(cut(&p.name, 200))
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .fill(th.media.alpha(0.92))
            .modal_tx(false, |s: &mut Client, tx| s.close(tx))
            .child(header)
            .child(stage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const B: Frame = Frame {
        w: 2000.0,
        h: 1000.0,
        sw: 1000.0,
        sh: 800.0,
    };

    #[test]
    fn a_picture_fits_its_stage_and_a_small_one_is_not_blown_up() {
        assert_eq!(B.fit_scale(), 0.5);
        let fit = B.fit();
        assert_eq!((fit.x, fit.y), (0.0, 150.0));
        let small = Frame {
            w: 100.0,
            h: 50.0,
            ..B
        };
        assert_eq!(small.fit_scale(), 1.0);
        assert_eq!(
            small.fit(),
            View {
                scale: 1.0,
                x: 450.0,
                y: 375.0
            }
        );
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer_and_stays_in_bounds() {
        let fit = B.fit();
        let v = B.zoom_to(fit, 1.0, 500.0, 400.0);
        assert_eq!(v.scale, 1.0);
        // The middle of the picture stays in the middle of the stage.
        assert_eq!((v.x, v.y), (-500.0, -100.0));
        // No further than eight times, no smaller than the fit.
        assert_eq!(B.zoom_by(v, 1000.0, 0.0, 0.0).scale, MAX_SCALE);
        assert_eq!(B.zoom_by(v, 0.0001, 0.0, 0.0), fit);
        // Dragged far away, it is held edge to edge.
        let far = B.pan_by(v, 1e9, -1e9);
        assert_eq!((far.x, far.y), (0.0, -200.0));
        assert!(B.zoomed_in(v) && !B.zoomed_in(fit));
    }

    #[test]
    fn a_double_click_goes_to_its_own_pixels_and_back() {
        let fit = B.fit();
        let v = B.toggle_at(fit, 500.0, 400.0);
        assert_eq!(v.scale, 1.0);
        assert_eq!(B.toggle_at(v, 10.0, 10.0), fit);
        // One that fits at its own size goes to twice that.
        let small = Frame {
            w: 100.0,
            h: 50.0,
            ..B
        };
        assert_eq!(small.toggle_at(small.fit(), 500.0, 400.0).scale, 2.0);
    }

    #[test]
    fn numbers_that_are_no_numbers_change_nothing_and_panic_nowhere() {
        let fit = B.fit();
        for n in [
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::MAX,
            -f32::MAX,
        ] {
            for v in [
                B.zoom_by(fit, n, n, n),
                B.pan_by(fit, n, n),
                B.zoom_to(fit, n, 0.0, 0.0),
                B.clamp(View {
                    scale: n,
                    x: n,
                    y: n,
                }),
            ] {
                assert!(
                    v.scale.is_finite() && v.x.is_finite() && v.y.is_finite(),
                    "{v:?}"
                );
                assert!(v.scale >= B.fit_scale() && v.scale <= MAX_SCALE);
            }
            assert!(wheel_factor(n, false).is_finite());
        }
        // A frame of nothing: shown at its size, nowhere in particular.
        let none = Frame {
            w: 0.0,
            h: f32::NAN,
            sw: 0.0,
            sh: 0.0,
        };
        assert_eq!(none.fit_scale(), 1.0);
    }

    #[test]
    fn the_wheel_zooms_in_when_turned_away_and_by_little_steps() {
        assert!(wheel_factor(100.0, false) > 1.0);
        assert!(wheel_factor(-100.0, false) < 1.0);
        assert_eq!(wheel_factor(1e9, false), wheel_factor(400.0, false));
        assert!(wheel_factor(10.0, true) > wheel_factor(10.0, false));
    }

    fn pic(n: usize) -> ViewPic {
        ViewPic {
            whole: Wanted::Original {
                server: "s".into(),
                hash: format!("{n:064}"),
                name: format!("{n}.png"),
            },
            preview: None,
            name: format!("{n}.png"),
            size: 1,
            given: None,
            save: Save::File {
                server: "s".into(),
                hash: format!("{n:064}"),
                size: 1,
            },
        }
    }

    #[test]
    fn the_viewer_steps_within_its_pictures_and_holds_few() {
        assert!(Viewer::new(Vec::new(), 0).is_none());
        let mut v = Viewer::new((0..100).map(pic).collect(), 500).unwrap();
        assert_eq!(v.pictures.len(), MAX_PICTURES);
        assert_eq!(v.at, MAX_PICTURES - 1);
        v.step(1);
        assert_eq!(v.at, MAX_PICTURES - 1);
        v.step(-1);
        assert_eq!(v.at, MAX_PICTURES - 2);
        let mut first = Viewer::new(vec![pic(0), pic(1)], 0).unwrap();
        first.step(-1);
        assert_eq!(first.at, 0);
    }

    #[test]
    fn a_size_a_sender_gave_is_taken_only_where_a_picture_can_have_it() {
        assert_eq!(given(Some(640), Some(480)), Some((640, 480)));
        assert_eq!(given(Some(0), Some(480)), None);
        assert_eq!(given(Some(u32::MAX), Some(480)), None);
        assert_eq!(given(None, Some(480)), None);
    }
}
