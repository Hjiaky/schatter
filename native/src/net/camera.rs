//! This person's camera, and the stills and pictures of the others'. The
//! same as a share of the screen in nearly all of it (`Share`), and beside
//! it: a camera is looked at by its owner before anything of it is encoded,
//! it shows everyone in the call a still every half minute, and it goes off
//! with the call.

use super::*;
use schatter_share::Trouble;

/// How the camera is captured and sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraOptions {
    /// Its id ([`schatter_share::cameras`]); empty for the first there is.
    pub device: String,
    /// 360, 720 or 1080 lines, as wide as 16:9 makes them.
    pub height: u32,
    pub fps: u32,
    /// Encoded by the graphics card, where it can.
    pub gpu: bool,
}

impl Default for CameraOptions {
    fn default() -> Self {
        Self {
            device: String::new(),
            height: 720,
            fps: 30,
            gpu: false,
        }
    }
}

/// What a server passes on of one camera where it does not say.
const SERVER_KBIT: u32 = 2500;

impl CameraOptions {
    /// Bits a second, from the web client's table (`CAMERA_MBIT`), held
    /// under what the server passes on.
    pub fn bitrate(&self, server_kbit: u32) -> u32 {
        let slow = self.fps <= 15;
        let kbit = match (self.height, slow) {
            (0..=360, true) => 350,
            (0..=360, false) => 500,
            (361..=720, true) => 1000,
            (361..=720, false) => 1500,
            (_, true) => 1700,
            (_, false) => 2500,
        };
        let server = if server_kbit == 0 {
            SERVER_KBIT
        } else {
            server_kbit
        };
        kbit.min(server / 10 * 9).max(50) * 1000
    }

    fn share(&self) -> ShareOptions {
        let height = self.height.clamp(180, 1080);
        ShareOptions {
            target: format!("{}{}", schatter_share::CAMERA, self.device),
            pointer: false,
            fps: self.fps.clamp(5, 30),
            max: (height * 16 / 9, height),
            mbit: 0,
            motion: true,
            sound: false,
            programs: None,
            gpu: self.gpu,
        }
    }
}

/// How often everyone in the call is shown a new still, and how many people
/// are shown one here.
const STILL_EVERY: Duration = Duration::from_secs(30);
/// A new still of one person is read this often at most, whatever comes.
const STILL_READ_EVERY: Duration = Duration::from_secs(1);

/// The camera while it runs, whether others see it or not.
pub(super) struct Lens {
    share: Share,
    options: CameraOptions,
    /// Set for the next picture to be made a still of as well.
    snap: Arc<AtomicBool>,
    snapped: Option<Instant>,
    /// Others see it: there are slots for it in the call.
    on_air: bool,
}

impl Lens {
    pub(super) fn share(&self) -> &Share {
        &self.share
    }

    pub(super) fn share_mut(&mut self) -> &mut Share {
        &mut self.share
    }
}

/// What a camera's taker hands on beside its pictures.
pub(super) struct LensTaker {
    pub(super) snap: Arc<AtomicBool>,
}

impl LensTaker {
    /// Its owner sees it as a mirror; the still is as the others see it.
    pub(super) fn look(
        &self,
        picture: schatter_share::Picture,
        side: &mpsc::Sender<Side>,
        stage: &Stage,
        live: &AtomicBool,
    ) {
        if self.snap.swap(false, Ordering::Relaxed)
            && let Some(jpeg) = crate::still::encode(&picture)
        {
            let _ = side.try_send(Side::Still(jpeg));
        }
        stage.show(OWN_CAMERA, mirrored(picture), live);
    }
}

fn mirrored(mut picture: schatter_share::Picture) -> schatter_share::Picture {
    let row = picture.width as usize * 4;
    if row > 0 {
        for row in picture.bgra.chunks_exact_mut(row) {
            row.as_chunks_mut::<4>().0.reverse();
        }
    }
    picture
}

/// What a camera failed with, in the person's language.
fn in_words(why: &str) -> String {
    crate::ui::i18n::t(match Trouble::of(why) {
        Trouble::None => "voice.camera.none",
        Trouble::Busy => "voice.camera.inUse",
        Trouble::Denied => "voice.camera.denied",
        Trouble::Lost => "voice.camera.lost",
        Trouble::Other => "voice.camera.failed",
    })
}

impl Worker {
    fn camera_ceiling(&self, options: &CameraOptions) -> u32 {
        let server = self.call.as_ref().map(|c| &c.server);
        let kbit = server
            .and_then(|s| self.conns.get(s))
            .map_or(0, |c| c.limits.camera_kbit);
        options.bitrate(kbit)
    }

    /// What of `bits` the way carries is the camera's, and what a share
    /// beside it may take: a third for the face, and no more than it wants.
    fn split(&self, bits: u64) -> (u64, u64) {
        let Some(lens) = self.camera.as_ref().filter(|l| l.on_air) else {
            return (0, bits);
        };
        if self.call.as_ref().is_none_or(|c| c.share.is_none()) {
            return (bits, bits);
        }
        let camera = (bits / 3).min(lens.share.rate.wanted());
        (camera, bits - camera)
    }

    /// The way to the server is now thought to carry `bits`.
    pub(super) fn estimated(&mut self, bits: u64) {
        let (camera, screen) = self.split(bits);
        let now = Instant::now();
        if let Some(call) = &mut self.call {
            call.estimate = Some(bits);
            if let Some(share) = &mut call.share {
                let plan = share.rate.estimate(now, screen);
                share.steer(plan);
            }
        }
        if let Some(lens) = self.camera.as_mut().filter(|l| l.on_air) {
            let plan = lens.share.rate.estimate(now, camera);
            lens.share.steer(plan);
        }
    }

    /// Tells the call how much all that is shown would take, for it to look
    /// for that much room.
    pub(super) fn want_room(&mut self) {
        let camera = self.camera.as_ref().filter(|l| l.on_air);
        let camera = camera.map_or(0, |l| l.share.rate.wanted());
        if let Some(call) = &self.call {
            let screen = call.share.as_ref().map_or(0, |s| s.rate.wanted());
            call.call.want_bitrate(camera + screen);
        }
    }

    /// Turns the camera on for its owner to look at, if it is not on.
    fn look(&mut self) {
        if self.camera.is_some() {
            return;
        }
        let options = self.camera_options.clone();
        let as_share = options.share();
        let ceiling = self.camera_ceiling(&options);
        let estimate = self.call.as_ref().and_then(|c| c.estimate);
        let rate = Rate::new(
            Instant::now(),
            ceiling,
            as_share.fps,
            true,
            false,
            estimate.map(|bits| self.split(bits).0.max(bits / 3)),
        );
        let snap = Arc::new(AtomicBool::new(false));
        let behind = self.call.as_ref().map(|c| c.call.camera_behind());
        let share = share_on_a_thread(
            self.side_tx.clone(),
            (rate, ceiling),
            as_share,
            VideoCodec::H264,
            (self.stage.clone(), self.store.clone()),
            Arc::new(std::sync::Mutex::new(behind.unwrap_or_default())),
            Some(LensTaker { snap: snap.clone() }),
        );
        self.trace(|| "camera looked at".into());
        self.camera = Some(Lens {
            share,
            options,
            snap,
            snapped: None,
            on_air: false,
        });
    }

    fn camera_off(&mut self) {
        if self.camera.take().is_some() {
            self.trace(|| "camera off".into());
        }
        self.stage.remove(OWN_CAMERA);
        self.camera_waits = None;
        self.want_room();
    }

    pub(super) fn camera_command(&mut self, cmd: CameraCmd) {
        match cmd {
            CameraCmd::List => {
                // Asking the system for its devices can take a moment.
                let updates = self.updates.clone();
                tokio::spawn(async move {
                    let found = tokio::task::spawn_blocking(schatter_share::cameras).await;
                    let _ = updates
                        .send(Update::Cameras(found.unwrap_or_default()))
                        .await;
                });
            }
            CameraCmd::Look(on) => {
                self.looking = on;
                if on {
                    self.look();
                } else if !self.want_camera {
                    self.camera_off();
                }
            }
            CameraCmd::Options(options) => self.film_with(options),
            CameraCmd::Show(on) => {
                self.want_camera = on;
                if on {
                    self.look();
                    self.ask_camera();
                } else {
                    let asked = self.call.as_mut().filter(|c| c.connected);
                    if let Some(call) = asked {
                        // Asked for here, so the end that follows is not
                        // the server's doing.
                        self.camera_stopping = call.camera;
                        let server = call.server.clone();
                        self.send_to(&server, |handle| async move {
                            let _ = handle.request(Request::CameraStop).await;
                        });
                    }
                    self.camera_off();
                    if self.looking {
                        self.look();
                    }
                }
                self.voice_status();
            }
            CameraCmd::Watch { user, on } => self.watch_camera(user, on),
        }
    }

    /// Asks the server for a slot, once there is a call that is up.
    pub(super) fn ask_camera(&mut self) {
        let Some(call) = self.call.as_ref().filter(|c| c.connected) else {
            return;
        };
        let server = call.server.clone();
        let start = self.ask_camera_as();
        self.send_to(&server, |handle| async move {
            let _ = handle.request(start).await;
        });
    }

    /// Another camera, size or rate was chosen: one that runs follows, in
    /// the slot it has.
    fn film_with(&mut self, options: CameraOptions) {
        if self.camera_options == options {
            return;
        }
        self.camera_options = options.clone();
        let Some(lens) = &self.camera else { return };
        // Opened anew for whatever the camera itself is told; an encoder
        // is told while it runs.
        let on_air = lens.on_air;
        let gpu_only = CameraOptions {
            gpu: options.gpu,
            ..lens.options.clone()
        } == options;
        if gpu_only {
            if let Some(lens) = &mut self.camera {
                lens.share.how.card = options.gpu;
                lens.share.tell();
                lens.options = options;
            }
            return;
        }
        self.camera = None;
        self.look();
        if on_air {
            self.on_air();
        }
        self.trace(|| "camera follows the settings".into());
    }

    /// What the camera shows goes into the call from here.
    fn on_air(&mut self) {
        let Some(call) = &mut self.call else { return };
        let ranked = self
            .conns
            .get(&call.server)
            .is_some_and(|c| c.has("codecs"));
        let codec = share_codec(ranked, call.camera_accepts, call.camera_offered);
        let behind = call.call.camera_behind();
        if let Some(lens) = &mut self.camera {
            *lens.share.behind.lock().unwrap_or_else(|e| e.into_inner()) = behind;
            lens.share.encode_in(codec);
            lens.share.beside(&call.camera_wanted);
            lens.share.pause(false);
            if let Some(running) = &lens.share.running {
                running.seen();
            }
            lens.on_air = true;
            // The next second that it runs makes a still.
            lens.snapped = None;
        }
        self.camera_waits = None;
        self.want_room();
        self.voice_status();
    }

    /// The call ended under a camera that is still wanted: it waits for the
    /// next one, and is not looked at meanwhile.
    pub(super) fn camera_waits_for_a_call(&mut self) {
        if !self.want_camera {
            if !self.looking {
                self.camera_off();
            }
            return;
        }
        if let Some(lens) = &mut self.camera {
            lens.on_air = false;
            lens.share.pause(true);
            self.camera_waits = Some(tokio::time::Instant::now() + PARK_FOR);
        }
    }

    /// No call came for it in time.
    pub(super) fn camera_waited(&mut self) {
        self.want_camera = false;
        self.camera_off();
        self.voice_status();
    }

    pub(super) fn camera_event(&mut self, event: VoiceEvent) {
        let Some(call) = &mut self.call else { return };
        match event {
            // A slot nobody here asked for: the camera is the person's to
            // turn on. Nothing is captured, and the server is told to take
            // the slot back.
            VoiceEvent::CameraReady { .. } if !self.want_camera => {
                let server = call.server.clone();
                self.send_to(&server, |handle| async move {
                    let _ = handle.request(Request::CameraStop).await;
                });
            }
            VoiceEvent::CameraReady { first } => {
                call.camera = true;
                call.camera_offered = first;
                self.look();
                self.on_air();
                self.trace(|| "camera on".into());
            }
            VoiceEvent::CameraEnded => {
                call.camera = false;
                if taken_away(&mut self.want_camera, &mut self.camera_stopping) {
                    self.camera_off();
                }
                self.trace(|| "camera ended".into());
                self.voice_status();
            }
            VoiceEvent::CameraKeyframeWanted => {
                if let Some(lens) = &self.camera {
                    lens.share.whole_picture();
                }
            }
            _ => {}
        }
    }

    /// The server refused our camera: said in its words.
    pub(super) fn camera_refused(&mut self, message: &str) {
        self.want_camera = false;
        self.camera_off();
        if !message.trim().is_empty() {
            self.tell(Update::Notice(message.to_owned()));
        }
        self.voice_status();
    }

    /// Someone watching cannot show what our camera is sent in.
    pub(super) fn camera_codecs(&mut self, accepts: &[String]) {
        let Some(call) = &mut self.call else { return };
        let now = call.camera_accepts.and(Codecs::named(accepts));
        let (Some(codec), true) = (now.best(), now != call.camera_accepts) else {
            return;
        };
        call.camera_accepts = now;
        if let Some(lens) = &mut self.camera
            && lens.share.encode_in(codec)
        {
            self.trace(|| format!("camera codec {codec:?}"));
        }
    }

    /// Whether `token` is that of the camera that runs.
    pub(super) fn is_camera(&self, token: &Arc<()>) -> bool {
        self.camera
            .as_ref()
            .is_some_and(|l| Arc::ptr_eq(&l.share.token, token))
    }

    pub(super) fn camera_failed(&mut self, why: &str) {
        self.trace(|| format!("camera failed: {why}"));
        let was_wanted = std::mem::take(&mut self.want_camera);
        self.camera_off();
        // Until it is asked for again: it is not tried in a loop.
        self.looking = false;
        self.tell(Update::CameraTrouble(in_words(why)));
        if was_wanted && let Some(call) = self.call.as_mut().filter(|c| c.connected) {
            self.camera_stopping = call.camera;
            let server = call.server.clone();
            self.send_to(&server, |handle| async move {
                let _ = handle.request(Request::CameraStop).await;
            });
        }
        self.voice_status();
    }

    pub(super) fn camera_side(&mut self, side: Side) {
        match side {
            Side::Filmed(codec, frame) => {
                if self.camera.as_ref().is_some_and(|l| l.on_air)
                    && let Some(call) = self.call.as_ref().filter(|c| c.camera)
                {
                    call.call.send_camera(codec, &frame);
                }
            }
            Side::Still(jpeg) => {
                let server = self.call.as_ref().filter(|c| c.camera);
                if let Some(data) = schatter_core::wire::write_still(&jpeg)
                    && let Some(server) = server.map(|c| c.server.clone())
                {
                    self.trace(|| format!("still of {} bytes", jpeg.len()));
                    self.send_to(&server, |handle| async move {
                        let _ = handle.request(Request::CameraSnap { data }).await;
                    });
                }
            }
            Side::CameraSent(sent) => {
                let Some(lens) = &mut self.camera else { return };
                let share = &mut lens.share;
                share.rate.sent(sent.bytes.saturating_mul(8), sent.skipped);
                share.rate.worked(work_on_one(&sent));
                let plan = share.rate.tick(Instant::now());
                share.steer(plan);
                if lens.on_air && lens.snapped.is_none_or(|at| at.elapsed() >= STILL_EVERY) {
                    lens.snapped = Some(Instant::now());
                    lens.snap.store(true, Ordering::Relaxed);
                }
                if self.trace {
                    println!(
                        "TRACE camera {}x{} pictures={} skipped={} kbit={} codec={:?}",
                        sent.width,
                        sent.height,
                        sent.pictures,
                        sent.skipped,
                        sent.bytes * 8 / 1000,
                        sent.codec,
                    );
                }
            }
            _ => {}
        }
    }

    fn watch_camera(&mut self, user: String, on: bool) {
        let source = Source::Camera(user.clone());
        let watch = self.ask_watch(Video::Camera, &user, on);
        if let Some(call) = &mut self.call {
            let server = call.server.clone();
            // The server keeps the track while the camera is on: what comes
            // on it is taken again, or not looked at any more.
            for track in call.tracks.values_mut().filter(|t| t.source == source) {
                track.live.store(false, Ordering::Relaxed);
                track.decoder = None;
                track.gap = false;
                if on {
                    track.live = Arc::new(AtomicBool::new(true));
                    track.asked_keyframe = None;
                }
            }
            self.send_to(&server, |handle| async move {
                let _ = handle.request(watch).await;
            });
        }
        if !on {
            self.stage.remove(&camera_key(&user));
        }
    }

    /// Whether `server` is the one whose call this client is in, or on its
    /// way into: the stills that are there come with the answer to a join.
    fn calls_on(&self, server: &Key) -> bool {
        self.call.as_ref().is_some_and(|c| c.server == *server)
            || self.want_voice.as_ref().is_some_and(|(s, _)| s == server)
    }

    /// Someone's still arrived: small as it is, it is read once a second
    /// for each person at most.
    pub(super) fn still_came(&mut self, server: &Key, user: &str, data: &str) {
        if !self.calls_on(server) {
            return;
        }
        let now = Instant::now();
        self.stills_read
            .retain(|_, at| now.duration_since(*at) < STILL_READ_EVERY);
        if self.stills_read.contains_key(user) || self.stills_read.len() >= crate::stage::MAX_STILLS
        {
            return;
        }
        self.stills_read.insert(user.to_owned(), now);
        let still = schatter_core::wire::read_still(data);
        if let Some(picture) = still.and_then(|jpeg| crate::still::decode(&jpeg)) {
            self.stage.put_still(user, picture);
            self.trace(|| format!("still from {}", crate::ui::cut_id(user)));
        }
    }

    /// Someone's camera is off, or they are gone: their still goes.
    pub(super) fn still_gone(&mut self, server: &Key, state: &schatter_core::wire::VoiceState) {
        if !state.camera && self.calls_on(server) {
            self.stage.drop_still(&state.user);
            self.stills_read.remove(&state.user);
        }
    }
}

/// What someone's camera is known by on the stage, beside their screen.
pub fn camera_key(user: &str) -> String {
    format!("camera:{user}")
}

/// What the picture of a source is known by on the stage; none for a voice.
pub(super) fn on_stage(source: &Source) -> Option<String> {
    match source {
        Source::Voice(_) => None,
        Source::Screen(user) => Some(user.clone()),
        Source::Camera(user) => Some(camera_key(user)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_camera_takes_no_more_than_the_server_passes_on() {
        let options = |height, fps| CameraOptions {
            height,
            fps,
            ..CameraOptions::default()
        };
        assert_eq!(options(720, 30).bitrate(2500), 1_500_000);
        assert_eq!(options(360, 15).bitrate(2500), 350_000);
        // Below what is passed on, with room for what an encoder overshoots.
        assert_eq!(options(1080, 30).bitrate(2500), 2_250_000);
        assert_eq!(options(1080, 30).bitrate(1000), 900_000);
        // One that does not say, and one that says nonsense.
        assert_eq!(options(1080, 30).bitrate(0), 2_250_000);
        assert_eq!(options(1080, 30).bitrate(1), 50_000);
        let share = options(1080, 30).share();
        assert_eq!(
            (share.max, share.target.as_str()),
            ((1920, 1080), "camera:")
        );
        assert!(!share.sound && share.motion);
    }

    #[test]
    fn one_s_own_picture_is_a_mirror() {
        let picture = schatter_share::Picture {
            width: 2,
            height: 2,
            bgra: vec![1, 1, 1, 255, 2, 2, 2, 255, 3, 3, 3, 255, 4, 4, 4, 255],
        };
        let there = mirrored(picture.clone());
        assert_eq!(
            there.bgra,
            [2, 2, 2, 255, 1, 1, 1, 255, 4, 4, 4, 255, 3, 3, 3, 255]
        );
        assert_eq!(mirrored(there), picture);
        let none = schatter_share::Picture {
            width: 0,
            height: 0,
            bgra: Vec::new(),
        };
        assert_eq!(mirrored(none.clone()), none);
    }

    #[test]
    fn a_screen_and_a_camera_of_one_person_lie_apart() {
        let user = "ab".repeat(32);
        let screen = on_stage(&Source::Screen(user.clone())).unwrap();
        let camera = on_stage(&Source::Camera(user.clone())).unwrap();
        assert_ne!(screen, camera);
        assert_eq!(on_stage(&Source::Voice(user)), None);
    }
}
