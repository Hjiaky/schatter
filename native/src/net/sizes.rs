//! In which size a picture comes and goes (feature `simulcast`). What is
//! watched is asked for as large as its place has use for, as small as this
//! person's line needs, or as they chose (`schatter_core::layers`); what is
//! sent of a screen or a camera is a large one and a small one beside it,
//! each only while someone looks at it.

use schatter_core::layers::{Choice, Line, ask, for_height};
use schatter_core::voice::Link as Measured;
use schatter_core::wire::{Layer, Video};
use schatter_share::Small;

use super::*;

/// Why a picture is smaller than its place has use for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// This person's own line is slow.
    Line,
    /// The large one does not arrive from who sends it.
    Sender,
}

/// What the window is told of a watched picture's size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SizeSeen {
    /// It comes in several: there is something to choose.
    pub several: bool,
    pub choice: Choice,
    pub why: Option<Why>,
}

/// What a client sends of a picture in several sizes: two encoders, however
/// many a server knows of.
const SENT: [Layer; 2] = [Layer::Low, Layer::High];
/// What the small ones take, as in the web client (`lib/layers.ts`).
const SMALL_SCREEN: u32 = 500_000;
const SMALL_SCREEN_FPS: u32 = 15;
const SMALL_CAMERA: u32 = 150_000;
/// How many lines a camera's small one has.
const CAMERA_LINES: u32 = 180;

/// For how long a size that was asked for may be on its way before it is
/// said that it does not come.
const COMES_WITHIN: Duration = Duration::from_secs(5);
/// Choices kept: more people than one watches in an evening.
const MAX_CHOICES: usize = 256;

/// One picture that is watched.
struct One {
    kind: Video,
    user: String,
    fits: Layer,
    asked: Layer,
    asked_at: Instant,
    shown: Option<(Layer, Vec<Layer>)>,
    told: SizeSeen,
}

/// The pictures that are watched, by what the stage calls them.
#[derive(Default)]
pub(super) struct Sizes {
    line: Line,
    of: HashMap<String, One>,
    choices: HashMap<String, Choice>,
}

fn key_of(kind: Video, user: &str) -> String {
    match kind {
        Video::Screen => user.to_owned(),
        Video::Camera => camera::camera_key(user),
    }
}

impl Sizes {
    fn choice(&self, key: &str) -> Choice {
        self.choices.get(key).copied().unwrap_or_default()
    }

    /// Nothing is watched any more. What was chosen stays, for as long as
    /// the program runs.
    pub(super) fn clear(&mut self) {
        self.of.clear();
        self.line = Line::default();
    }

    /// The size to ask for as it begins to be watched.
    fn begin(&mut self, kind: Video, user: &str, now: Instant) -> Layer {
        let key = key_of(kind, user);
        // Its place is drawn only after this: guessed until then, as the
        // stage will lay it out.
        let screens = self.of.values().any(|one| one.kind == Video::Screen);
        let fits = match (kind, self.of.len()) {
            (Video::Screen, _) => Layer::High,
            _ if screens => Layer::Low,
            (Video::Camera, 0) => Layer::High,
            (Video::Camera, 1..=3) => Layer::Mid,
            (Video::Camera, _) => Layer::Low,
        };
        let asked = ask(kind, self.choice(&key), fits, self.line.most());
        let one = One {
            kind,
            user: user.to_owned(),
            fits,
            asked,
            asked_at: now,
            shown: None,
            told: SizeSeen::default(),
        };
        self.of.insert(key, one);
        asked
    }

    pub(super) fn end(&mut self, kind: Video, user: &str) {
        self.of.remove(&key_of(kind, user));
    }

    /// Whether a picture is to be asked for in another size now, and which.
    fn asks(&mut self, key: &str, now: Instant) -> Option<Layer> {
        let choice = self.choice(key);
        let most = self.line.most();
        let one = self.of.get_mut(key)?;
        let layer = ask(one.kind, choice, one.fits, most);
        if layer == one.asked {
            return None;
        }
        (one.asked, one.asked_at) = (layer, now);
        Some(layer)
    }

    /// What the window is to be told of a picture, where that is news.
    fn news(&mut self, key: &str, now: Instant) -> Option<SizeSeen> {
        let choice = self.choice(key);
        let one = self.of.get_mut(key)?;
        let seen = SizeSeen {
            several: one.shown.as_ref().is_some_and(|(_, all)| all.len() > 1),
            choice,
            why: one.why(choice, now),
        };
        (seen != one.told).then(|| {
            one.told = seen;
            seen
        })
    }
}

impl One {
    fn why(&self, choice: Choice, now: Instant) -> Option<Why> {
        let (layer, all) = self.shown.as_ref()?;
        if choice == Choice::Small {
            return None;
        }
        let fits = if choice == Choice::Large {
            Layer::High
        } else {
            self.fits
        };
        // What there is of that size: it, or the next larger.
        let due = all.iter().filter(|l| **l >= fits).min().unwrap_or(layer);
        if layer >= due {
            return None;
        }
        if choice == Choice::Auto && self.asked < fits {
            return Some(Why::Line);
        }
        let late = now.saturating_duration_since(self.asked_at) >= COMES_WITHIN;
        late.then_some(Why::Sender)
    }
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
    /// takes what it needs, and never more than half where both are sent.
    pub(super) fn share_out(&mut self, bits: u32) {
        self.how.small = self.small.then(|| {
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
        if !on {
            self.sizes.end(kind, user);
        }
        let layer = (on && self.sizes_on()).then(|| self.sizes.begin(kind, user, Instant::now()));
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
        if let Some(layer) = self.sizes.asks(key, now)
            && let Some(one) = self.sizes.of.get(key)
            && let Some(server) = self.call.as_ref().map(|c| c.server.clone())
        {
            self.trace(|| format!("size of {} asked {layer:?}", crate::ui::cut_id(key)));
            let (user, kind) = (one.user.clone(), one.kind);
            let on = true;
            let layer = Some(layer);
            self.send_to(&server, |handle| async move {
                let watch = Request::Watch {
                    user,
                    kind,
                    on,
                    layer,
                };
                let _ = handle.request(watch).await;
            });
        }
        if let Some(seen) = self.sizes.news(key, now) {
            let key = key.to_owned();
            self.tell(Update::Size { key, seen });
        }
    }

    pub(super) fn size_chosen(&mut self, key: &str, choice: Choice) {
        let choices = &mut self.sizes.choices;
        if choice == Choice::Auto {
            choices.remove(key);
        } else if choices.len() < MAX_CHOICES || choices.contains_key(key) {
            choices.insert(key.to_owned(), choice);
        }
        self.ask_size(key);
    }

    /// The server says what this client is sent now.
    pub(super) fn layer_shown(&mut self, kind: Video, user: &str, layer: Layer, all: &[Layer]) {
        let key = key_of(kind, user);
        let Some(one) = self.sizes.of.get_mut(&key) else {
            return;
        };
        one.shown = Some((layer, all.to_vec()));
        self.trace(|| format!("size of {} is {layer:?}", crate::ui::cut_id(&key)));
        self.ask_size(&key);
    }

    /// The server would not hear of another size just now: asked again a
    /// little later. `false` where it is not one it already sends.
    pub(super) fn size_refused(&mut self, user: &str) {
        for kind in [Video::Screen, Video::Camera] {
            if let Some(one) = self.sizes.of.get_mut(&key_of(kind, user))
                && let Some((layer, _)) = one.shown
            {
                one.asked = layer;
            }
        }
    }

    /// Once a second: what the line did, and how large the pictures are
    /// drawn now.
    pub(super) fn line_measured(&mut self, link: &Measured) {
        if self.sizes.of.is_empty() {
            return;
        }
        let line = &mut self.sizes.line;
        if line.read(Instant::now(), link.lost_in, link.rtt_ms) {
            let most = line.most();
            self.trace(|| format!("the line carries {most:?}"));
        }
        let keys: Vec<String> = self.sizes.of.keys().cloned().collect();
        for key in keys {
            if let Some(one) = self.sizes.of.get_mut(&key)
                && let Some(height) = self.stage.drawn(&key)
            {
                one.fits = for_height(one.kind, height as f32, Some(one.fits));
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
    fn a_picture_is_asked_for_as_its_place_and_the_choice_say() {
        let now = Instant::now();
        let mut sizes = Sizes::default();
        assert_eq!(sizes.begin(Video::Camera, "a", now), Layer::High);
        assert_eq!(sizes.begin(Video::Camera, "b", now), Layer::Mid);
        assert_eq!(sizes.begin(Video::Screen, "a", now), Layer::High);
        assert_eq!(sizes.begin(Video::Camera, "c", now), Layer::Low);
        // The screen and the camera of one person are two.
        assert_eq!(sizes.of.len(), 4);
        let key = key_of(Video::Camera, "a");
        assert_eq!(sizes.asks(&key, now), None, "asked for as it is");
        sizes.of.get_mut(&key).unwrap().fits = Layer::Low;
        assert_eq!(sizes.asks(&key, now), Some(Layer::Low));
        sizes.choices.insert(key.clone(), Choice::Large);
        assert_eq!(sizes.asks(&key, now), Some(Layer::High));
        assert_eq!(sizes.asks(&key, now), None);
        assert_eq!(sizes.asks("nobody", now), None);
    }

    #[test]
    fn a_picture_that_is_small_against_its_place_says_why() {
        let now = Instant::now();
        let later = now + COMES_WITHIN;
        let mut sizes = Sizes::default();
        sizes.begin(Video::Screen, "a", now);
        assert_eq!(sizes.news("a", now), None);
        let both = vec![Layer::Low, Layer::High];
        let one = sizes.of.get_mut("a").unwrap();
        one.shown = Some((Layer::High, both.clone()));
        let seen = sizes.news("a", now).unwrap();
        assert!(seen.several && seen.why.is_none());
        assert_eq!(sizes.news("a", now), None, "said once");
        // The small one although the large one was asked for: said once it
        // has had the time to come.
        let one = sizes.of.get_mut("a").unwrap();
        one.shown = Some((Layer::Low, both));
        assert_eq!(sizes.news("a", now), None);
        assert_eq!(sizes.news("a", later).unwrap().why, Some(Why::Sender));
        // Asked for because of the line.
        sizes.of.get_mut("a").unwrap().asked = Layer::Low;
        assert_eq!(sizes.news("a", later).unwrap().why, Some(Why::Line));
        // What one chose is no fault.
        sizes.choices.insert("a".into(), Choice::Small);
        assert_eq!(sizes.news("a", later).unwrap().why, None);
    }
}
