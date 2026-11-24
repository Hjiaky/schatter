//! Two games side by side, as two clients at one table would run them,
//! with the relay's one order played by the test.

use std::collections::VecDeque;

use crate::game::*;
use crate::rules::Outcome;

#[derive(Default)]
struct Rec {
    out: Vec<Vec<u8>>,
    finished: Vec<String>,
    logs: Vec<String>,
    draws: usize,
}

impl Host for Rec {
    fn send(&mut self, bytes: &[u8]) -> bool {
        self.out.push(bytes.to_vec());
        true
    }
    fn draw(&mut self, _: &[u8]) {
        self.draws += 1;
    }
    fn log(&mut self, text: &str) {
        self.logs.push(text.to_owned());
    }
    fn finish(&mut self, text: &str) {
        self.finished.push(text.to_owned());
    }
}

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

struct Table2 {
    games: [Box<Game>; 2],
    hosts: [Rec; 2],
    relay: VecDeque<(i32, Vec<u8>)>,
    now: i64,
}

impl Table2 {
    fn new() -> Self {
        let mut games = [Box::new(Game::new()), Box::new(Game::new())];
        games[0].start(2, 0);
        games[1].start(2, 1);
        Table2 {
            games,
            hosts: [Rec::default(), Rec::default()],
            relay: VecDeque::new(),
            now: 0,
        }
    }

    /// Everything sent goes to both, in one order.
    fn pump(&mut self) {
        for seat in 0..2 {
            for bytes in self.hosts[seat].out.drain(..) {
                self.relay.push_back((seat as i32, bytes));
            }
        }
        while let Some((seat, bytes)) = self.relay.pop_front() {
            for k in 0..2 {
                self.games[k].message(seat, &bytes, &mut self.hosts[k]);
            }
            for s in 0..2 {
                for bytes in self.hosts[s].out.drain(..) {
                    self.relay.push_back((s as i32, bytes));
                }
            }
        }
    }

    /// Frames until both tables are still and nothing is in flight.
    fn settle(&mut self) -> [i32; 2] {
        loop {
            self.now += 1000;
            let now = self.now;
            let [g0, g1] = &mut self.games;
            let [h0, h1] = &mut self.hosts;
            let flags = [g0.frame(now, h0), g1.frame(now, h1)];
            self.pump();
            if flags.iter().all(|f| f & FRAME_AGAIN == 0) && self.relay.is_empty() {
                return flags;
            }
        }
    }

    fn play(&mut self, rng: &mut Lcg) -> usize {
        let mut shots = 0;
        loop {
            let flags = self.settle();
            let Some(k) = (0..2).find(|&k| flags[k] & FRAME_YOUR_TURN != 0) else {
                return shots;
            };
            let x = 40 + (rng.next() % 1120) as i32;
            let y = 40 + (rng.next() % 560) as i32;
            let g = &mut self.games[k];
            g.input(IN_MOVE, x, y, 0, &mut self.hosts[k]);
            for _ in 0..(rng.next() % 20) {
                g.input(IN_KEY, 0, 0, KEY_UP, &mut self.hosts[k]);
            }
            g.input(IN_KEY, 0, 0, KEY_SPACE, &mut self.hosts[k]);
            assert_eq!(self.hosts[k].out.len(), 1, "a shot was sent");
            self.pump();
            shots += 1;
            assert!(shots <= 1000);
        }
    }
}

#[test]
fn two_games_agree_on_every_shot_and_on_the_end() {
    let mut lengths = Vec::new();
    for seed in 1..=6 {
        let mut t = Table2::new();
        let mut rng = Lcg(seed);
        let shots = t.play(&mut rng);
        lengths.push(shots);
        for n in 0..=t.games[0].rules.shots {
            assert_eq!(
                t.games[0].hash_after(n),
                t.games[1].hash_after(n),
                "seed {seed} shot {n}"
            );
        }
        assert_eq!(t.games[0].rules, t.games[1].rules);
        assert_ne!(t.games[0].rules.outcome, Outcome::Playing);
        assert_eq!(t.hosts[0].finished, t.hosts[1].finished);
        assert_eq!(t.hosts[0].finished.len(), 1, "{:?}", t.hosts[0].finished);
        assert!(t.games[0].stopped().is_none());
    }
    println!("shots per game: {lengths:?}");
}

#[test]
fn a_different_table_is_found_and_stops_the_game() {
    let mut t = Table2::new();
    let mut rng = Lcg(3);
    // One client's table is nudged by a millimetre, as a broken engine
    // might. (A nudge of one unit, 1/1024 µm, is absorbed by the break.)
    t.games[1].table.balls[5].x += crate::physics::MM;
    let flags = t.settle();
    let k = (0..2).find(|&k| flags[k] & FRAME_YOUR_TURN != 0).unwrap();
    t.games[k].input(IN_KEY, 0, 0, KEY_SPACE, &mut t.hosts[k]);
    t.pump();
    t.settle();
    let _ = &mut rng;
    // After the shot each says the hash of its table: they differ.
    for k in 0..2 {
        assert_eq!(
            t.games[k].stopped(),
            Some(Stop::Differ(1)),
            "{:?}",
            t.hosts[k].finished
        );
        assert!(t.hosts[k].finished[0].contains("differ after shot 1"));
    }
}

#[test]
fn messages_that_are_wrong_change_nothing() {
    let mut g = Box::new(Game::new());
    let mut h = Rec::default();
    g.start(2, 1);
    let before = g.hash_after(0);
    for bad in [
        vec![],
        vec![1],
        vec![1; 14],
        vec![1; 16],
        vec![2; 11],
        vec![9; 15],
        // A shot by the wrong seat, and one with the wrong number.
        Shot {
            seat: 1,
            number: 0,
            angle: 0,
            power: 1000,
            hash: before.unwrap(),
        }
        .encode()
        .to_vec(),
    ] {
        g.message(1, &bad, &mut h);
        g.message(-1, &bad, &mut h);
        g.message(7, &bad, &mut h);
    }
    let wrong_number = Shot {
        seat: 0,
        number: 5,
        angle: 0,
        power: 1000,
        hash: 0,
    }
    .encode();
    g.message(0, &wrong_number, &mut h);
    g.frame(1000, &mut h);
    assert!(g.table.settled());
    assert_eq!(g.hash_after(0), before);
    assert_eq!(g.rules.shots, 0);
    assert!(g.stopped().is_none());
}

#[test]
fn a_frame_call_does_a_bounded_amount_of_work() {
    let mut g = Box::new(Game::new());
    let mut h = Rec::default();
    g.start(2, 0);
    g.frame(0, &mut h);
    g.input(IN_KEY, 0, 0, KEY_UP, &mut h);
    g.input(IN_KEY, 0, 0, KEY_SPACE, &mut h);
    let shot = h.out.pop().unwrap();
    g.message(0, &shot, &mut h);
    let t0 = g.table.time;
    g.frame(1_000_000, &mut h);
    assert_eq!(g.table.time - t0, MAX_STEPS_PER_FRAME);
}
