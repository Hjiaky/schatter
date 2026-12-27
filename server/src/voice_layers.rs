//! Videos that come in several layers, through the engine: who is sent
//! which, what the change looks like to who receives it, and what a client
//! that says one thing and sends another gets out of it.

use super::*;

/// One picture of a layer, in one packet.
#[derive(Clone, Copy)]
struct Shot {
    whole: bool,
    bytes: usize,
}

const WHOLE: Shot = Shot {
    whole: true,
    bytes: 400,
};
const PART: Shot = Shot {
    whole: false,
    bytes: 400,
};

/// Someone who sends a video in several layers, each with counts of its own.
#[derive(Clone)]
struct Sender {
    mid: Mid,
    /// Sequence, time stamp, picture and base picture, by layer.
    counts: HashMap<Layer, (u64, u32, u16, u8)>,
}

impl Sender {
    fn new(mid: Mid) -> Self {
        let counts = HashMap::from([
            (Layer::Low, (30_000, 4_000_000_000, 32_760, 250)),
            (Layer::Mid, (100, 77, 5, 5)),
            (Layer::High, (900, 1_000_000, 900, 100)),
        ]);
        Self { mid, counts }
    }

    fn send(&mut self, b: &mut Bench, layer: Layer, shot: Shot) {
        let (seq, time, picture, tl0) = self.counts.get_mut(&layer).unwrap();
        *seq += 1;
        *time = time.wrapping_add(3_000);
        *picture = (*picture + 1) & 0x7fff;
        *tl0 = tl0.wrapping_add(1);
        let [high, low] = picture.to_be_bytes();
        let mut payload = vec![0x90, 0xc0, high | 0x80, low, *tl0, u8::from(!shot.whole)];
        // Which layer it is of, for whoever gets it.
        payload.push(layer as u8);
        payload.resize(shot.bytes, 0);
        let c = &mut b.clients[0];
        let vp8 = |p: &&PayloadParams| p.spec().codec == Codec::Vp8;
        let pt = c.rtc.codec_config().params().iter().find(vp8).unwrap().pt();
        let mut api = c.rtc.direct_api();
        let rid = Some(Rid::from(layer.name()));
        let stream = api
            .stream_tx_by_mid(self.mid, rid)
            .expect("a layer to send");
        stream.write_rtp(
            RtpWrite::new(pt, (*seq).into(), *time, Instant::now(), payload).marker(true),
        );
    }
}

/// What a viewer got: the layer, the number, the time, the picture.
fn got(p: &RtpPacket) -> (u8, u64, u32, u16, u8) {
    let b = &p.payload;
    let picture = u16::from_be_bytes([b[2] & 0x7f, b[3]]);
    (b[6], *p.seq_no, p.header.timestamp, picture, b[4])
}

impl Bench {
    fn shows(&mut self, video: Video, layers: Option<Layers>) {
        self.engine.handle_cmd(Cmd::VideoStart {
            session: 1,
            video,
            audio: false,
            layers,
        });
    }
    fn looks(&mut self, session: SessionId, video: Video, layer: Layer) {
        self.engine.handle_cmd(Cmd::Watch {
            session,
            origin: 1,
            video,
            watch: true,
            layer,
        });
    }
    /// Every layer named sends a picture, `n` times.
    async fn film(&mut self, sender: &mut Sender, layers: &[Layer], shot: Shot, n: usize) {
        for _ in 0..n {
            for layer in layers {
                sender.send(self, *layer, shot);
            }
            self.step().await;
        }
        self.run(10).await;
    }
    /// The layers of the pictures `session` got since the last call.
    fn seen(&mut self, session: SessionId) -> Vec<Layer> {
        let c = &mut self.clients[session as usize - 1];
        let layers = c.pictures.iter().map(|p| Layer::ALL[usize::from(got(p).0)]);
        let layers = layers.collect();
        c.pictures.clear();
        layers
    }
    fn wanted(&self) -> Option<Vec<Layer>> {
        self.said.iter().rev().find_map(|e| match e {
            Event::Wanted {
                session: 1, layers, ..
            } => Some(layers.list()),
            _ => None,
        })
    }
    fn shown(&self, to: SessionId) -> Vec<Layer> {
        let shown = self.said.iter().filter_map(|e| match e {
            Event::Shown { session, layer, .. } if *session == to => Some(*layer),
            _ => None,
        });
        shown.collect()
    }
    /// The time the engine goes by when it moves viewers is let pass.
    fn let_pass(&mut self, session: SessionId) {
        for out in &mut self.peer(session).outs {
            if let Some(moved) = &mut out.moved {
                *moved -= Duration::from_secs(3);
            }
        }
    }
}

fn all(video: Video) -> Option<Layers> {
    Some(layers::possible(video))
}

const LAYERS: [Layer; 3] = Layer::ALL;

/// Each viewer is sent the layer they asked for and no other, from a whole
/// picture on, and only what someone looks at is asked of the sender.
#[tokio::test]
async fn everyone_is_sent_the_size_they_have_use_for() {
    let mut b = Bench::new(3).await;
    b.shows(Video::Camera, all(Video::Camera));
    assert!(b.wanted().is_none());
    b.run(200).await;
    assert_eq!(b.wanted(), Some(vec![Layer::High]), "as without layers");
    let mut sender = Sender::new(b.slot(1, Video::Camera));
    b.looks(2, Video::Camera, Layer::Low);
    b.looks(3, Video::Camera, Layer::High);
    b.run(200).await;
    assert_eq!(b.wanted(), Some(vec![Layer::Low, Layer::High]));
    // Nothing goes out before a whole picture of theirs.
    b.film(&mut sender, &LAYERS, PART, 5).await;
    assert_eq!((b.seen(2), b.seen(3)), (vec![], vec![]));
    let asked = &b.clients[0].asked;
    let of = |layer: Layer| asked.contains(&Some(Rid::from(layer.name())));
    assert!(
        of(Layer::Low) && of(Layer::High) && !of(Layer::Mid),
        "{asked:?}"
    );
    b.film(&mut sender, &LAYERS, WHOLE, 1).await;
    b.film(&mut sender, &LAYERS, PART, 9).await;
    assert_eq!(b.seen(2), [Layer::Low; 10]);
    assert_eq!(b.seen(3), [Layer::High; 10]);
    assert_eq!(
        (b.shown(2), b.shown(3)),
        (vec![Layer::Low], vec![Layer::High])
    );
}

/// The change looks like one stream that goes on: every number the next, the
/// time later, the pictures counted on.
#[tokio::test]
async fn a_change_of_size_leaves_no_gap() {
    let mut b = Bench::new(2).await;
    b.shows(Video::Camera, all(Video::Camera));
    b.run(200).await;
    let mut sender = Sender::new(b.slot(1, Video::Camera));
    b.looks(2, Video::Camera, Layer::Low);
    b.run(200).await;
    b.film(&mut sender, &LAYERS, WHOLE, 1).await;
    b.film(&mut sender, &LAYERS, PART, 20).await;
    for (at, layer) in [Layer::High, Layer::Low, Layer::Mid, Layer::High]
        .into_iter()
        .enumerate()
    {
        b.let_pass(2);
        // The ration is for a viewer who asks without end.
        b.peer(2)
            .outs
            .iter_mut()
            .for_each(|o| o.moves = Asks::default());
        b.peer(1).camera.asked = [None; 3];
        b.clients[0].asked.clear();
        b.looks(2, Video::Camera, layer);
        // Until the whole picture comes the old one goes on.
        let before = b.clients[1].pictures.len();
        b.film(&mut sender, &LAYERS, PART, 3).await;
        assert_eq!(b.clients[1].pictures.len(), before + 3, "change {at}");
        let asked = Some(Rid::from(layer.name()));
        assert!(b.clients[0].asked.contains(&asked), "change {at}");
        b.film(&mut sender, &LAYERS, WHOLE, 1).await;
        b.film(&mut sender, &LAYERS, PART, 20).await;
        let last = got(b.clients[1].pictures.last().unwrap());
        assert_eq!(last.0, layer as u8, "change {at}");
    }
    let got: Vec<_> = b.clients[1].pictures.iter().map(got).collect();
    // One picture at a time, and each; of the moment of a change both the
    // last of the old layer and the first of the new one may be sent.
    let one_each = 21 + 4 * 24;
    assert!(
        (one_each..=one_each + 4).contains(&got.len()),
        "{}",
        got.len()
    );
    for two in got.windows(2) {
        let (a, b) = (two[0], two[1]);
        assert_eq!(b.1, a.1 + 1, "numbers: {a:?} {b:?}");
        let later = b.2.wrapping_sub(a.2);
        assert!(later > 0 && later < 1 << 31, "time: {a:?} {b:?}");
        assert_eq!(b.3, (a.3 + 1) & 0x7fff, "pictures: {a:?} {b:?}");
        assert_eq!(b.4, a.4.wrapping_add(1), "base pictures: {a:?} {b:?}");
    }
    assert_eq!(b.shown(2).len(), 5);
}

/// The high layer stops (the sender's line carries no more): who had it is
/// moved to what arrives, and back when it comes again. Who looks at a
/// screen large is not shown it small because that arrived first.
#[tokio::test]
async fn what_does_not_arrive_is_made_up_for_by_what_does() {
    let mut b = Bench::new(2).await;
    b.shows(Video::Screen, all(Video::Screen));
    b.run(200).await;
    let mut sender = Sender::new(b.slot(1, Video::Screen));
    b.looks(2, Video::Screen, Layer::High);
    b.run(200).await;
    b.film(&mut sender, &[Layer::Low], WHOLE, 5).await;
    assert_eq!(b.seen(2), [], "small, though the large one is on its way");
    let both = [Layer::Low, Layer::High];
    b.film(&mut sender, &both, WHOLE, 1).await;
    b.film(&mut sender, &both, PART, 4).await;
    assert_eq!(b.seen(2), [Layer::High; 5]);
    // Both stand still for longer than a layer may be missed: a screen on
    // which nothing happens is no reason to change anything.
    let ago = |b: &mut Bench, layer: Layer| {
        b.peer(1)
            .screen
            .heard
            .hear(layer, Instant::now() - Duration::from_secs(5));
    };
    ago(&mut b, Layer::Low);
    ago(&mut b, Layer::High);
    b.let_pass(2);
    b.film(&mut sender, &[Layer::High], PART, 1).await;
    b.film(&mut sender, &[Layer::Low], WHOLE, 1).await;
    assert_eq!(b.seen(2), [Layer::High]);
    // Now only the low one goes on.
    ago(&mut b, Layer::High);
    b.let_pass(2);
    b.film(&mut sender, &[Layer::Low], WHOLE, 1).await;
    b.film(&mut sender, &[Layer::Low], PART, 4).await;
    assert_eq!(b.seen(2), [Layer::Low; 5]);
    b.let_pass(2);
    b.film(&mut sender, &both, WHOLE, 1).await;
    b.film(&mut sender, &both, PART, 4).await;
    let seen = b.seen(2);
    assert_eq!(seen[seen.len() - 5..], [Layer::High; 5], "{seen:?}");
    assert!(seen.len() <= 6, "{seen:?}");
    assert_eq!(b.shown(2), [Layer::High, Layer::Low, Layer::High]);
}

/// A client that says it can send several and then sends one as it is, and
/// one that never said so: everyone gets that one, whatever they ask for,
/// as from a server that knows no layers.
#[tokio::test]
async fn one_size_is_for_everyone() {
    let mut b = Bench::new(2).await;
    b.shows(Video::Screen, None);
    b.run(200).await;
    let screen = b.slot(1, Video::Screen);
    b.looks(2, Video::Screen, Layer::Low);
    b.run(700).await;
    assert_eq!(b.passed(0, screen, 1).await, 20);
    assert!(b.said.is_empty(), "{:?}", b.said);

    // The answer names no layers.
    let mut b = Bench::new(2).await;
    b.clients[0].holds = Some(vec![]);
    b.shows(Video::Screen, all(Video::Screen));
    b.run(200).await;
    let offer = b.clients[0].holds.take().unwrap().remove(0);
    assert!(offer.contains("a=simulcast:recv l;h"), "{offer}");
    let plain: String = offer
        .split_inclusive("\r\n")
        .filter(|l| !l.starts_with("a=simulcast") && !l.starts_with("a=rid"))
        .collect();
    b.answer(0, &plain);
    b.run(200).await;
    let screen = b.slot(1, Video::Screen);
    b.looks(2, Video::Screen, Layer::Low);
    b.run(200).await;
    assert_eq!(b.passed(0, screen, 1).await, 20);
    assert!(b.shown(2).is_empty());
}

/// What a layer may take is counted, and what all of them take together.
#[tokio::test]
async fn layers_take_no_more_than_one_video_may() {
    let mut b = Bench::new(2).await;
    b.engine.rates.camera = 256_000.0;
    b.shows(Video::Camera, all(Video::Camera));
    b.peer(1).camera = VideoIn {
        want: true,
        ..VideoIn::new(Video::Camera, 256_000.0, Instant::now())
    };
    b.peer(1).camera.begin(all(Video::Camera));
    b.peer(1).budgets[Kind::Camera.index()] = Budget::new(256_000.0, Instant::now());
    b.run(200).await;
    let mut sender = Sender::new(b.slot(1, Video::Camera));
    b.looks(2, Video::Camera, Layer::Low);
    b.run(200).await;
    let big = Shot {
        bytes: 1_200,
        ..WHOLE
    };
    // 64 kB/s for the low one, with a second's worth at once: some fifty of
    // two hundred packets of 1264.
    b.film(&mut sender, &[Layer::Low], big, 200).await;
    let low = b.seen(2).len();
    assert!((50..100).contains(&low), "{low} of the low one");
    // The high one beside it finds what is left of 256 kB, not 256 more.
    b.looks(2, Video::Camera, Layer::High);
    b.let_pass(2);
    b.film(&mut sender, &[Layer::Low, Layer::High], big, 250)
        .await;
    let high = b.seen(2).iter().filter(|l| **l == Layer::High).count();
    assert!((80..260).contains(&high), "{high} of the high one");
    let left = b.peer(1).budgets[Kind::Camera.index()].available;
    assert!(left < 256_000.0 / 2.0, "{left} left");
}

/// A viewer who changes their mind without end costs the others one whole
/// picture now and then, and the sender no more than two layers.
#[tokio::test]
async fn changing_ones_mind_all_the_time_costs_the_others_little() {
    let mut b = Bench::new(3).await;
    b.shows(Video::Camera, all(Video::Camera));
    b.run(200).await;
    let mut sender = Sender::new(b.slot(1, Video::Camera));
    b.looks(2, Video::Camera, Layer::High);
    b.looks(3, Video::Camera, Layer::High);
    b.run(200).await;
    b.film(&mut sender, &LAYERS, WHOLE, 1).await;
    b.said.clear();
    b.clients[0].asked.clear();
    for n in 0..200 {
        let layer = if n % 2 == 0 { Layer::Low } else { Layer::High };
        b.looks(3, Video::Camera, layer);
        b.film(&mut sender, &LAYERS, PART, 1).await;
    }
    assert!(b.clients[0].asked.len() <= 3, "{:?}", b.clients[0].asked);
    let told = b.said.iter().filter(|e| matches!(e, Event::Wanted { .. }));
    assert_eq!(told.count(), 1, "that the low one is looked at");
    assert_eq!(b.seen(2).len(), 201);
}

/// Whatever is in the packets, the engine passes it on or leaves it, and
/// nobody's connection ends.
#[tokio::test]
async fn junk_in_layers_ends_nobodys_connection() {
    let mut b = Bench::new(3).await;
    b.shows(Video::Camera, all(Video::Camera));
    b.run(200).await;
    let mid = b.slot(1, Video::Camera);
    b.looks(2, Video::Camera, Layer::Low);
    b.looks(3, Video::Camera, Layer::High);
    b.run(200).await;
    let mut seed = 5u64;
    let mut next = move |n: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((seed >> 33) as usize) % n
    };
    for _ in 0..600 {
        let layer = Layer::ALL[next(3)];
        let payload: Vec<u8> = (0..next(20)).map(|_| next(256) as u8).collect();
        let c = &mut b.clients[0];
        let params = c.rtc.codec_config().params();
        let pt = params[next(params.len())].pt();
        let (seq, time) = (next(1 << 20) as u64, next(1 << 32) as u32);
        let rid = Some(Rid::from(layer.name()));
        let mut api = c.rtc.direct_api();
        let stream = api.stream_tx_by_mid(mid, rid).unwrap();
        stream.write_rtp(RtpWrite::new(pt, seq.into(), time, Instant::now(), payload));
        if next(10) == 0 {
            b.looks(2, Video::Camera, Layer::ALL[next(3)]);
        }
        b.step().await;
    }
    b.run(50).await;
    assert_eq!(b.engine.peers.len(), 3);
    assert!(b.engine.peers.iter().all(|p| !p.broken));
}
