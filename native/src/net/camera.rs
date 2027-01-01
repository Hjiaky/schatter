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

/// How long a camera that is wanted on waits for a slot: for a server that
/// was asked for one, or for a call that is being made anew. As long as the
/// web client gives such a call.
const WAITS_FOR: Duration = Duration::from_secs(20);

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

    /// Whether the camera may run, and for what: every change of what is
    /// wanted, and every end of a call however it came about, goes through
    /// here, and nothing else turns the camera off.
    ///
    /// It runs while its owner looks at it, and while it is on in a call:
    /// the one this client is in, or means to be back in (`want_voice`).
    /// Without a slot it is on for so long only ([`WAITS_FOR`]).
    pub(super) fn camera_settles(&mut self) {
        self.want_camera &= self.want_voice.is_some();
        let slot = self.call.as_ref().is_some_and(|c| c.camera);
        if !self.want_camera || slot {
            self.camera_waits = None;
        } else if self.camera_waits.is_none() {
            self.camera_waits = Some(tokio::time::Instant::now() + WAITS_FOR);
        }
        if let Some(lens) = self.camera.as_mut().filter(|l| l.on_air)
            && !(self.want_camera && slot)
        {
            // Nobody else sees it now.
            lens.on_air = false;
            if let Some(running) = &lens.share.running {
                running.unseen();
            }
            self.want_room();
        }
        if !self.want_camera && !self.looking {
            if self.camera.take().is_some() {
                self.trace(|| "camera off".into());
            }
            self.stage.remove(OWN_CAMERA);
        }
    }

    /// The way to the server is gone, and nobody knows for how long: the
    /// camera does not run meanwhile, and is not turned on by the way coming
    /// back. Who had it on is told.
    pub(super) fn camera_loses_its_server(&mut self) {
        if std::mem::take(&mut self.want_camera) {
            self.camera_settles();
            self.tell(Update::Notice(crate::ui::i18n::t("voice.camera.away")));
        }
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
                }
                self.camera_settles();
            }
            CameraCmd::Options(options) => self.film_with(options),
            CameraCmd::Show(on) => {
                // A question that was still open when the call ended, or a
                // press on its way: there is nobody to show it to.
                let wanted = self.want_camera;
                self.want_camera = on && self.call.as_ref().is_some_and(|c| c.connected);
                if self.want_camera {
                    self.look();
                    self.ask_camera();
                } else if !on {
                    let asked = self.call.as_mut().filter(|c| c.connected);
                    if let Some(call) = asked {
                        // Asked for here, so the end that follows is not
                        // the server's doing: also while the slot is only
                        // on its way.
                        if std::mem::take(&mut call.camera) || wanted {
                            self.camera_stopping = Some(Instant::now());
                        }
                        let server = call.server.clone();
                        self.send_to(&server, |handle| async move {
                            let _ = handle.request(Request::CameraStop).await;
                        });
                    }
                }
                self.camera_settles();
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
            if let Some(running) = &lens.share.running {
                running.seen();
            }
            lens.on_air = true;
            // The next second that it runs makes a still.
            lens.snapped = None;
        }
        self.camera_settles();
        self.want_room();
        self.voice_status();
    }

    /// No slot came for it in time.
    pub(super) fn camera_waited(&mut self) {
        let here = self.call.as_ref().is_some_and(|c| c.connected);
        self.want_camera = false;
        self.camera_settles();
        self.tell(Update::Notice(crate::ui::i18n::t(if here {
            "voice.camera.failed"
        } else {
            "voice.camera.away"
        })));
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
                // The server need not say every end that is asked of it (a
                // slot given up before it was offered), so that one still
                // awaited after so long is not coming.
                let ours = self.camera_stopping.take();
                if ours.is_none_or(|at| at.elapsed() > WAITS_FOR) {
                    self.want_camera = false;
                }
                self.camera_settles();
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
        self.camera_settles();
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
        // Until it is asked for again: it is not tried in a loop.
        self.looking = false;
        self.camera_settles();
        self.tell(Update::CameraTrouble(in_words(why)));
        if was_wanted && let Some(call) = self.call.as_mut().filter(|c| c.connected) {
            call.camera = false;
            self.camera_stopping = Some(Instant::now());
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
                let line = format!(
                    "camera {}x{} pictures={} skipped={} kbit={} codec={:?}",
                    sent.width,
                    sent.height,
                    sent.pictures,
                    sent.skipped,
                    sent.bytes * 8 / 1000,
                    sent.codec,
                );
                if lens.on_air {
                    self.stage.log().note(&line);
                }
                if self.trace {
                    println!("TRACE {line}");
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

/// Whose picture it is that the stage knows by `key`, as the log says it.
pub(super) fn who(key: &str) -> String {
    match key.strip_prefix("camera:") {
        Some(user) => format!("camera {}", crate::ui::cut_id(user)),
        None => format!("screen {}", crate::ui::cut_id(key)),
    }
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

    // ------------------------------------- whether it may run, and until when

    /// This client, and a session of its identity on a server of its own,
    /// which calls are made on.
    struct Room {
        worker: Worker,
        updates: mpsc::Receiver<Update>,
        session: Session,
        me: schatter_core::Identity,
        key: Key,
        channel: String,
        dir: std::path::PathBuf,
    }

    impl Drop for Room {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Room {
        async fn open(name: &str) -> Self {
            // SAFETY: every test of this binary that sets it sets it to this.
            unsafe { std::env::set_var("SCHATTER_CAMERA", "test") };
            let dir = super::super::fix_08::scratch(name);
            let (addr, claim) = super::super::fix_08::server(&dir.join("server")).await;
            let key = format!("http://{addr}");
            let (tx, updates) = mpsc::channel(10_000);
            let worker = super::super::fix_08::worker_alone(&dir.join("me"), tx);
            let mut options = schatter_core::Options::new(&key);
            options.claim = claim;
            let me = schatter_core::Identity::generate("Mo").unwrap();
            let (session, ready) = Session::connect(&me, &options).await.unwrap();
            let voice = |c: &&schatter_core::wire::Channel| {
                c.kind == schatter_core::wire::ChannelKind::Voice
            };
            let channel = ready.channels.iter().find(voice).unwrap().id.clone();
            Self {
                worker,
                updates,
                session,
                me,
                key,
                channel,
                dir,
            }
        }

        /// In a call that is up, as after `Connected`.
        async fn call(&mut self) {
            let handle = self.session.handle();
            let call = Call::join(&handle, &self.channel).await.unwrap();
            let mut conn = Conn::new(None, None, None);
            conn.handle = Some(handle);
            self.worker.conns.insert(self.key.clone(), conn);
            self.worker.want_voice = Some((self.key.clone(), self.channel.clone()));
            self.worker.call = Some(InCall {
                accepts: Codecs::ALL,
                offered: None,
                server: self.key.clone(),
                call,
                channel: self.channel.clone(),
                connected: true,
                connected_at: Some(Instant::now()),
                tracks: HashMap::new(),
                broken: 0,
                late: 0,
                share: None,
                camera: false,
                camera_accepts: Codecs::ALL,
                camera_offered: None,
                screen_wanted: vec![Layer::High],
                camera_wanted: vec![Layer::High],
                estimate: None,
                devices: None,
            });
        }

        /// Looked at, said yes to, and in the slot the server gave.
        async fn on(&mut self) {
            for cmd in [
                CameraCmd::Look(true),
                CameraCmd::Show(true),
                CameraCmd::Look(false),
            ] {
                self.worker.command(Cmd::Camera(cmd)).await;
            }
            self.event(VoiceEvent::CameraReady { first: None }).await;
            assert!(self.worker.camera.as_ref().unwrap().on_air);
            assert!(self.worker.camera_waits.is_none());
        }

        async fn event(&mut self, event: VoiceEvent) {
            self.worker.voice_event(Some(event)).await;
        }

        /// It runs for nobody, and nothing would start it.
        fn is_off(&self, why: &str) {
            let w = &self.worker;
            assert!(w.camera.is_none(), "the camera runs on: {why}");
            assert!(!w.want_camera && w.camera_waits.is_none(), "{why}");
            assert!(w.stage.newest(OWN_CAMERA).is_none(), "{why}");
        }

        /// What the window was told: the last of the call, and every notice.
        fn told(&mut self) -> (Option<VoiceStatus>, Vec<String>) {
            let (mut status, mut notices) = (None, Vec::new());
            while let Ok(update) = self.updates.try_recv() {
                match update {
                    Update::Voice(now) => status = Some(now),
                    Update::Notice(said) => notices.push(said),
                    _ => {}
                }
            }
            (status, notices)
        }
    }

    fn says(key: &str) -> String {
        crate::ui::i18n::t(key)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn every_end_of_a_call_is_the_end_of_the_camera() {
        let mut room = Room::open("camera-ends").await;
        // As the server says it ended, and as the core says that it broke
        // and was never up long enough, or is of no known kind.
        for why in [
            "kicked",
            "timed_out",
            "moved",
            "channel_deleted",
            "no_access",
            "banned",
            "left",
            "timeout",
            "something new",
        ] {
            room.call().await;
            room.on().await;
            room.event(VoiceEvent::Closed(why.into())).await;
            room.is_off(why);
            assert!(room.worker.want_voice.is_none(), "{why}");
            assert!(!room.told().0.unwrap().camera, "{why}");
        }
        room.call().await;
        room.on().await;
        room.worker.voice_event(None).await;
        room.is_off("the call ended without a word");

        for (what, cmd) in [
            ("left", Cmd::LeaveVoice),
            (
                "to another channel",
                Cmd::JoinVoice {
                    server: room.key.clone(),
                    channel: "another".into(),
                },
            ),
            (
                "the server taken off the list",
                Cmd::Remove {
                    server: room.key.clone(),
                },
            ),
        ] {
            room.call().await;
            room.on().await;
            room.worker.command(cmd).await;
            room.is_off(what);
        }
        room.call().await;
        room.on().await;
        room.worker
            .voice_ends_on(std::slice::from_ref(&room.key))
            .await;
        room.is_off("someone else goes to the server");
        room.call().await;
        room.on().await;
        room.worker.gave_up(&room.key.clone());
        room.is_off("given up on");
        // A right taken away, and a moderator's mute: the server ends it.
        room.call().await;
        room.on().await;
        room.event(VoiceEvent::CameraEnded).await;
        room.is_off("the server ended it");
        room.on().await;
        room.worker.camera_refused("no");
        room.is_off("refused");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_camera_that_is_only_looked_at_outlives_the_call_and_nothing_else() {
        let mut room = Room::open("camera-looked").await;
        room.call().await;
        room.on().await;
        let look = |on| Cmd::Camera(CameraCmd::Look(on));
        // The settings show it, while it is on; then the person is thrown
        // out. It goes on for their eyes alone.
        room.worker.command(look(true)).await;
        room.event(VoiceEvent::Closed("kicked".into())).await;
        assert!(!room.worker.camera.as_ref().expect("still shown").on_air);
        assert!(!room.worker.want_camera);
        room.worker.command(look(false)).await;
        room.is_off("no longer looked at");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_yes_that_comes_after_the_call_turns_nothing_on() {
        let mut room = Room::open("camera-late").await;
        let send = |cmd| Cmd::Camera(cmd);
        room.call().await;
        room.worker.command(send(CameraCmd::Look(true))).await;
        room.event(VoiceEvent::Closed("channel_deleted".into()))
            .await;
        room.worker.command(send(CameraCmd::Show(true))).await;
        room.worker.command(send(CameraCmd::Look(false))).await;
        room.is_off("there is no call");
        // A call that is up, and a server that gives it no slot: for so long.
        room.call().await;
        room.worker.command(send(CameraCmd::Show(true))).await;
        let until = room.worker.camera_waits.expect("no end to the waiting");
        assert!(until <= tokio::time::Instant::now() + WAITS_FOR);
        room.told();
        room.worker.camera_waited();
        room.is_off("no slot came");
        assert_eq!(room.told().1, [says("voice.camera.failed")]);
        // One that comes later finds nobody who wants it.
        room.event(VoiceEvent::CameraReady { first: None }).await;
        room.is_off("a slot that came late");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_call_made_anew_keeps_the_camera_which_says_so_and_can_be_turned_off() {
        let mut room = Room::open("camera-anew").await;
        for ends in ["pressed", "waited", "elsewhere", "goes on"] {
            room.call().await;
            room.on().await;
            room.told();
            room.event(VoiceEvent::Closed("connection_lost".into()))
                .await;
            assert!(room.worker.rejoin_at.is_some(), "the call is made again");
            let (status, _) = room.told();
            let status = status.unwrap();
            assert!(status.camera && !status.connected, "it runs, and says so");
            let until = room.worker.camera_waits.expect("no end to the waiting");
            assert!(until <= tokio::time::Instant::now() + WAITS_FOR);
            match ends {
                "pressed" => {
                    let off = Cmd::Camera(CameraCmd::Show(false));
                    room.worker.command(off).await;
                }
                "waited" => {
                    room.worker.camera_waited();
                    assert_eq!(room.told().1, [says("voice.camera.away")]);
                }
                // The person goes to another channel meanwhile: it is not
                // on there, whatever the server offers.
                "elsewhere" => {
                    let (server, channel) = (room.key.clone(), "another".to_owned());
                    room.worker
                        .command(Cmd::JoinVoice { server, channel })
                        .await;
                    room.is_off(ends);
                    room.call().await;
                    room.event(VoiceEvent::CameraReady { first: None }).await;
                }
                _ => {
                    room.call().await;
                    room.event(VoiceEvent::CameraReady { first: None }).await;
                    let lens = room.worker.camera.as_ref().expect("it goes on");
                    assert!(lens.on_air);
                    room.worker.command(Cmd::LeaveVoice).await;
                }
            }
            room.is_off(ends);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_connection_that_is_lost_ends_the_camera_with_a_word() {
        let mut room = Room::open("camera-away").await;
        room.call().await;
        room.on().await;
        room.told();
        room.worker.lost(room.key.clone(), Closed::Silent).await;
        room.is_off("the server is away");
        assert!(room.worker.want_voice.is_some(), "the call is joined again");
        assert_eq!(room.told().1, [says("voice.camera.away")]);
        // Back in the call: not by itself.
        room.call().await;
        room.event(VoiceEvent::Connected).await;
        room.event(VoiceEvent::CameraReady { first: None }).await;
        room.is_off("back in the call");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_connection_lost_right_after_its_call_broke_ends_the_camera_too() {
        let mut room = Room::open("camera-broke-away").await;
        room.call().await;
        room.on().await;
        room.worker.want_share = true;
        room.event(VoiceEvent::Closed("connection_lost".into()))
            .await;
        assert!(room.worker.rejoin_at.is_some() && room.worker.want_camera);
        room.told();
        room.worker.lost(room.key.clone(), Closed::Silent).await;
        room.is_off("the server is away");
        assert!(room.worker.rejoin_at.is_none());
        assert_eq!(room.told().1, [says("voice.camera.away")]);
        // Of another server: nothing to do with this call.
        room.call().await;
        room.on().await;
        room.worker
            .lost("http://127.0.0.1:9".into(), Closed::Silent)
            .await;
        assert!(room.worker.want_camera);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_camera_turned_off_and_on_before_its_first_slot_came_is_on() {
        let mut room = Room::open("camera-on-off-on").await;
        room.call().await;
        for on in [true, false, true] {
            let cmd = Cmd::Camera(CameraCmd::Show(on));
            room.worker.command(cmd).await;
        }
        // What the server says to the three, in turn.
        room.event(VoiceEvent::CameraReady { first: None }).await;
        room.event(VoiceEvent::CameraEnded).await;
        assert!(room.worker.want_camera, "the first end took the last wish");
        room.event(VoiceEvent::CameraReady { first: None }).await;
        assert!(room.worker.camera.as_ref().unwrap().on_air);
        // The next end is the server's, and is one.
        room.event(VoiceEvent::CameraEnded).await;
        room.is_off("the server ended it");
        // So it is where the end asked for never came.
        for on in [true, false, true] {
            let cmd = Cmd::Camera(CameraCmd::Show(on));
            room.worker.command(cmd).await;
        }
        room.event(VoiceEvent::CameraReady { first: None }).await;
        room.worker.camera_stopping = Instant::now().checked_sub(WAITS_FOR * 2);
        room.event(VoiceEvent::CameraEnded).await;
        room.is_off("the server ended it much later");
    }

    /// Another camera or size chosen, and that one cannot be opened, or it is
    /// turned off or the call left meanwhile; then on again, and the call made
    /// anew: there is never more than one, and none once it is off. (The one
    /// there is has one owner, `Worker::camera`; letting go of it ends it.)
    #[tokio::test(flavor = "multi_thread")]
    async fn an_exchange_that_came_to_nothing_leaves_no_camera_behind() {
        let mut room = Room::open("camera-exchange").await;
        for what in ["fails", "off", "left"] {
            room.call().await;
            room.on().await;
            let first = room.worker.camera.as_ref().unwrap().share.live.clone();
            let mut options = room.worker.camera_options.clone();
            options.fps = if options.fps == 15 { 30 } else { 15 };
            let cmd = Cmd::Camera(CameraCmd::Options(options));
            room.worker.command(cmd).await;
            assert!(!first.load(Ordering::Relaxed), "{what}: the one before");
            let second = room.worker.camera.as_ref().unwrap().share.live.clone();
            match what {
                "fails" => {
                    let token = room.worker.camera.as_ref().unwrap().share.token.clone();
                    let failed = Side::ShareFailed(token, "gone".into());
                    room.worker.side(failed).await;
                    room.event(VoiceEvent::CameraEnded).await;
                }
                "off" => {
                    let off = Cmd::Camera(CameraCmd::Show(false));
                    room.worker.command(off).await;
                    room.event(VoiceEvent::CameraEnded).await;
                }
                _ => {
                    room.worker.command(Cmd::LeaveVoice).await;
                    room.is_off(what);
                    room.call().await;
                }
            }
            room.is_off(what);
            assert!(!second.load(Ordering::Relaxed), "{what}: the exchanged one");
            room.on().await;
            let third = room.worker.camera.as_ref().unwrap().share.live.clone();
            room.event(VoiceEvent::Closed("connection_lost".into()))
                .await;
            room.call().await;
            room.event(VoiceEvent::CameraReady { first: None }).await;
            assert!(third.load(Ordering::Relaxed), "{what}: it goes on");
            let off = Cmd::Camera(CameraCmd::Show(false));
            room.worker.command(off).await;
            room.is_off(what);
            assert!(!third.load(Ordering::Relaxed), "{what}: after it is off");
            room.worker.command(Cmd::LeaveVoice).await;
        }
    }

    /// Why voice is not there, as the window was told.
    fn why(updates: &mut mpsc::Receiver<Update>) -> Vec<String> {
        let mut told = Vec::new();
        while let Ok(update) = updates.try_recv() {
            if let Update::VoiceError { text, .. } = update {
                told.push(text);
            }
        }
        told
    }

    /// A laptop closed in a call and opened the next day, by the clock on
    /// the wall: the connection comes back, the call does not.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_call_away_for_long_is_not_joined_again() {
        let mut room = Room::open("voice-long-away").await;
        let now = lifeline::now();
        room.call().await;
        room.worker.life = Lifeline::new(now);
        room.worker.still_there(now + 60_000);
        room.worker.lost(room.key.clone(), Closed::Silent).await;
        room.worker.still_there(now + 170_000);
        assert!(room.worker.want_voice.is_some(), "a short break");
        assert!(why(&mut room.updates).is_empty());
        room.worker.still_there(now + 181_000);
        assert!(room.worker.want_voice.is_none());
        assert_eq!(why(&mut room.updates), [says("voice.closed.away")]);

        // It broke in the instant the machine woke, and is due to be made
        // again on a connection that has not noticed.
        room.call().await;
        room.worker.life = Lifeline::new(now);
        room.worker.still_there(now + 86_400_000);
        assert!(room.worker.want_voice.is_some());
        room.event(VoiceEvent::Closed("connection_lost".into()))
            .await;
        room.worker.still_there(now + 86_401_000);
        assert!(room.worker.want_voice.is_none() && room.worker.rejoin_at.is_none());
        assert_eq!(why(&mut room.updates), [says("voice.closed.away")]);
    }

    /// The connection is back: the call is joined again, unless its person
    /// went on in it on another device.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_connection_that_is_back_does_not_take_the_call_from_another_device() {
        // What the server holds, and what was pressed here since: nothing, the
        // same channel again before a connection was there to ask for it, or
        // another one while nobody knew yet that the way was gone.
        for (elsewhere, by_hand, switched) in [
            (false, false, false),
            (true, false, false),
            (true, true, false),
            (false, false, true),
            (true, false, true),
        ] {
            // A folder of its own each time round: Windows removes none that the
            // server of the last one still has open.
            let name = format!("voice-elsewhere-{elsewhere}-{by_hand}-{switched}");
            let mut room = Room::open(&name).await;
            room.call().await;
            let mine = room.worker.call.as_ref().unwrap().call.mark().id();
            room.worker.calls.by_hand();
            room.worker.calls.sent(mine, &room.channel);
            let mine = mine.to_owned();
            // Lost here, while the server has not noticed.
            let old = room.worker.call.take();
            room.worker.conns.get_mut(&room.key).unwrap().handle = None;
            if switched {
                let (server, channel) = (room.key.clone(), room.channel.clone());
                room.worker
                    .command(Cmd::JoinVoice { server, channel })
                    .await;
            }
            room.worker.calls.sent("a later one of them", "another");
            let me = room.me.clone();
            let options = schatter_core::Options::new(&room.key);
            // The server still holds the old call, or the one of the phone.
            let (phone, _) = Session::connect(&me, &options).await.unwrap();
            let mut there = Vec::new();
            if elsewhere {
                there.push(Call::join(&phone.handle(), &room.channel).await.unwrap());
            }
            let (session, ready) = loop {
                let (session, ready) = Session::connect(&me, &options).await.unwrap();
                if ready.call.is_some() && (ready.call.as_ref() == Some(&mine)) != elsewhere {
                    break (session, ready);
                }
            };
            let conn = room.worker.conns.get_mut(&room.key).unwrap();
            conn.close();
            room.told();
            if by_hand {
                room.worker.calls.by_hand();
            }
            room.worker.up(room.key.clone(), session, ready).await;
            let joins = room.worker.conns[&room.key].joining;
            assert_eq!(
                joins,
                !elsewhere || by_hand,
                "{elsewhere} {by_hand} {switched}"
            );
            assert_eq!(room.worker.want_voice.is_some(), joins);
            let said = why(&mut room.updates);
            if joins {
                assert!(said.is_empty(), "{said:?}");
            } else {
                assert_eq!(said, [says("voice.closed.elsewhere")]);
            }
            drop((old, there));
        }
    }

    /// Thrown out, or gone on with on another device, while the call that broke
    /// is about to be made again: it is not. What is said of a call of before
    /// the person joined this one, or of a fault, changes nothing.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_call_someone_ended_is_not_made_anew() {
        let mut room = Room::open("voice-ended-before").await;
        for (reason, named, over) in [
            ("kicked", "this", true),
            ("moved", "this", true),
            ("kicked", "", true),
            ("kicked", "before", false),
            ("kicked", "nobody's", false),
            ("renegotiate", "this", false),
        ] {
            room.call().await;
            let name = |w: &Worker| w.call.as_ref().unwrap().call.mark().id().to_owned();
            let this = name(&room.worker);
            room.worker.calls.by_hand();
            room.worker.calls.sent("before", &room.channel);
            room.worker.calls.by_hand();
            room.worker.calls.sent(&this, &room.channel);
            room.event(VoiceEvent::Closed("connection_lost".into()))
                .await;
            assert!(room.worker.rejoin_at.is_some());
            why(&mut room.updates);
            let call = match named {
                "" => None,
                "this" => Some(this),
                other => Some(other.to_owned()),
            };
            let reason = reason.to_owned();
            let closed = Frame::VoiceClosed { reason, call };
            room.worker
                .event(room.key.clone(), Event::Frame(closed))
                .await;
            let w = &room.worker;
            assert_eq!(w.want_voice.is_none(), over, "{named}");
            assert_eq!(w.rejoin_at.is_none(), over, "{named}");
            assert_eq!(why(&mut room.updates).len(), usize::from(over), "{named}");
            room.worker.command(Cmd::LeaveVoice).await;
        }
    }

    /// The channel is full, and the server's word for it is read before the
    /// call was handed over: it is said at once, not after twenty seconds that
    /// voice could not connect.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_refusal_read_before_the_call_is_the_call_s() {
        for ours in [true, false] {
            // A folder of its own each time round: Windows removes none that the
            // server of the last one still has open.
            let mut room = Room::open(&format!("voice-refused-early-{ours}")).await;
            room.call().await;
            room.worker.end_call().await;
            room.worker.want_voice = Some((room.key.clone(), room.channel.clone()));
            room.worker.join().await;
            // On its way to be handed over, and not there yet.
            let joined = room.worker.joined_rx.recv().await.unwrap();
            let name = joined.3.as_ref().unwrap().mark().id().to_owned();
            why(&mut room.updates);
            let refused = Frame::Error {
                code: "full".into(),
                message: "Full.".into(),
                reference: Some("voice_join".into()),
                call: Some(if ours { name } else { "a".repeat(20) }),
            };
            for _ in 0..20 {
                let refused = Event::Frame(refused.clone());
                room.worker.event(room.key.clone(), refused).await;
            }
            assert!(room.worker.early.len() <= EARLY);
            room.worker.joined(joined).await;
            assert_eq!(room.worker.want_voice.is_none(), ours);
            assert_eq!(room.worker.call.is_none(), ours);
            let said: &[&str] = if ours { &["Full."] } else { &[] };
            assert_eq!(why(&mut room.updates), said);
        }
    }

    /// What the server says to a join may be read before the call itself
    /// was handed over: it is the call's all the same, and a refusal of
    /// another join is not.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_answer_read_before_the_call_is_the_call_s() {
        let mut room = Room::open("voice-early").await;
        room.call().await;
        room.worker.end_call().await;
        room.worker.want_voice = Some((room.key.clone(), room.channel.clone()));
        room.worker.join().await;
        // Handed over, not yet taken; the first frame is its answer.
        tokio::time::sleep(Duration::from_millis(300)).await;
        let answer = Frame::VoiceAnswer {
            sdp: "v=0\r\na=mid:another\r\n".into(),
            call: None,
        };
        room.worker
            .event(room.key.clone(), Event::Frame(answer))
            .await;
        let call = room.worker.call.as_ref().expect("the answer went nowhere");
        let mine = call.call.mark().id().to_owned();
        assert!(room.worker.calls.of_this_stay(&mine));
        for (call, ends) in [
            (Some("0123456789abcdef".to_owned()), false),
            (Some(mine), true),
        ] {
            let refused = Frame::Error {
                code: "full".into(),
                message: "Full.".into(),
                reference: Some("voice_join".into()),
                call,
            };
            room.worker
                .event(room.key.clone(), Event::Frame(refused))
                .await;
            assert_eq!(room.worker.want_voice.is_none(), ends);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_screen_is_not_looked_at_long_after_its_call_was_lost() {
        let mut room = Room::open("screen-away").await;
        let ready = || VoiceEvent::ScreenReady {
            audio: false,
            first: None,
        };
        room.call().await;
        room.worker.want_share = true;
        room.worker.lost(room.key.clone(), Closed::Silent).await;
        assert!(room.worker.share_waits.is_some(), "no end to the waiting");
        room.told();
        room.worker.share_waited();
        assert_eq!(room.told().1, [says("voice.share.away")]);
        room.call().await;
        room.event(VoiceEvent::Connected).await;
        room.event(ready()).await;
        assert!(room.worker.call.as_ref().unwrap().share.is_none());
        // Nor in another channel, or without any call at all.
        room.worker.want_share = true;
        room.event(VoiceEvent::Closed("connection_lost".into()))
            .await;
        assert!(room.worker.want_share && room.worker.share_waits.is_some());
        let (server, channel) = (room.key.clone(), "another".to_owned());
        room.worker
            .command(Cmd::JoinVoice { server, channel })
            .await;
        assert!(!room.worker.want_share && room.worker.share_waits.is_none());
        room.worker.command(Cmd::LeaveVoice).await;
        room.worker.command(Cmd::Share(true)).await;
        assert!(!room.worker.want_share, "there is no call to share it in");
        // Left the server: nothing is parked for a call that never comes.
        room.call().await;
        room.worker.want_share = true;
        room.event(VoiceEvent::Closed("left".into())).await;
        assert!(!room.worker.want_share && room.worker.share_waits.is_none());
    }
}
