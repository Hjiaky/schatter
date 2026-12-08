//! The media runtime against a real server: a file of the server fetched
//! and held to what was signed; a seat that joins deafened, is heard with
//! a pause stamped as a pause, and joins again by itself when its call is
//! started over.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::{Duration, Instant};

use schatter_bot_media::clock::Clock;
use schatter_bot_media::files::{self, Fetch, File, Refused};
use schatter_bot_media::seat::{Mode, Seat, SeatEvent};
use schatter_bot_media::testing::{self, channel, wait};
use schatter_core::voice::{Call, Source, VoiceEvent};
use schatter_core::wire::{ChannelKind, Frame};
use schatter_core::{Event, Identity};

fn fetch(server: &testing::TestServer, file_key: &str, types: &'static [&'static str]) -> Fetch {
    Fetch {
        server: server.url(),
        file_key: file_key.to_owned(),
        most: 1 << 20,
        within: Duration::from_secs(10),
        types,
        extra_roots: Vec::new(),
    }
}

#[tokio::test]
async fn a_file_is_fetched_only_as_its_author_signed_it() {
    let server = testing::start(&[]).await;
    let (mut owner, ready) = testing::owner(&server).await;
    let text = channel(&ready, ChannelKind::Text);
    let bot_id = Identity::generate("Tuner").unwrap();
    let (mut bot, bot_ready) = testing::member(&server, &mut owner, &bot_id).await;

    // An Ogg file, as the server tells it by its first bytes.
    let mut data = b"OggS\0\x02".to_vec();
    data.resize(40_000, 7);
    let entry = testing::upload(&server, &mut owner, &text, "song.ogg", "audio/ogg", &data).await;
    let meta = serde_json::json!({"files": [entry]}).to_string();
    owner.say(&text, "", Some(&meta)).await.unwrap();
    let m = wait(&mut bot, |f| match f {
        Frame::Message { m } if m.verified => Some(m.clone()),
        _ => None,
    })
    .await;
    let named = files::attached(m.meta.as_deref());
    assert_eq!(named.len(), 1);
    let file = named[0].clone();

    let get = fetch(&server, &bot_ready.file_key, files::SOUND);
    assert_eq!(get.get(&file).await.unwrap(), data);

    // Larger than this bot takes: not even asked for.
    let mut small = fetch(&server, &bot_ready.file_key, files::SOUND);
    small.most = 1000;
    assert!(matches!(
        small.get(&file).await,
        Err(Refused::TooLarge { .. })
    ));
    // Of a type it does not play.
    let flac = fetch(&server, &bot_ready.file_key, &["audio/flac"]);
    assert!(matches!(flac.get(&file).await, Err(Refused::Type(_))));
    // Signed as larger than it is: what comes is not the file.
    let longer = File {
        size: file.size + 1,
        ..file.clone()
    };
    assert_eq!(get.get(&longer).await, Err(Refused::NotTheFile));
    // Signed as smaller: the server sends more than that, which is refused.
    let shorter = File {
        size: file.size - 1,
        ..file.clone()
    };
    assert!(get.get(&shorter).await.is_err());
    // A hash nobody attached here: the server gives nothing.
    let other = File {
        hash: "b".repeat(64),
        ..file.clone()
    };
    assert_eq!(get.get(&other).await, Err(Refused::NotThere));
    // A key that is not the member's.
    let stranger = fetch(&server, &"0".repeat(32), files::SOUND);
    assert_eq!(stranger.get(&file).await, Err(Refused::NotThere));
}

/// The bot's side: frames to the seat, and one frame every 20 ms by a
/// clock while the seat is up; a pause of half a second, then the server
/// starts the call over and the seat joins again.
#[tokio::test]
async fn a_seat_is_heard_deafened_and_comes_back_after_being_started_over() {
    let server = testing::start(&[]).await;
    let (mut owner, ready) = testing::owner(&server).await;
    let lounge = channel(&ready, ChannelKind::Voice);
    let bot_id = Identity::generate("Tuner").unwrap();
    let (mut bot, _) = testing::member(&server, &mut owner, &bot_id).await;
    testing::mark_bot(&mut owner, bot_id.id()).await;
    let mo_id = Identity::generate("Mo").unwrap();
    let (mut mo, _) = testing::member(&server, &mut owner, &mo_id).await;
    let owner_task = tokio::spawn(async move { while owner.next().await.is_some() {} });

    let mut mo_call = Call::join(&mo.handle(), &lounge).await.unwrap();
    let mut seat = Seat::join(&bot.handle(), &lounge, Mode::Speak);
    let voice = Source::Voice(bot_id.id().to_owned());

    let mut clock: Option<Clock> = None;
    let mut n: u32 = 0;
    let frame = std::time::Duration::from_millis(20);
    let mut times: Vec<(u32, u64)> = Vec::new();
    let mut track = None;
    let mut ups = 0;
    let mut downs = Vec::new();
    let mut deaf_seen = false;
    let mut restarted = false;
    let deadline = Instant::now() + Duration::from_secs(40);
    // 60 frames, a pause of half a second after the 30th; then the call is
    // started over and 30 more after it is back.
    loop {
        assert!(
            Instant::now() < deadline,
            "ups {ups}, downs {downs:?}, heard {:?}",
            times.iter().map(|t| t.0).collect::<Vec<_>>()
        );
        if times.last().is_some_and(|t| t.0 >= 89) {
            break;
        }
        let due = clock.as_ref().and_then(|c| c.due(frame * n));
        tokio::select! {
            _ = tokio::time::sleep_until(deadline.into()) => {}
            e = bot.next() => match e {
                Some(Event::Frame(f)) => { seat.signal(&f); }
                Some(Event::Closed(why)) => panic!("{why:?}"),
                _ => {}
            },
            e = mo.next() => match e {
                Some(Event::Frame(f)) => {
                    if let Frame::VoiceState { state } = &f
                        && state.user == bot_id.id() && state.deafened
                    {
                        deaf_seen = true;
                    }
                    mo_call.signal(&f);
                }
                Some(Event::Closed(why)) => panic!("{why:?}"),
                _ => {}
            },
            e = seat.next() => match e {
                SeatEvent::Up => {
                    ups += 1;
                    let now = Instant::now() + Duration::from_millis(300);
                    match &mut clock {
                        None => clock = Some(Clock::new(now)),
                        Some(c) => {
                            c.catch_up(frame * n, now);
                            c.resume(now);
                        }
                    }
                }
                SeatEvent::Down { why } => downs.push(why),
                SeatEvent::Gone { why } => panic!("gone: {why}"),
                SeatEvent::Keyframe => {}
            },
            e = mo_call.next() => match e {
                Some(VoiceEvent::Track { track: t, source, .. }) if source == voice => track = Some(t),
                Some(VoiceEvent::Audio { track: t, data, time, .. }) if Some(t) == track => {
                    let k: u32 = String::from_utf8_lossy(&data).trim_start_matches("frame ").parse().unwrap();
                    times.push((k, time));
                }
                Some(VoiceEvent::Closed(why)) => panic!("mo's call: {why}"),
                _ => {}
            },
            _ = async {
                match due {
                    Some(due) => tokio::time::sleep_until(due.into()).await,
                    None => std::future::pending().await,
                }
            } => {
                let due = due.unwrap();
                if seat.ready() {
                    seat.send_voice(format!("frame {n}").as_bytes(), 960, due);
                }
                n += 1;
                let c = clock.as_mut().unwrap();
                if n == 30 {
                    c.pause(due);
                    c.resume(due + Duration::from_millis(500));
                }
                if n == 60 && !restarted {
                    // The server starts the bot's call over, as it does
                    // after many arrivals in a busy channel.
                    restarted = true;
                    seat.signal(&Frame::VoiceClosed { reason: "renegotiate".into() });
                    c.pause(Instant::now());
                }
                if n > 60 && !seat.ready() {
                    n -= 1;
                }
            }
        }
    }
    owner_task.abort();
    assert!(deaf_seen, "the bot joined deafened");
    assert_eq!(ups, 2, "joined, and joined again");
    assert_eq!(downs, ["renegotiate"]);
    // Before the restart, in order, and the pause is a pause in the stamps.
    let first: Vec<&(u32, u64)> = times.iter().filter(|t| t.0 < 60).collect();
    assert!(first.windows(2).all(|w| w[0].0 < w[1].0), "in order");
    for w in first.windows(2) {
        let (a, b) = (w[0], w[1]);
        let step = b.1.wrapping_sub(a.1);
        let frames = u64::from(b.0 - a.0);
        if a.0 < 30 && b.0 >= 30 {
            // Half a second more than the frames between them.
            let extra = step - frames * 960;
            assert!(
                (23_900..=24_100).contains(&extra),
                "pause stamped as {extra}"
            );
        } else {
            assert!(step.abs_diff(frames * 960) <= 1, "{a:?} {b:?}");
        }
    }
    let after: Vec<u32> = times.iter().map(|t| t.0).filter(|k| *k >= 60).collect();
    assert!(
        after.len() >= 25,
        "heard again after the restart: {after:?}"
    );
    seat.leave().await;
}

#[tokio::test]
async fn a_large_file_is_saved_in_pieces_and_checked() {
    let server = testing::start(&[]).await;
    let (mut owner, ready) = testing::owner(&server).await;
    let text = channel(&ready, ChannelKind::Text);
    // Shaped as an MP4 (the server tells the type by `ftyp`), 1.3 MB.
    let mut data = b"\0\0\0\x18ftypisom\0\0\0\0isomiso2".to_vec();
    for i in 0..1_300_000u32 {
        data.push((i % 251) as u8);
    }
    let entry = testing::upload(&server, &mut owner, &text, "film.mp4", "video/mp4", &data).await;
    let meta = serde_json::json!({"files": [entry]}).to_string();
    owner.say(&text, "", Some(&meta)).await.unwrap();
    let m = wait(&mut owner, |f| match f {
        Frame::Message { m } if m.verified => Some(m.clone()),
        _ => None,
    })
    .await;
    let file = files::attached(m.meta.as_deref()).remove(0);
    let dir = std::env::temp_dir().join(format!("schatter-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut get = fetch(&server, &ready.file_key, files::FILM);
    get.most = 10 << 20;

    let to = dir.join("a");
    let mut steps = Vec::new();
    get.save(&file, &to, 256 * 1024, |n| steps.push(n))
        .await
        .unwrap();
    assert_eq!(std::fs::read(&to).unwrap(), data);
    assert_eq!(steps.len(), data.len().div_ceil(256 * 1024));
    assert_eq!(*steps.last().unwrap(), data.len() as u64);

    // Signed with another hash: nothing is left behind.
    let to = dir.join("b");
    let other = File {
        hash: "c".repeat(64),
        ..file.clone()
    };
    assert_eq!(
        get.save(&other, &to, 256 * 1024, |_| {}).await,
        Err(Refused::NotThere)
    );
    assert!(!to.exists());
    // Signed as larger: the server's total is not the signed size.
    let longer = File {
        size: file.size + 10,
        ..file.clone()
    };
    assert_eq!(
        get.save(&longer, &to, 256 * 1024, |_| {}).await,
        Err(Refused::NotTheFile)
    );
    assert!(!to.exists());
    // Not a film.
    let mut sound = fetch(&server, &ready.file_key, &["audio/mpeg"]);
    sound.most = 10 << 20;
    let refused = sound.save(&file, &to, 256 * 1024, |_| {}).await;
    assert!(matches!(refused, Err(Refused::Type(_))), "{refused:?}");
    assert!(!to.exists());
    let _ = std::fs::remove_dir_all(&dir);
}
