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
    /// Sent under its name; one that comes in one size has none.
    named: bool,
}

impl Sender {
    fn new(mid: Mid) -> Self {
        let counts = HashMap::from([
            (Layer::Low, (30_000, 4_000_000_000, 32_760, 250)),
            (Layer::Mid, (100, 77, 5, 5)),
            (Layer::High, (900, 1_000_000, 900, 100)),
        ]);
        Self {
            mid,
            counts,
            named: true,
        }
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
        let rid = self.named.then(|| Rid::from(layer.name()));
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
            out.says = TokenBucket::new(SHOWN_AT_ONCE, 1.0);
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
    // Now only the low one goes on.
    let heard = &mut b.peer(1).screen.heard;
    for n in 1..=5 {
        heard.hear(Layer::Low, Instant::now() + n * Duration::from_millis(500));
    }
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

/// Nothing comes for longer than a layer may be missed (the sender's line
/// was gone, or nothing happens on a screen): whichever comes first after
/// that, who had the high one keeps it.
#[tokio::test]
async fn a_silence_moves_nobody() {
    for order in [[Layer::Low, Layer::High], [Layer::High, Layer::Low]] {
        let mut b = Bench::new(2).await;
        b.shows(Video::Screen, all(Video::Screen));
        b.run(200).await;
        let mut sender = Sender::new(b.slot(1, Video::Screen));
        b.looks(2, Video::Screen, Layer::High);
        b.run(200).await;
        b.film(&mut sender, &order, WHOLE, 5).await;
        assert_eq!(b.seen(2), [Layer::High; 5]);
        b.run(2_300).await;
        // Both begin anew, as they do when a line comes back, one behind
        // the other: what is written at once goes out in any order.
        for layer in order {
            b.film(&mut sender, &[layer], WHOLE, 1).await;
        }
        b.film(&mut sender, &order, PART, 4).await;
        assert_eq!(b.seen(2), [Layer::High; 5], "{order:?}");
        assert_eq!(b.shown(2), [Layer::High]);
    }
}

/// The low one is asked for and does not come, as on a sender's line that
/// has room for one: the high one is there and will do, soon.
#[tokio::test]
async fn a_larger_one_is_not_waited_past() {
    let mut b = Bench::new(2).await;
    b.shows(Video::Camera, all(Video::Camera));
    b.run(200).await;
    let mut sender = Sender::new(b.slot(1, Video::Camera));
    b.looks(2, Video::Camera, Layer::Low);
    b.run(200).await;
    b.film(&mut sender, &[Layer::High], WHOLE, 5).await;
    assert_eq!(b.seen(2), [], "the low one may be on its way");
    b.run(800).await;
    b.film(&mut sender, &[Layer::High], WHOLE, 5).await;
    assert_eq!(b.seen(2), [Layer::High; 5]);
}

/// A share that came in several is started again in one, on the same
/// tracks: who watches is told, or they would wait for a size that is not.
#[tokio::test]
async fn a_share_started_again_in_one_size_says_so() {
    let mut b = Bench::new(2).await;
    b.shows(Video::Screen, all(Video::Screen));
    b.run(200).await;
    let mut sender = Sender::new(b.slot(1, Video::Screen));
    b.looks(2, Video::Screen, Layer::Low);
    b.run(200).await;
    b.film(&mut sender, &[Layer::Low, Layer::High], WHOLE, 2)
        .await;
    assert_eq!(b.shown(2), [Layer::Low]);
    b.shows(Video::Screen, None);
    b.run(300).await;
    let mut sender = Sender::new(b.slot(1, Video::Screen));
    sender.named = false;
    b.film(&mut sender, &[Layer::High], WHOLE, 5).await;
    assert_eq!(b.seen(2).last(), Some(&Layer::High));
    let last = b.said.iter().rev().find_map(|e| match e {
        Event::Shown { layer, layers, .. } => Some((*layer, *layers)),
        _ => None,
    });
    assert_eq!(last, Some((Layer::High, Layers::HIGH)));
    assert_eq!(b.shown(2).len(), 2, "said once");
}

/// What is lost on the way from the sender is no word on the line of who
/// watches; what is lost on the way to them is, and only they are told.
#[tokio::test]
async fn whose_line_loses_packets_is_told_apart() {
    let mut b = Bench::new(3).await;
    b.shows(Video::Camera, all(Video::Camera));
    b.run(200).await;
    let mut sender = Sender::new(b.slot(1, Video::Camera));
    b.looks(2, Video::Camera, Layer::High);
    b.looks(3, Video::Camera, Layer::High);
    b.run(200).await;
    let told = |b: &mut Bench, session: SessionId| -> Vec<u8> {
        let lines = b.lines.iter().filter(|(s, _)| *s == session);
        lines.map(|(_, lost)| *lost).collect()
    };
    // Every fourth packet of the sender is gone before the server has it.
    for n in 0..1_200 {
        let shot = if n < 5 { WHOLE } else { PART };
        if n % 4 == 3 {
            let (seq, ..) = sender.counts.get_mut(&Layer::High).unwrap();
            *seq += 1;
        }
        sender.send(&mut b, Layer::High, shot);
        b.step().await;
    }
    assert_eq!((told(&mut b, 2), told(&mut b, 3)), (vec![0], vec![0]));
    assert!(told(&mut b, 1).is_empty(), "who watches nothing");
    // Every fourth is gone on the way to one of those who watch.
    b.clients[1].loses = 4;
    b.film(&mut sender, &[Layer::High], PART, 2_500).await;
    let lost = told(&mut b, 2);
    assert!(
        lost.iter().any(|lost| (15..35).contains(lost)),
        "about a quarter: {lost:?}"
    );
    assert_eq!(told(&mut b, 3), [0]);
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

/// The answer names no layers, and then packets come both under the names and
/// under none: the library takes both. The first one says how the capture
/// comes, and the others are not of it; if both were, everyone who watches
/// would be moved, and told so, with every packet.
#[tokio::test]
async fn a_video_comes_in_several_or_in_one() {
    for named_first in [true, false] {
        let mut b = Bench::new(2).await;
        b.clients[0].holds = Some(vec![]);
        b.shows(Video::Screen, all(Video::Screen));
        b.run(200).await;
        let offer = b.clients[0].holds.take().unwrap().remove(0);
        let plain: String = offer
            .split_inclusive("\r\n")
            .filter(|l| !l.starts_with("a=simulcast") && !l.starts_with("a=rid"))
            .collect();
        b.answer(0, &plain);
        b.run(200).await;
        let mid = b.slot(1, Video::Screen);
        // Its low one is a stream the server heard of without a name. (The
        // library's own sender cannot keep two such on one line apart; the
        // foreign one this is about can.)
        let (nameless, named) = (88_888.into(), 77_777.into());
        let mut api = b.clients[0].rtc.direct_api();
        for (ssrc, layer) in [(nameless, Layer::Low), (named, Layer::High)] {
            api.declare_stream_tx(ssrc, None, mid, Some(Rid::from(layer.name())));
        }
        let mut api = b.peer(1).rtc.direct_api();
        api.expect_stream_rx(nameless, None, mid, None);
        b.looks(2, Video::Screen, Layer::High);
        b.run(200).await;
        let mut sender = Sender::new(mid);
        let order = if named_first {
            [Layer::High, Layer::Low]
        } else {
            [Layer::Low, Layer::High]
        };
        for layer in order.repeat(300) {
            sender.send(&mut b, layer, WHOLE);
            b.step().await;
        }
        b.run(50).await;
        let expected = if named_first {
            vec![Layer::High]
        } else {
            vec![]
        };
        assert_eq!(b.shown(2), expected, "the named first: {named_first}");
        let seen = b.seen(2);
        assert_eq!(seen.len(), 300);
        assert!(seen.iter().all(|l| *l == order[0]), "{seen:?}");
        // The next capture says anew which it is.
        b.shows(Video::Screen, all(Video::Screen));
        b.run(300).await;
        let mid = b.slot(1, Video::Screen);
        let mut sender = Sender::new(mid);
        b.film(&mut sender, &[Layer::Low, Layer::High], WHOLE, 5)
            .await;
        assert_eq!(b.seen(2), [Layer::High; 5]);
    }
}

/// However often a picture changes how it comes, who watches is told so
/// three times at once and then once a second, and in the end what holds.
#[tokio::test]
async fn a_viewer_is_not_told_without_end() {
    let mut b = Bench::new(2).await;
    let began = Instant::now();
    for n in 0..12 {
        let several = n % 2 == 0;
        b.shows(
            Video::Screen,
            several.then(|| layers::possible(Video::Screen)),
        );
        b.run(60).await;
        let mut sender = Sender::new(b.slot(1, Video::Screen));
        sender.named = several;
        if n == 0 {
            b.looks(2, Video::Screen, Layer::High);
            b.run(60).await;
        }
        b.film(&mut sender, &[Layer::High], WHOLE, 3).await;
    }
    let told = b.shown(2).len();
    let most = 3 + began.elapsed().as_secs() as usize + 1;
    assert!((3..=most).contains(&told), "{told} of at most {most}");
    b.said.clear();
    // Nothing more comes, and what is still to be said is said.
    b.run(1_800).await;
    let last = b.said.iter().rev().find_map(|e| match e {
        Event::Shown { layer, layers, .. } => Some((*layer, *layers)),
        _ => None,
    });
    assert_eq!(last, Some((Layer::High, Layers::HIGH)));
    assert_eq!(b.shown(2).len(), 1);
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

/// Nor does one who looks away and back without end, on the track that
/// stays: in one size as in several.
#[tokio::test]
async fn looking_away_and_back_all_the_time_costs_the_others_little() {
    for layers in [None, all(Video::Camera)] {
        let mut b = Bench::new(3).await;
        b.shows(Video::Camera, layers);
        b.run(200).await;
        b.watch_camera(2, 1, true);
        b.watch_camera(3, 1, true);
        b.run(200).await;
        let mut sender = Sender::new(b.slot(1, Video::Camera));
        let sent = layers.map_or(&LAYERS[..0], |_| &LAYERS[..]);
        b.film(&mut sender, sent, WHOLE, 1).await;
        b.clients[0].asked.clear();
        let begun = Instant::now();
        while begun.elapsed() < Duration::from_millis(3600) {
            b.watch_camera(3, 1, false);
            b.step().await;
            b.watch_camera(3, 1, true);
            b.film(&mut sender, sent, PART, 1).await;
        }
        // At once, after two seconds, and after four more: by looking again,
        // and by what waits for it to begin.
        let most = if begun.elapsed() < Duration::from_secs(5) {
            4
        } else {
            6
        };
        let asked = &b.clients[0].asked;
        assert!(!asked.is_empty() && asked.len() <= most, "{asked:?}");
    }
}

/// A browser hears nothing of its line once the server names a stream of a
/// video that has ended, and then sends the next one as if it had no line.
#[tokio::test]
async fn nothing_is_left_of_a_video_that_ended() {
    let mut b = Bench::new(2).await;
    b.run(300).await;
    for layers in [None, all(Video::Camera)] {
        b.shows(Video::Camera, layers);
        b.run(300).await;
        let mid = b.slot(1, Video::Camera);
        b.looks(2, Video::Camera, Layer::High);
        let mut sender = Sender::new(mid);
        sender.named = layers.is_some();
        let sent = layers.map_or(vec![Layer::High], Layers::list);
        b.film(&mut sender, &sent, WHOLE, 3).await;
        let there = |b: &mut Bench| {
            let mut api = b.peer(1).rtc.direct_api();
            let rids = sent
                .iter()
                .map(|l| sender.named.then(|| Rid::from(l.name())));
            rids.filter(|rid| api.stream_rx_by_mid(mid, *rid).is_some())
                .count()
        };
        assert_eq!(there(&mut b), sent.len());
        b.engine.handle_cmd(Cmd::VideoStop {
            session: 1,
            video: Video::Camera,
        });
        b.run(300).await;
        assert_eq!(there(&mut b), 0, "{layers:?}");
    }
}

/// What the engine's thread does for one camera and many viewers, in one
/// size and in three: 1.5 Mbit/s of the large one, 400 and 150 kbit/s of the
/// others, in packets of 1150 bytes, thirty pictures a second.
///
/// `cargo test --release -p schatter-server --lib many_viewers -- --ignored --nocapture`
/// with `VIEWERS=50`.
#[tokio::test]
#[ignore = "a measurement"]
async fn what_many_viewers_cost() {
    let viewers = std::env::var("VIEWERS").ok().and_then(|v| v.parse().ok());
    let viewers: u64 = viewers.unwrap_or(50);
    // Packets of a picture, by size.
    let packets = [(Layer::Low, 1), (Layer::Mid, 1), (Layer::High, 5)];
    println!("one camera, {viewers} viewers; a second of pictures takes the voice thread");
    for (what, several, small) in [
        ("one size, all of them", false, 0),
        ("three sizes, all look large", true, 0),
        (
            "three sizes, two of three look small",
            true,
            viewers * 2 / 3,
        ),
        ("three sizes, all look small", true, viewers),
    ] {
        let mut b = Bench::new(viewers as usize + 1).await;
        // Never what limits this.
        b.peer(1).budgets[Kind::Camera.index()] = Budget::new(1e9, Instant::now());
        b.shows(
            Video::Camera,
            several.then(|| layers::possible(Video::Camera)),
        );
        for lane in &mut b.peer(1).camera.lanes {
            *lane = Budget::new(1e9, Instant::now());
        }
        b.run(300).await;
        let mid = b.slot(1, Video::Camera);
        for viewer in 0..viewers {
            let layer = if viewer < small {
                Layer::Low
            } else {
                Layer::High
            };
            b.looks(viewer + 2, Video::Camera, layer);
            b.step().await;
        }
        b.run(600).await;
        let mut sender = Sender::new(mid);
        sender.named = several;
        let shot = |whole| Shot {
            whole,
            bytes: 1_150,
        };
        let send = |b: &mut Bench, sender: &mut Sender, whole| {
            for (layer, n) in packets {
                for i in 0..n {
                    if several || layer == Layer::High {
                        sender.send(b, layer, shot(whole && i == 0));
                    }
                }
            }
        };
        send(&mut b, &mut sender, true);
        b.run(100).await;
        let (mut spent, mut out) = (Duration::ZERO, 0usize);
        let rounds = 150;
        let mut buf = [0u8; 2000];
        for _ in 0..rounds {
            send(&mut b, &mut sender, false);
            let c = &mut b.clients[0];
            c.rtc.handle_input(Input::Timeout(Instant::now())).unwrap();
            let mut datagrams = Vec::new();
            while let Output::Transmit(t) = c.rtc.poll_output().unwrap() {
                datagrams.push(t.contents.to_vec());
            }
            let from = c.from;
            let began = Instant::now();
            for data in &datagrams {
                b.engine.handle_datagram(from, data);
            }
            b.engine.settle();
            spent += began.elapsed();
            for viewer in &b.clients[1..] {
                while let Ok((n, _)) = viewer.socket.recv_from(&mut buf) {
                    out += n;
                }
            }
        }
        let secs = f64::from(rounds) / 30.0;
        println!(
            "  {what:<38} {:>6.1} ms ({:>4.1} % of a core), {:>5.1} Mbit/s out",
            spent.as_secs_f64() * 1000.0 / secs,
            spent.as_secs_f64() * 100.0 / secs,
            out as f64 * 8.0 / 1e6 / secs,
        );
    }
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
