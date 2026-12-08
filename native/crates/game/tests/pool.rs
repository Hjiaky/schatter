//! Pool, the module the client ships, in the host: two instances that get
//! the same shots compute the same tables, and two game threads joined by
//! a loopback play a whole game and agree on every hash and on the end.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use schatter_core::Identity;
use schatter_game::table::{GameHandle, Loopback, Setup};
use schatter_game::{
    Ends, Event, FRAME_AGAIN, FRAME_YOUR_TURN, Game, Input, Kind, POOL, POOL_SHA256, hot_seat,
    input,
};
use sha2::Digest;

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
}

/// What a game said after each shot: "settled <n> <hash>".
fn settled(logs: &[String]) -> Vec<String> {
    logs.iter()
        .filter(|l| l.starts_with("settled "))
        .cloned()
        .collect()
}

#[test]
fn the_shipped_module_is_the_one_built() {
    let hash = hex::encode(sha2::Sha256::digest(POOL));
    assert_eq!(hash, POOL_SHA256.trim(), "run games/pool/build.sh");
}

/// Two instances, the relay played by the test: what either sends goes to
/// both, in one order. Shots are made with the pointer and keys, as a
/// person would.
struct Two {
    games: [Game; 2],
    logs: [Vec<String>; 2],
    finished: [Option<String>; 2],
    relay: VecDeque<(u32, Vec<u8>)>,
    now: i64,
    most_fuel_frame: u64,
}

impl Two {
    fn new() -> Self {
        // No rate on messages or log lines: the test plays faster than
        // people do, and the rate goes by the clock.
        let ends = Ends {
            messages_burst: 1000,
            messages_per_second: 1000,
            logs_burst: 100_000,
            logs_per_second: 100_000,
            ..Ends::default()
        };
        let games = [
            Game::start_with(POOL, 2, Some(0), ends).unwrap(),
            Game::start_with(POOL, 2, Some(1), ends).unwrap(),
        ];
        Two {
            games,
            logs: Default::default(),
            finished: Default::default(),
            relay: VecDeque::new(),
            now: 0,
            most_fuel_frame: 0,
        }
    }

    fn took(&mut self, k: usize, out: schatter_game::runtime::Output) -> i32 {
        for m in out.messages {
            self.relay.push_back((k as u32, m));
        }
        self.logs[k].extend(out.logs);
        if let Some(f) = out.finished {
            self.finished[k].get_or_insert(f);
        }
        assert!(self.games[k].dead().is_none(), "{:?}", self.games[k].dead());
        out.flags
    }

    fn pump(&mut self) {
        while let Some((seat, m)) = self.relay.pop_front() {
            for k in 0..2 {
                let out = self.games[k].message(seat, &m);
                self.took(k, out);
            }
        }
    }

    fn settle(&mut self) -> [i32; 2] {
        loop {
            self.now += 50;
            let flags = [0, 1].map(|k| {
                let out = self.games[k].frame(self.now);
                self.most_fuel_frame = self.most_fuel_frame.max(out.fuel);
                self.took(k, out)
            });
            self.pump();
            if flags.iter().all(|f| f & FRAME_AGAIN == 0) {
                return flags;
            }
        }
    }

    /// Plays until the game ends or `limit` shots; the number of shots.
    fn play(&mut self, rng: &mut Lcg, limit: usize) -> usize {
        for shot in 0..limit {
            let flags = self.settle();
            let Some(k) = (0..2).find(|&k| flags[k] & FRAME_YOUR_TURN != 0) else {
                return shot;
            };
            let (x, y) = (
                3 * (40 + (rng.next() % 1120) as i32),
                3 * (40 + (rng.next() % 560) as i32),
            );
            let out = self.games[k].input(input::MOVE, x, y, 0);
            self.took(k, out);
            for _ in 0..rng.next() % 9 {
                let out = self.games[k].input(input::KEY, 0, 0, input::UP_KEY);
                self.took(k, out);
            }
            let out = self.games[k].input(input::KEY, 0, 0, input::SPACE);
            assert_eq!(out.messages.len(), 1, "the shot went out");
            self.took(k, out);
            self.pump();
        }
        limit
    }
}

#[test]
fn the_same_shots_give_the_same_tables_in_two_instances() {
    let started = Instant::now();
    let mut shots_total = 0;
    let mut most_fuel = 0;
    for seed in 1..=8u64 {
        let mut two = Two::new();
        let mut rng = Lcg(seed);
        shots_total += two.play(&mut rng, 40);
        let (a, b) = (settled(&two.logs[0]), settled(&two.logs[1]));
        assert!(!a.is_empty());
        assert_eq!(a, b, "seed {seed}");
        assert_eq!(two.finished[0], two.finished[1]);
        most_fuel = most_fuel.max(two.most_fuel_frame);
    }
    // And again from the same seed: the same hashes as the first time.
    let replay = |seed| {
        let mut two = Two::new();
        two.play(&mut Lcg(seed), 40);
        settled(&two.logs[0])
    };
    assert_eq!(replay(5), replay(5));
    println!(
        "{shots_total} shots in {:?}; the most fuel one frame took: {most_fuel}",
        started.elapsed()
    );
    assert!(most_fuel < schatter_game::ends::FUEL / 2);
}

/// The fuel and time of one break, frame by frame.
#[test]
fn what_a_shot_costs() {
    let mut game = Game::start(POOL, 2, Some(0)).unwrap();
    game.frame(0);
    game.input(input::KEY, 0, 0, input::UP_KEY);
    for _ in 0..8 {
        game.input(input::KEY, 0, 0, input::UP_KEY);
    }
    let shot = game
        .input(input::KEY, 0, 0, input::SPACE)
        .messages
        .remove(0);
    game.message(0, &shot);
    let (mut fuel, mut frames, mut most) = (0u64, 0, 0u64);
    let started = Instant::now();
    let mut now = 0;
    loop {
        now += 40; // 40 ms of table per frame, the most a call does
        let out = game.frame(now);
        fuel += out.fuel;
        most = most.max(out.fuel);
        frames += 1;
        if out.flags & FRAME_AGAIN == 0 {
            break;
        }
    }
    let took = started.elapsed();
    println!(
        "a full-power break: {frames} frames of 40 ms, {fuel} fuel in all, at most {most} in one; {took:?} here ({:?} a frame)",
        took / frames
    );
    assert!(most < schatter_game::ends::FUEL);
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < deadline, "never: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn two_game_threads_play_a_whole_game_over_a_loopback() {
    let (a, b) = (
        Identity::generate("a").unwrap(),
        Identity::generate("b").unwrap(),
    );
    let seats = vec![a.id().to_owned(), b.id().to_owned()];
    let wasm: Arc<[u8]> = Arc::from(POOL);
    let hub = Loopback::new();
    let mut handles = Vec::new();
    for (seat, identity) in [(0, a), (1, b)] {
        let setup = Setup {
            blob: None,
            wasm: wasm.clone(),
            server: "srv".into(),
            table: "table00000000000001".into(),
            seats: seats.clone(),
            locals: vec![(seat, identity)],
        };
        let handle = GameHandle::spawn(setup, |_| Box::new(hub.link()));
        hub.attach(handle.inlet());
        handles.push(handle);
    }
    let mut logs: [Vec<String>; 2] = Default::default();
    let mut finished: [Option<String>; 2] = Default::default();
    let mut sounds = [0usize; 2];
    let mut rng = Lcg(11);
    let mut shots = 0;
    let collect = |handles: &[GameHandle],
                   logs: &mut [Vec<String>; 2],
                   finished: &mut [Option<String>; 2],
                   sounds: &mut [usize; 2]| {
        for (k, h) in handles.iter().enumerate() {
            for event in h.events() {
                match event {
                    Event::Log { text, .. } => logs[k].push(text),
                    Event::Finished(text) => finished[k] = Some(text),
                    Event::Sound(_) => sounds[k] += 1,
                    other => panic!("{other:?}"),
                }
            }
        }
    };
    while finished.iter().any(Option::is_none) {
        assert!(shots < 300, "a game that does not end");
        // Whoever's picture says it is their turn shoots.
        let mut turn = None;
        wait_for("someone's turn, or the end", || {
            collect(&handles, &mut logs, &mut finished, &mut sounds);
            turn = handles
                .iter()
                .position(|h| h.newest().is_some_and(|p| p.your_turn));
            turn.is_some() || finished.iter().all(Option::is_some)
        });
        let Some(k) = turn else { break };
        let (x, y) = (
            3 * (40 + (rng.next() % 1120) as i32),
            3 * (40 + (rng.next() % 560) as i32),
        );
        let key = |key| Input {
            kind: input::KEY,
            x: 0,
            y: 0,
            key,
        };
        handles[k].input(Input {
            kind: input::MOVE,
            x,
            y,
            key: 0,
        });
        for _ in 0..rng.next() % 9 {
            handles[k].input(key(input::UP_KEY));
        }
        handles[k].input(key(input::SPACE));
        shots += 1;
        // Until that shot has settled at both.
        let want = format!("settled {shots} ");
        wait_for("the shot settled at both", || {
            collect(&handles, &mut logs, &mut finished, &mut sounds);
            logs.iter().all(|l| l.iter().any(|t| t.starts_with(&want)))
        });
    }
    let (a, b) = (settled(&logs[0]), settled(&logs[1]));
    assert_eq!(a.len(), shots);
    assert_eq!(a, b);
    assert_eq!(finished[0], finished[1]);
    let end = finished[0].clone().unwrap();
    assert!(end.contains("wins") || end.contains("draw"), "{end}");
    // Both heard the game: at least the cue at every shot.
    assert!(sounds.iter().all(|n| *n >= shots), "{sounds:?}");
    println!(
        "{shots} shots; {end}; last {}; sounds {sounds:?}",
        a.last().unwrap()
    );
}

#[test]
fn at_one_window_every_sound_of_a_shot_is_heard() {
    // Three shots at full power, as `e2e.rs` plays its two: the break,
    // which pots a ball; the same seat again, where its cue points, off a
    // cushion into the corner; and the other seat from the head spot
    // straight into that corner. As the second and the third end, the game
    // shown turns from one seat's to the other's, and the two may get
    // there a frame apart: the pocket must be heard all the same.
    let handle = hot_seat(Arc::from(POOL), 2).unwrap();
    let key = |key| Input {
        kind: input::KEY,
        x: 0,
        y: 0,
        key,
    };
    for shot in 1..=3 {
        wait_for("a turn", || handle.newest().is_some_and(|p| p.your_turn));
        for _ in 0..8 {
            handle.input(key(input::UP_KEY));
        }
        handle.input(key(input::SPACE));
        let (mut heard, mut settled) = (Vec::new(), 0);
        let want = format!("settled {shot} ");
        wait_for("the shot settled", || {
            for event in handle.events() {
                match event {
                    Event::Sound(sound) => heard.push(sound.kind),
                    Event::Log { text, .. } if text.starts_with(&want) => settled += 1,
                    _ => {}
                }
            }
            settled == 2
        });
        // What the last frame asked for comes with it; a moment more.
        std::thread::sleep(Duration::from_millis(100));
        for event in handle.events() {
            if let Event::Sound(sound) = event {
                heard.push(sound.kind);
            }
        }
        assert_eq!(heard.first(), Some(&Kind::Cue), "{shot}: {heard:?}");
        assert_eq!(heard.iter().filter(|k| **k == Kind::Cue).count(), 1);
        if shot >= 2 {
            assert!(heard.contains(&Kind::Pocket), "{shot}: {heard:?}");
        }
        if shot == 3 {
            assert_eq!(heard, [Kind::Cue, Kind::Pocket]);
        }
    }
}
