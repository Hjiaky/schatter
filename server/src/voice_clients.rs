//! The engine with clients that answer it: real ICE, DTLS and SRTP over
//! loopback, all in one thread.

use super::*;
use std::net::UdpSocket as Std;

#[path = "voice_layers.rs"]
mod several;

/// An engine and clients that answer it, all in one thread.
struct Bench {
    engine: Engine,
    seen: mpsc::UnboundedReceiver<Event>,
    clients: Vec<Client>,
    /// What the engine said of layers: to whom, and what.
    said: Vec<Event>,
    /// What it said of each one's line.
    lines: Vec<(SessionId, u8)>,
}
struct Client {
    session: SessionId,
    rtc: Rtc,
    from: SocketAddr,
    socket: Std,
    pending: Option<SdpPendingOffer>,
    offers: Vec<Option<(String, Option<String>)>>,
    /// The camera's slot, as the last offer named it.
    camera: Option<String>,
    /// Leaves offers unanswered, in here.
    holds: Option<Vec<String>>,
    /// RTP by mid, and every picture's packet as it came.
    got: HashMap<Mid, usize>,
    pictures: Vec<RtpPacket>,
    /// Whole pictures asked of it, by layer.
    asked: Vec<Option<Rid>>,
    stun: Vec<u8>,
    mic: Mid,
    seq: u64,
    /// Every so-many-eth packet of media sent to it is lost (0: none), of
    /// those that came so far.
    loses: usize,
    came: usize,
}

impl Bench {
    async fn new(users: usize) -> Bench {
        let provider = str0m::crypto::from_feature_flags();
        let dtls_cert = provider.dtls_provider.generate_certificate().unwrap();
        provider.install_process_default();
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = socket.local_addr().unwrap();
        let (events, seen) = mpsc::unbounded_channel();
        let engine = Engine {
            stats: Arc::default(),
            socket: Arc::new(socket),
            candidates: vec![addr],
            peers: Vec::new(),
            events,
            dirty: false,
            queue: Vec::new(),
            dtls_cert,
            rates: Rates {
                screen: 2_500_000.0,
                camera: 312_500.0,
            },
            joins: 0,
            looked: Instant::now(),
        };
        let mut b = Bench {
            engine,
            seen,
            clients: Vec::new(),
            said: Vec::new(),
            lines: Vec::new(),
        };
        for i in 0..users {
            b.join(i as u64 + 1);
        }
        b.run(200).await;
        for _ in 0..50 {
            if b.engine
                .peers
                .iter()
                .all(|p| p.pending.is_none() && p.rtc.is_connected())
            {
                break;
            }
            b.run(50).await;
        }
        assert!(b.engine.peers.iter().all(|p| p.rtc.is_connected()));
        b
    }
    fn join(&mut self, session: SessionId) {
        let socket = Std::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        socket.set_nonblocking(true).unwrap();
        let from = socket.local_addr().unwrap();
        let mut rtc = Rtc::builder()
            .clear_codecs()
            .enable_opus(true, false)
            .enable_vp8(true)
            .set_rtp_mode(true)
            .build(Instant::now());
        rtc.add_local_candidate(Candidate::host(from, "udp").unwrap());
        let mut change = rtc.sdp_api();
        let mic = change.add_media(MediaKind::Audio, Direction::SendOnly, None, None, None);
        let (offer, pending) = change.apply().unwrap();
        self.clients.push(Client {
            session,
            rtc,
            from,
            socket,
            pending: Some(pending),
            offers: vec![],
            camera: None,
            holds: None,
            got: HashMap::new(),
            pictures: Vec::new(),
            asked: Vec::new(),
            stun: vec![],
            mic,
            seq: 1,
            loses: 0,
            came: 0,
        });
        self.engine.handle_cmd(Cmd::Join {
            session,
            tag: 1,
            user: format!("u{session}"),
            channel: "c".into(),
            offer: offer.to_sdp_string(),
        });
    }
    fn answer(&mut self, i: usize, sdp: &str) {
        let c = &mut self.clients[i];
        let answer = c
            .rtc
            .sdp_api()
            .accept_offer(SdpOffer::from_sdp_string(sdp).unwrap())
            .unwrap();
        let session = c.session;
        self.engine.handle_cmd(Cmd::Answer {
            session,
            sdp: answer.to_sdp_string(),
        });
    }
    /// `ms` of time in which everything is passed around.
    async fn run(&mut self, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            self.step().await;
        }
    }
    async fn step(&mut self) {
        tokio::time::sleep(Duration::from_millis(1)).await;
        let now = Instant::now();
        self.engine.drive();
        self.engine.tell_time();
        self.engine.drive();
        while let Ok(e) = self.seen.try_recv() {
            match e {
                Event::Answer { session, sdp, .. } => {
                    let c = &mut self.clients[session as usize - 1];
                    c.rtc
                        .sdp_api()
                        .accept_answer(
                            c.pending.take().unwrap(),
                            SdpAnswer::from_sdp_string(&sdp).unwrap(),
                        )
                        .unwrap();
                }
                Event::Offer {
                    session,
                    sdp,
                    screen,
                    camera,
                    ..
                } => {
                    let i = session as usize - 1;
                    self.clients[i].camera = camera;
                    self.clients[i].offers.push(screen);
                    if let Some(h) = &mut self.clients[i].holds {
                        h.push(sdp);
                    } else {
                        self.answer(i, &sdp);
                    }
                }
                Event::Closed {
                    session, reason, ..
                } => panic!("closed {session} {reason}"),
                Event::Line { session, lost, .. } => self.lines.push((session, lost)),
                said => self.said.push(said),
            }
        }
        let mut buf = [0u8; 2000];
        for c in &mut self.clients {
            while let Ok((n, from)) = c.socket.recv_from(&mut buf) {
                let media = buf[0] >> 6 == 2 && !(192..224).contains(&buf[1]);
                c.came += usize::from(media);
                if media && c.loses > 0 && c.came.is_multiple_of(c.loses) {
                    continue;
                }
                if let Ok(r) = Receive::new(Protocol::Udp, from, c.from, &buf[..n]) {
                    c.rtc.handle_input(Input::Receive(now, r)).unwrap();
                    Self::poll(&mut self.engine, c);
                }
            }
            c.rtc.handle_input(Input::Timeout(Instant::now())).unwrap();
            Self::poll(&mut self.engine, c);
        }
    }
    fn poll(engine: &mut Engine, c: &mut Client) {
        loop {
            match c.rtc.poll_output().unwrap() {
                Output::Timeout(_) => return,
                Output::Transmit(t) => {
                    if t.contents[..2] == [0, 1] {
                        c.stun = t.contents.to_vec();
                    }
                    engine.handle_datagram(c.from, &t.contents);
                }
                Output::Event(RtcEvent::RtpPacket(p)) => {
                    let mid = c
                        .rtc
                        .direct_api()
                        .stream_rx(&p.header.ssrc)
                        .map(|s| s.mid());
                    if let Some(mid) = mid {
                        *c.got.entry(mid).or_default() += 1;
                    }
                    let kind = mid.and_then(|mid| c.rtc.media(mid)).map(|m| m.kind());
                    if kind == Some(MediaKind::Video) {
                        c.pictures.push(p);
                    }
                }
                Output::Event(RtcEvent::KeyframeRequest(request)) => c.asked.push(request.rid),
                Output::Event(_) => {}
            }
        }
    }
    fn send(&mut self, i: usize, mid: Mid) {
        let c = &mut self.clients[i];
        c.seq += 1;
        let seq = c.seq;
        let kind = c.rtc.media(mid).unwrap().kind();
        let pt = c
            .rtc
            .codec_config()
            .params()
            .iter()
            .find(|p| p.spec().codec.is_audio() == (kind == MediaKind::Audio))
            .unwrap()
            .pt();
        let mut api = c.rtc.direct_api();
        let stream = api.stream_tx_by_mid(mid, None).unwrap();
        stream.write_rtp(RtpWrite::new(
            pt,
            seq.into(),
            seq as u32 * 960,
            Instant::now(),
            vec![0x10; 50],
        ));
    }
    fn peer(&mut self, s: SessionId) -> &mut Peer {
        self.engine.peer(s).unwrap()
    }
}

/// A client's own STUN request, sent again from port after port, leaves no
/// more addresses with the library than a client has.
#[tokio::test]
async fn one_stun_request_from_many_ports_is_not_kept_for_each() {
    let mut b = Bench::new(2).await;
    let stun = b.clients[1].stun.clone();
    let known = b.peer(2).sources.len();
    assert_eq!(known, 1, "a client has one address");
    // One the client did not sign takes no place: anyone who saw a request
    // go by could use them up otherwise.
    let mut forged = stun.clone();
    let id = &mut forged[8];
    *id = !*id;
    b.engine
        .handle_datagram(SocketAddr::from(([192, 0, 2, 1], 9)), &forged);
    assert_eq!(b.peer(2).sources.len(), known);
    let sockets: Vec<Std> = (0..MAX_SOURCES + 20)
        .map(|_| Std::bind((Ipv4Addr::LOCALHOST, 0)).unwrap())
        .collect();
    for socket in &sockets {
        socket.set_nonblocking(true).unwrap();
        b.engine
            .handle_datagram(socket.local_addr().unwrap(), &stun);
        b.step().await;
    }
    b.run(20).await;
    // An address the library took a request from is one it answers.
    let answered = |socket: &&Std| socket.recv_from(&mut [0; 2000]).is_ok();
    let answered = sockets.iter().filter(answered).count();
    assert_eq!(answered, MAX_SOURCES - known);
    // Its own address goes on working, and so does everyone else's.
    let mic = b.clients[1].mic;
    let before: usize = b.clients[0].got.values().sum();
    for _ in 0..20 {
        b.send(1, mic);
        b.step().await;
    }
    b.run(20).await;
    let heard = b.clients[0].got.values().sum::<usize>() - before;
    assert_eq!(heard, 20);
}

/// What someone says goes out in the pass that took it in, not after the
/// timer has fired.
#[tokio::test]
async fn a_packet_is_passed_on_without_waiting_for_a_timer() {
    let mut b = Bench::new(2).await;
    b.run(100).await;
    let mut buf = [0u8; 2000];
    while b.clients[0].socket.recv_from(&mut buf).is_ok() {}
    b.engine.settle();
    while b.clients[0].socket.recv_from(&mut buf).is_ok() {}
    let mic = b.clients[1].mic;
    b.send(1, mic);
    let c = &mut b.clients[1];
    c.rtc.handle_input(Input::Timeout(Instant::now())).unwrap();
    Bench::poll(&mut b.engine, c);
    b.engine.settle();
    let mut rtp = 0;
    while let Ok((n, _)) = b.clients[0].socket.recv_from(&mut buf) {
        rtp += usize::from(rtp_ssrc(&buf[..n]).is_some());
    }
    assert_eq!(rtp, 1);
}

/// A late packet after a pause goes out under a number used before.
#[test]
fn no_number_is_used_twice() {
    let p = Published {
        session: 2,
        epoch: 1,
        user: "b".into(),
        channel: "c".into(),
        voice: true,
        screen: None,
        camera: false,
    };
    let mut out = TrackOut::new(&p, Kind::Voice);
    let sent: Vec<_> = [
        5_000, 5_001, 5_002, 5_003, 185_004, 185_003, 185_002, 185_005,
    ]
    .iter()
    .map(|n| out.number(*n))
    .collect();
    let some: Vec<_> = sent.iter().flatten().collect();
    let unique: HashSet<_> = some.iter().collect();
    assert_eq!(some.len(), unique.len(), "a number goes out twice");
}

/// Stopped and started again before the client answered the stop.
#[tokio::test]
async fn stop_then_start_opens_the_share_once() {
    let mut b = Bench::new(2).await;
    b.engine.handle_cmd(Cmd::VideoStart {
        video: Video::Screen,
        session: 1,
        audio: false,
        layers: None,
    });
    b.run(200).await;
    b.clients[0].offers.clear();
    let lines = b.peer(1).lines;
    b.engine.handle_cmd(Cmd::VideoStop {
        session: 1,
        video: Video::Screen,
    });
    b.engine.drive(); // the offer that takes the slots away is out
    b.engine.handle_cmd(Cmd::VideoStart {
        video: Video::Screen,
        session: 1,
        audio: false,
        layers: None,
    });
    b.run(400).await;
    let grew = b.peer(1).lines - lines;
    assert_eq!(grew, 4, "one share, one set of slots");
}

/// A viewer that keeps an offer waiting goes on receiving a share
/// it no longer watches, and the next one.
#[tokio::test]
async fn who_stopped_watching_is_sent_nothing() {
    let mut b = Bench::new(3).await;
    b.engine.handle_cmd(Cmd::VideoStart {
        video: Video::Screen,
        session: 1,
        audio: false,
        layers: None,
    });
    b.run(200).await;
    b.engine.handle_cmd(Cmd::Watch {
        session: 2,
        origin: 1,
        video: Video::Screen,
        watch: true,
        layer: Layer::High,
    });
    b.run(200).await;
    let slot = |b: &mut Bench| match b.peer(1).screen.state {
        InState::Open(v, _) => v,
        s => panic!("{s:?}"),
    };
    let video = slot(&mut b);
    let mid = b
        .peer(2)
        .outs
        .iter()
        .find(|o| o.kind == Kind::ScreenVideo)
        .unwrap()
        .mid()
        .unwrap();
    for _ in 0..20 {
        b.send(0, video);
        b.step().await;
    }
    let got = |b: &Bench| b.clients[1].got.get(&mid).copied().unwrap_or(0);
    // Something makes an offer to 2, which it does not answer ...
    b.clients[1].holds = Some(vec![]);
    b.engine.handle_cmd(Cmd::Leave { session: 3 });
    b.clients.truncate(2);
    b.run(50).await;
    assert!(b.peer(2).pending.is_some());
    // ... and it stops watching, for all to see.
    b.engine.handle_cmd(Cmd::Watch {
        session: 2,
        origin: 1,
        video: Video::Screen,
        watch: false,
        layer: Layer::High,
    });
    b.run(50).await;
    let before = got(&b);
    for _ in 0..20 {
        b.send(0, video);
        b.step().await;
    }
    let after = got(&b) - before;
    assert_eq!(after, 0, "sent to someone who is not listed as a viewer");
}

impl Bench {
    fn camera(&mut self, session: SessionId, on: bool) {
        let video = Video::Camera;
        self.engine.handle_cmd(if on {
            Cmd::VideoStart {
                session,
                video,
                audio: false,
                layers: None,
            }
        } else {
            Cmd::VideoStop { session, video }
        });
    }
    fn watch_camera(&mut self, session: SessionId, origin: SessionId, watch: bool) {
        self.engine.handle_cmd(Cmd::Watch {
            session,
            origin,
            video: Video::Camera,
            watch,
            layer: Layer::High,
        });
    }
    /// Packets client `from` sends on `mid`, and how many of them client
    /// `to` got, on whatever line.
    async fn passed(&mut self, from: usize, mid: Mid, to: usize) -> usize {
        let got = |b: &Bench| b.clients[to].got.values().sum::<usize>();
        let before = got(self);
        for _ in 0..20 {
            self.send(from, mid);
            self.step().await;
        }
        self.run(20).await;
        got(self) - before
    }
    fn slot(&mut self, session: SessionId, video: Video) -> Mid {
        match self.peer(session).video(video).state {
            InState::Open(v, _) => v,
            s => panic!("{s:?}"),
        }
    }
}

/// A camera goes to who asked for it, next to a screen of the same person
/// and apart from it, and is named in the offer as what it is.
#[tokio::test]
async fn a_camera_and_a_screen_are_watched_apart() {
    let mut b = Bench::new(3).await;
    b.camera(1, true);
    b.engine.handle_cmd(Cmd::VideoStart {
        session: 1,
        video: Video::Screen,
        audio: true,
        layers: None,
    });
    b.run(300).await;
    let (camera, screen) = (b.slot(1, Video::Camera), b.slot(1, Video::Screen));
    assert_ne!(camera, screen);
    assert_eq!(b.clients[0].camera, Some(camera.to_string()));
    // Nobody asked: nobody gets either.
    assert_eq!(b.passed(0, camera, 1).await, 0);
    assert_eq!(b.passed(0, screen, 1).await, 0);
    b.watch_camera(2, 1, true);
    b.engine.handle_cmd(Cmd::Watch {
        session: 3,
        origin: 1,
        video: Video::Screen,
        watch: true,
        layer: Layer::High,
    });
    b.run(300).await;
    assert_eq!(b.passed(0, camera, 1).await, 20);
    assert_eq!(b.passed(0, screen, 1).await, 0);
    assert_eq!(b.passed(0, camera, 2).await, 0);
    assert_eq!(b.passed(0, screen, 2).await, 20);
    let name = |b: &mut Bench, s: SessionId, kind: Kind| {
        let outs = &b.peer(s).outs;
        outs.iter()
            .find(|o| o.kind == kind)
            .map(|o| o.stream_id.clone())
    };
    assert_eq!(name(&mut b, 2, Kind::Camera), Some(camera_stream_id("u1")));
    assert_eq!(name(&mut b, 2, Kind::ScreenVideo), None);
    // The screen ends, the camera goes on.
    b.engine.handle_cmd(Cmd::VideoStop {
        session: 1,
        video: Video::Screen,
    });
    b.run(300).await;
    assert_eq!(b.passed(0, camera, 1).await, 20);
    // A moderator's mute stops it like all else.
    b.engine.handle_cmd(Cmd::SetGagged {
        session: 1,
        gagged: true,
    });
    assert_eq!(b.passed(0, camera, 1).await, 0);
}

/// Opened and closed again and again, a camera costs its viewer one line:
/// lines are never given back, and a connection has only so many.
#[tokio::test]
async fn a_camera_looked_at_again_needs_no_new_line() {
    let mut b = Bench::new(2).await;
    b.camera(1, true);
    b.run(200).await;
    let camera = b.slot(1, Video::Camera);
    b.watch_camera(2, 1, true);
    b.run(200).await;
    let lines = b.peer(2).lines;
    let offers = b.clients[1].offers.len();
    for _ in 0..40 {
        b.watch_camera(2, 1, false);
        b.step().await;
        assert_eq!(b.peer(2).watching.len(), 0);
        b.watch_camera(2, 1, true);
        b.step().await;
    }
    assert_eq!(b.passed(0, camera, 1).await, 20);
    b.watch_camera(2, 1, false);
    assert_eq!(
        b.passed(0, camera, 1).await,
        0,
        "sent to nobody who watches"
    );
    assert_eq!(
        (b.peer(2).lines, b.clients[1].offers.len()),
        (lines, offers)
    );
    // The camera goes off: now the line is given up, and the next camera is
    // asked for anew.
    b.camera(1, false);
    b.camera(1, true);
    b.run(400).await;
    assert!(b.peer(2).outs.iter().all(|o| o.kind != Kind::Camera));
    let camera = b.slot(1, Video::Camera);
    assert_eq!(b.passed(0, camera, 1).await, 0);
    b.watch_camera(2, 1, true);
    b.run(200).await;
    assert_eq!(b.passed(0, camera, 1).await, 20);
}

/// Turned off and on while a viewer keeps an offer waiting: their track is
/// of the camera that ended, whose numbers have nothing to do with the
/// next one's, so they get another.
#[tokio::test]
async fn a_new_camera_does_not_come_on_the_track_of_the_last() {
    let mut b = Bench::new(3).await;
    b.camera(1, true);
    b.watch_camera(2, 1, true);
    b.run(300).await;
    let first = b.peer(2).outs.iter().find(|o| o.kind == Kind::Camera);
    let first = first.and_then(TrackOut::mid).unwrap();
    b.clients[1].holds = Some(vec![]);
    b.engine.handle_cmd(Cmd::Leave { session: 3 });
    b.clients.truncate(2);
    b.run(50).await;
    assert!(b.peer(2).pending.is_some());
    b.camera(1, false);
    b.run(100).await;
    b.camera(1, true);
    b.run(100).await;
    b.watch_camera(2, 1, true);
    b.run(50).await;
    let camera = b.slot(1, Video::Camera);
    assert_eq!(b.passed(0, camera, 1).await, 0);
    // Now it answers, that offer and the next.
    let held = b.clients[1].holds.take().unwrap();
    for sdp in held {
        b.answer(1, &sdp);
    }
    b.run(300).await;
    assert_eq!(b.passed(0, camera, 1).await, 20);
    let now = b.peer(2).outs.iter().filter(|o| o.kind == Kind::Camera);
    let now: Vec<_> = now.filter_map(TrackOut::mid).collect();
    assert!(now.len() == 1 && now[0] != first, "{now:?}, first {first}");
}

/// What a full channel with all one may watch takes is less than a
/// connection has: it would otherwise start over the moment it began.
#[test]
fn all_one_may_have_fits_into_a_connection() {
    use crate::proto::{MAX_VOICE_MEMBERS, MAX_WATCHED};
    let (voice, video) = (weight(MediaKind::Audio), weight(MediaKind::Video));
    let own = 2 * video + voice;
    let most = (MAX_VOICE_MEMBERS - 1) * voice + MAX_WATCHED * (video + voice) + own;
    let least = (0..1000).map(|s| MAX_LINES - stagger(s)).min().unwrap();
    assert!(most <= least, "{most} of {least}");
}

/// What is counted of a share for the log: seconds at both ends, and what
/// went past the limit.
#[tokio::test]
async fn how_a_share_fared_is_counted_at_both_ends() {
    let mut b = Bench::new(2).await;
    b.engine.handle_cmd(Cmd::VideoStart {
        session: 1,
        video: Video::Screen,
        audio: false,
        layers: None,
    });
    b.run(100).await;
    b.engine.handle_cmd(Cmd::Watch {
        session: 2,
        origin: 1,
        video: Video::Screen,
        watch: true,
        layer: Layer::High,
    });
    b.run(100).await;
    let mid = b.slot(1, Video::Screen);
    let until = Instant::now() + Duration::from_millis(2500);
    while Instant::now() < until {
        b.send(0, mid);
        b.run(20).await;
    }
    let sender = &b.peer(1).fared;
    assert!(sender.up >= 2 && sender.down == 0, "{}", sender.up);
    assert_eq!((sender.over, sender.bad_up), (0, 0));
    let viewer = &b.peer(2).fared;
    assert!(viewer.down >= 2 && viewer.up == 0, "{}", viewer.down);
    assert_eq!(viewer.bad_down, 0);

    let peer = b.peer(1);
    peer.budgets[Kind::ScreenVideo.index()] = Budget::new(0.0, Instant::now());
    b.send(0, mid);
    b.run(50).await;
    assert!(b.peer(1).fared.over > 0);
}

#[test]
fn the_log_names_people_by_the_start_of_their_id() {
    assert_eq!(short("0123456789abcdef"), "01234567");
    assert_eq!(short("u1"), "u1");
}
