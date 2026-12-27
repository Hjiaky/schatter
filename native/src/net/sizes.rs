//! In which size a picture comes and goes (feature `simulcast`). What is
//! watched is asked for as large as its place has use for, as small as this
//! person's line needs, or as they chose (`schatter_core::layers`); what is
//! sent of a screen or a camera is a large one and a small one beside it,
//! each only while someone looks at it.

use schatter_core::layers::Choice;
use schatter_core::voice::Link as Measured;
use schatter_core::wire::{Layer, Video};
use schatter_share::Small;

use super::*;

/// What a client sends of a picture in several sizes: two encoders, however
/// many a server knows of.
const SENT: [Layer; 2] = [Layer::Low, Layer::High];
/// What the small ones take, as in the web client (`lib/layers.ts`).
const SMALL_SCREEN: u32 = 500_000;
const SMALL_SCREEN_FPS: u32 = 15;
const SMALL_CAMERA: u32 = 150_000;
/// What a large one is worth sending with, where that is less than a third
/// of what it may take (Chromium's least for 1080 and 720 lines).
const LEAST_SCREEN: u32 = 800_000;
const LEAST_CAMERA: u32 = 600_000;
/// How many lines a camera's small one has.
const CAMERA_LINES: u32 = 180;

fn key_of(kind: Video, user: &str) -> String {
    match kind {
        Video::Screen => user.to_owned(),
        Video::Camera => camera::camera_key(user),
    }
}

/// Whether a small one that takes `small` is made beside the large one,
/// out of `bits` that go through now and `most` that ever may. On a line too
/// short for both it makes way, and who asked for it is passed the large
/// one, as without sizes: a thumbnail somewhere is not to take the sharp
/// picture from everyone else. It comes back with a fifth of room to spare.
fn has_room(was: bool, bits: u32, small: u32, least: u32, most: u32) -> bool {
    let need = small.saturating_add(least.min(most / 3));
    let need = if was { need } else { need / 5 * 6 };
    bits >= need.min(most)
}

impl Share {
    /// Whether it is the camera's.
    fn films(&self) -> bool {
        self.options.target.starts_with(schatter_share::CAMERA)
    }

    /// Which sizes of it are looked at, as the server says it.
    pub(super) fn beside(&mut self, wanted: &[Layer]) {
        self.small = wanted.contains(&Layer::Low);
        self.how.large = !self.small || wanted.iter().any(|l| *l != Layer::Low);
        let plan = self.rate.tick(Instant::now());
        self.steer(plan);
    }

    /// Shares the bits of a plan out between the two sizes: the small one
    /// takes what it needs, never more than half where both are sent, and
    /// none where that leaves too little for the large one ([`has_room`]).
    pub(super) fn share_out(&mut self, bits: u32) {
        let (small, least) = if self.films() {
            (SMALL_CAMERA, LEAST_CAMERA)
        } else {
            (SMALL_SCREEN, LEAST_SCREEN)
        };
        self.room = has_room(self.room, bits, small, least, self.ceiling);
        let made = self.small && (self.room || !self.how.large);
        self.how.small = made.then(|| {
            let (part, most, fps) = if self.films() {
                let lines = self.how.max.1.max(CAMERA_LINES + 1);
                ((CAMERA_LINES, lines), SMALL_CAMERA, self.how.fps)
            } else {
                ((1, 2), SMALL_SCREEN, self.how.fps.min(SMALL_SCREEN_FPS))
            };
            Small {
                part,
                fps,
                bitrate: most.min(if self.how.large { bits / 2 } else { bits }),
            }
        });
        let beside = self.how.small.map_or(0, |small| small.bitrate);
        self.how.bitrate = bits - if self.how.large { beside } else { 0 };
    }

    pub(super) fn whole_small_picture(&self) {
        if let Some(running) = &self.running {
            running.whole_small_picture();
        }
    }
}

impl Worker {
    /// Whether the server of the call passes on one of several sizes.
    fn sizes_on(&self) -> bool {
        let conn = self.call.as_ref().and_then(|c| self.conns.get(&c.server));
        conn.is_some_and(|c| c.has("simulcast"))
    }

    /// The request that starts sharing the screen, or starts it again.
    pub(super) fn ask_screen(&self, server: &Key) -> Request {
        let several = self.conns.get(server).is_some_and(|c| c.has("simulcast"));
        Request::ScreenStart {
            audio: self.share_options.sound,
            title: None,
            layers: if several { SENT.to_vec() } else { Vec::new() },
        }
    }

    /// The same of the camera: one of few lines is sent as it is.
    pub(super) fn ask_camera_as(&self) -> Request {
        let several = self.sizes_on() && self.camera_options.height > CAMERA_LINES;
        Request::CameraStart {
            layers: if several { SENT.to_vec() } else { Vec::new() },
        }
    }

    /// The request to watch someone's picture, or to stop.
    pub(super) fn ask_watch(&mut self, kind: Video, user: &str, on: bool) -> Request {
        let key = key_of(kind, user);
        if !on {
            self.sizes.end(&key);
        }
        let several = on && self.sizes_on();
        let layer = several.then(|| self.sizes.begin(&key, kind, user, Instant::now()));
        let user = user.to_owned();
        match kind {
            Video::Screen if layer.is_none() => Request::ScreenWatch { user, watch: on },
            _ => Request::Watch {
                user,
                kind,
                on,
                layer,
            },
        }
    }

    fn ask_size(&mut self, key: &str) {
        let now = Instant::now();
        if let Some((user, kind, layer)) = self.sizes.asks(key, now)
            && let Some(server) = self.call.as_ref().map(|c| c.server.clone())
        {
            self.trace(|| format!("size of {} asked {layer:?}", crate::ui::cut_id(key)));
            let watch = Request::Watch {
                user,
                kind,
                on: true,
                layer: Some(layer),
            };
            self.send_to(&server, |handle| async move {
                let _ = handle.request(watch).await;
            });
        }
        if let Some(seen) = self.sizes.news(key, now) {
            let key = key.to_owned();
            self.tell(Update::Size { key, seen });
        }
    }

    pub(super) fn size_chosen(&mut self, key: &str, choice: Choice) {
        self.sizes.choose(key, choice);
        self.ask_size(key);
    }

    /// The server says what this client is sent now.
    pub(super) fn layer_shown(&mut self, kind: Video, user: &str, layer: Layer, all: &[Layer]) {
        let key = key_of(kind, user);
        self.sizes.shown(&key, layer, all);
        self.trace(|| format!("size of {} is {layer:?}", crate::ui::cut_id(&key)));
        self.ask_size(&key);
    }

    /// Once a second: what the line did, and how large the pictures are
    /// drawn now.
    pub(super) fn line_measured(&mut self, link: &Measured) {
        if self.sizes.is_empty() {
            return;
        }
        let now = Instant::now();
        if self.sizes.measured(now, link.lost_in, link.rtt_ms) {
            self.trace(|| "the line carries something else".into());
        }
        for key in self.sizes.keys() {
            if let Some(height) = self.stage.drawn(&key) {
                self.sizes.place(&key, height as f32);
            }
            self.ask_size(&key);
        }
    }

    /// Which sizes of this person's screen or camera anyone looks at.
    pub(super) fn layers_wanted(&mut self, kind: Video, layers: &[Layer]) {
        self.trace(|| format!("wanted of the {kind:?}: {layers:?}"));
        let Some(call) = &mut self.call else { return };
        let share = match kind {
            Video::Screen => {
                call.screen_wanted = layers.to_vec();
                call.share.as_mut()
            }
            Video::Camera => {
                call.camera_wanted = layers.to_vec();
                self.camera.as_mut().map(|lens| lens.share_mut())
            }
        };
        if let Some(share) = share {
            share.beside(layers);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_one_makes_way_on_a_line_too_short_for_both() {
        let text = |was, bits| has_room(was, bits, SMALL_SCREEN, LEAST_SCREEN, 4_000_000);
        assert!(text(true, 4_000_000));
        assert!(text(true, 1_300_000));
        assert!(!text(true, 1_200_000));
        assert!(!text(false, 1_400_000), "back without room to spare");
        assert!(text(false, 1_600_000));
        // What may take little has its small one when all of it goes through.
        for most in [50_000, 350_000, 500_000, 1_000_000] {
            assert!(has_room(false, most, SMALL_CAMERA, LEAST_CAMERA, most));
            assert!(has_room(false, most, SMALL_SCREEN, LEAST_SCREEN, most));
        }
        assert!(!has_room(true, 0, u32::MAX, u32::MAX, u32::MAX));
    }

    /// Its thread may be in the middle of a picture when a share ends: that
    /// one stood in the voice panel from then on.
    #[test]
    fn a_share_that_ended_shows_its_owner_nothing_more() {
        let options = ShareOptions::default();
        let live = Arc::new(AtomicBool::new(true));
        let share = Share {
            running: None,
            token: Arc::new(()),
            rate: Rate::new(Instant::now(), 1_000_000, 30, false, false, None),
            how: How::default(),
            ceiling: 1_000_000,
            fps: 30,
            options,
            behind: Behind::default(),
            small: false,
            room: true,
            live: live.clone(),
        };
        let stage = Stage::default();
        let late = || {
            let picture = schatter_share::Picture {
                width: 2,
                height: 2,
                bgra: vec![0; 16],
            };
            stage.show(OWN_SCREEN, picture, &live)
        };
        assert!(late());
        share.pause(true);
        stage.remove(OWN_SCREEN);
        assert!(!late(), "while it waits for another call");
        share.pause(false);
        assert!(late());
        drop(share);
        stage.remove(OWN_SCREEN);
        assert!(!late());
        assert!(stage.newest(OWN_SCREEN).is_none());
    }
}
