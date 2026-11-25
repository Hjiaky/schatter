//! Two games side by side, as two clients at one table would run them,
//! with the relay's one order played by the test.

use std::collections::VecDeque;

use crate::game::*;
use crate::physics::{Ball, H, MM, R, W};
use crate::rules::{End, Foul, Group, Last, Outcome, What};

#[derive(Default)]
struct Rec {
    out: Vec<Vec<u8>>,
    finished: Vec<String>,
    logs: Vec<String>,
    draws: usize,
    /// The most bytes a frame's shapes took.
    most: usize,
    /// Sounds asked for: kind and volume, and how many in the last frame.
    sounds: Vec<(i32, i32)>,
}

impl Host for Rec {
    fn send(&mut self, bytes: &[u8]) -> bool {
        self.out.push(bytes.to_vec());
        true
    }
    fn draw(&mut self, shapes: &[u8]) {
        self.draws += 1;
        self.most = self.most.max(shapes.len());
    }
    fn log(&mut self, text: &str) {
        self.logs.push(text.to_owned());
    }
    fn finish(&mut self, text: &str) {
        self.finished.push(text.to_owned());
    }
    fn sound(&mut self, kind: i32, volume: i32) {
        self.sounds.push((kind, volume));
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
            let x = FINE * (40 + (rng.next() % 1120) as i32);
            let y = FINE * (40 + (rng.next() % 560) as i32);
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
        // Every frame fitted, with room to spare.
        assert!(t.hosts[0].most < 24 * 1024, "{}", t.hosts[0].most);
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
        vec![1; 15],
        vec![1; 16],
        vec![1; 18],
        vec![2; 11],
        vec![9; 17],
        // A shot by the wrong seat, and one with the wrong number.
        Shot {
            seat: 1,
            number: 0,
            angle: 0,
            power: 1000,
            spin: 0,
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
        spin: -1000,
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
    assert_eq!(i64::from(g.table.time - t0), MAX_STEPS_PER_FRAME);
}

#[test]
fn the_table_runs_with_the_clock_and_makes_up_what_a_frame_could_not_do() {
    let mut g = Box::new(Game::new());
    let mut h = Rec::default();
    g.start(2, 0);
    g.frame(0, &mut h);
    g.input(IN_KEY, 0, 0, KEY_SPACE, &mut h);
    let shot = h.out.pop().unwrap();
    g.message(0, &shot, &mut h);
    // A millisecond of the clock is one of the table, however the frames
    // cut it.
    let mut now = 0;
    for step in [16, 17, 16, 7, 1, 33] {
        let before = g.table.time;
        now += step;
        let flags = g.frame(now, &mut h);
        assert_eq!(i64::from(g.table.time - before), step);
        assert_eq!(flags & (FRAME_AGAIN | FRAME_BEHIND), FRAME_AGAIN);
    }
    // A frame that comes late does what a call may, says it is behind,
    // and the calls after it make up the rest: at once, or with the next.
    let before = g.table.time;
    now += 100;
    assert_eq!(g.frame(now, &mut h) & FRAME_BEHIND, FRAME_BEHIND);
    assert_eq!(i64::from(g.table.time - before), MAX_STEPS_PER_FRAME);
    assert_eq!(g.frame(now, &mut h) & FRAME_BEHIND, FRAME_BEHIND);
    assert_eq!(g.frame(now, &mut h) & FRAME_BEHIND, 0);
    assert_eq!(g.table.time - before, 100);
    // After a long wait the balls go on from where they were: no more is
    // made up than a quarter of a second.
    let before = g.table.time;
    now += 60_000;
    for _ in 0..20 {
        g.frame(now, &mut h);
    }
    assert_eq!(i64::from(g.table.time - before), MAX_OWED);
    // A still table owes nothing, whatever the clock says.
    while g.frame(now, &mut h) & FRAME_AGAIN != 0 {
        now += 16;
    }
    assert!(g.table.settled());
    assert_eq!(g.frame(now + 500, &mut h) & FRAME_BEHIND, 0);
}

#[test]
fn a_table_with_a_shot_waiting_hurries() {
    // One game plays a soft break to its end (nothing goes down, the turn
    // passes) and then the other seat's shot. Another, which watches, gets
    // both shots at once, as a client that was slow would: while a shot
    // waits its table does what a call may at every call, whatever the
    // clock says, and it gets to the same table.
    let mut fast = Box::new(Game::new());
    let mut slow = Box::new(Game::new());
    let (mut hf, mut hs) = (Rec::default(), Rec::default());
    fast.start(2, 1);
    slow.start(2, -1);
    let first = Shot {
        seat: 0,
        number: 0,
        angle: 0,
        power: 200,
        spin: 0,
        hash: fast.hash_after(0).unwrap(),
    }
    .encode();
    fast.message(0, &first, &mut hf);
    let mut now = 0;
    while fast.frame(now, &mut hf) & FRAME_AGAIN != 0 {
        now += 1000;
    }
    assert_eq!(fast.frame(now, &mut hf) & FRAME_YOUR_TURN, FRAME_YOUR_TURN);
    hf.out.clear();
    fast.input(IN_KEY, 0, 0, KEY_SPACE, &mut hf);
    let second = hf.out.pop().unwrap();
    fast.message(1, &second, &mut hf);
    while fast.frame(now, &mut hf) & FRAME_AGAIN != 0 {
        now += 1000;
    }

    slow.frame(0, &mut hs);
    slow.message(0, &first, &mut hs);
    slow.message(1, &second, &mut hs);
    // No time passes at all, and still the table moves, a call's worth a
    // call, and says it is behind.
    let mut calls = 0;
    while slow.rules.shots == 0 {
        let before = slow.table.time;
        let flags = slow.frame(0, &mut hs);
        if slow.rules.shots == 0 {
            assert_eq!(i64::from(slow.table.time - before), MAX_STEPS_PER_FRAME);
            assert_eq!(flags & FRAME_BEHIND, FRAME_BEHIND);
        }
        calls += 1;
        assert!(calls < 10_000);
    }
    // With nothing waiting it goes by the clock again.
    let before = slow.table.time;
    slow.frame(0, &mut hs);
    slow.frame(0, &mut hs);
    let mut now = 0;
    while slow.frame(now, &mut hs) & FRAME_AGAIN != 0 {
        now += 16;
        assert!(now < 100_000);
    }
    assert!(i64::from(slow.table.time - before) <= now + MAX_OWED);
    assert_eq!(slow.hash_after(2), fast.hash_after(2));
    assert!(slow.hash_after(2).is_some());
}

#[test]
fn the_spin_is_set_with_keys_or_the_dot_and_goes_with_the_shot() {
    let (mut g, mut h) = aimed();
    assert_eq!(g.spin(), 0);
    // W strikes higher, S lower, each held to what a cue can do.
    g.input(IN_KEY, 0, 0, KEY_W, &mut h);
    assert_eq!(g.spin(), 100);
    for _ in 0..30 {
        g.input(IN_KEY, 0, 0, KEY_S, &mut h);
    }
    assert_eq!(g.spin(), -1000);
    for _ in 0..30 {
        g.input(IN_KEY, 0, 0, KEY_W, &mut h);
    }
    assert_eq!(g.spin(), 1000);
    // The dot on the cue ball in the panel: pressed above its middle is
    // high, dragged below it low, and letting go of it is no shot.
    let power = g.power();
    let (x, y) = (VIEW_W - FINE * 294, VIEW_H - FINE * 61);
    g.input(IN_DOWN, x, y, 0, &mut h);
    assert_eq!(g.spin(), 0);
    g.input(IN_MOVE, x, y - FINE * 6, 0, &mut h);
    assert_eq!(g.spin(), 500);
    g.input(IN_MOVE, x + 5000, y + 5000, 0, &mut h);
    assert_eq!(g.spin(), -1000);
    g.input(IN_MOVE, i32::MIN, i32::MIN, 0, &mut h);
    assert_eq!(g.spin(), 1000);
    g.input(IN_MOVE, x, y + FINE * 3, 0, &mut h);
    g.input(IN_UP, x, y + FINE * 3, 0, &mut h);
    assert_eq!(g.spin(), -250);
    assert_eq!(g.power(), power);
    assert!(h.out.is_empty());
    // The shot carries it: 17 bytes, the spin after the power.
    g.input(IN_KEY, 0, 0, KEY_SPACE, &mut h);
    let shot = h.out.pop().unwrap();
    assert_eq!(shot.len(), SHOT_LEN);
    assert_eq!(i16::from_le_bytes([shot[7], shot[8]]), -250);
    // Once it is played the next is struck in the middle again.
    g.message(0, &shot, &mut h);
    assert_eq!(g.spin(), 0);
}

#[test]
fn a_spin_no_cue_can_give_is_held_to_what_one_can() {
    // What a shot says of spin is another client's word: more than the
    // most is the most.
    let play = |spin: i16| {
        let mut g = Box::new(Game::new());
        let mut h = Rec::default();
        g.start(2, 1);
        let shot = Shot {
            seat: 0,
            number: 0,
            angle: 100,
            power: 700,
            spin,
            hash: g.hash_after(0).unwrap(),
        };
        g.message(0, &shot.encode(), &mut h);
        let mut now = 0;
        while g.frame(now, &mut h) & FRAME_AGAIN != 0 {
            now += 1000;
        }
        assert!(g.stopped().is_none());
        g.hash_after(1).unwrap()
    };
    assert_eq!(play(i16::MAX), play(1000));
    assert_eq!(play(i16::MIN), play(-1000));
    assert_ne!(play(1000), play(-1000));
}

/// A game at seat 0 with the cue ball on its spot, aimed straight along
/// the table, at the cloth's height of the cue ball.
fn aimed() -> (Box<Game>, Rec) {
    let mut g = Box::new(Game::new());
    let mut h = Rec::default();
    g.start(2, 0);
    g.frame(0, &mut h);
    g.input(IN_MOVE, 2700, 960, 0, &mut h);
    (g, h)
}

fn shots(h: &Rec) -> Vec<(u16, u16)> {
    h.out
        .iter()
        .filter(|m| m.first() == Some(&MSG_SHOT))
        .map(|m| {
            (
                u16::from_le_bytes([m[3], m[4]]),
                u16::from_le_bytes([m[5], m[6]]),
            )
        })
        .collect()
}

#[test]
fn pulling_back_sets_the_power_and_only_a_pull_shoots() {
    let (mut g, mut h) = aimed();
    let held = g.power();
    // Back along the cue: power by the distance.
    g.input(IN_DOWN, 2700, 960, 0, &mut h);
    g.input(IN_MOVE, 2700 - PULL_FULL as i32 / 2, 960, 0, &mut h);
    assert_eq!(g.power(), 500);
    // Sideways and forwards are no pull at all.
    g.input(IN_MOVE, 2700, 1560, 0, &mut h);
    assert_eq!(g.power(), 0);
    g.input(IN_MOVE, 3300, 960, 0, &mut h);
    assert_eq!(g.power(), 0);
    // Let go there: a click, no shot, and the power it had.
    g.input(IN_UP, 3300, 960, 0, &mut h);
    assert!(shots(&h).is_empty());
    assert_eq!(g.power(), held);
    // Escape lets go of a pull without shooting.
    g.input(IN_DOWN, 2700, 960, 0, &mut h);
    g.input(IN_MOVE, 1500, 960, 0, &mut h);
    assert_eq!(g.power(), 1000);
    g.input(IN_KEY, 0, 0, KEY_ESCAPE, &mut h);
    g.input(IN_UP, 1500, 960, 0, &mut h);
    assert!(shots(&h).is_empty());
    assert_eq!(g.power(), held);
    // The wheel, a step at a time, held to its range.
    g.input(IN_WHEEL, 0, 0, 2, &mut h);
    assert_eq!(g.power(), held + 50);
    g.input(IN_WHEEL, 0, 0, i32::MIN, &mut h);
    assert_eq!(g.power(), held + 50 - 250);
    // At most ten steps an event, and never past full power.
    g.input(IN_WHEEL, 0, 0, i32::MAX, &mut h);
    assert_eq!(g.power(), held + 50);
    g.input(IN_WHEEL, 0, 0, 100, &mut h);
    g.input(IN_WHEEL, 0, 0, 100, &mut h);
    assert_eq!(g.power(), 1000);
    // A pull that is let go of shoots, along the cue.
    g.input(IN_DOWN, 2700, 960, 0, &mut h);
    g.input(IN_MOVE, 2400, 960, 0, &mut h);
    g.input(IN_UP, 2400, 960, 0, &mut h);
    let [(angle, power)] = shots(&h)[..] else {
        panic!("{:?}", shots(&h));
    };
    assert_eq!(power, 400);
    assert!((angle as i16).abs() < 16, "{angle}");
}

#[test]
fn input_from_far_away_or_out_of_turn_changes_nothing_it_should_not() {
    let (mut g, mut h) = aimed();
    for (x, y) in [(i32::MIN, i32::MAX), (i32::MAX, i32::MIN), (0, 0)] {
        g.input(IN_MOVE, x, y, 0, &mut h);
        g.input(IN_DOWN, x, y, 0, &mut h);
        g.input(IN_MOVE, x.wrapping_neg(), y.wrapping_neg(), 0, &mut h);
        assert!(g.power() <= 1000);
        g.input(IN_KEY, 0, 0, KEY_ESCAPE, &mut h);
        g.frame(16, &mut h);
    }
    assert!(shots(&h).is_empty());
    // The other seat cannot pull.
    let mut other = Box::new(Game::new());
    other.start(2, 1);
    other.input(IN_DOWN, 2700, 960, 0, &mut h);
    other.input(IN_MOVE, 1500, 960, 0, &mut h);
    other.input(IN_UP, 1500, 960, 0, &mut h);
    assert!(shots(&h).is_empty());
}

#[test]
fn the_panel_says_whose_turn_and_what_the_last_shot_did() {
    let (mut g, _) = aimed();
    let said = |g: &Game| {
        let (a, b) = g.status();
        (a.as_str().to_owned(), b.as_str().to_owned())
    };
    assert_eq!(said(&g).0, "Player 1 to break");
    g.rules.shots = 4;
    g.rules.turn = 1;
    g.rules.groups = [Some(Group::Solids), Some(Group::Stripes)];
    for (what, text) in [
        (
            What::Foul(Foul::First(12)),
            "Foul by Player 1: the 12 was hit first.",
        ),
        (
            What::Foul(Foul::Scratch),
            "Foul by Player 1: the cue ball went in.",
        ),
        (
            What::Foul(Foul::NoHit),
            "Foul by Player 1: no ball was hit.",
        ),
        (What::Missed, "Player 1 potted nothing."),
    ] {
        g.rules.last = Some(Last {
            seat: 0,
            what,
            took: None,
        });
        assert_eq!(said(&g), ("Player 2 to shoot".into(), text.into()));
    }
    g.rules.turn = 0;
    g.rules.last = Some(Last {
        seat: 0,
        what: What::Potted,
        took: Some(Group::Solids),
    });
    assert_eq!(said(&g).1, "Player 1 takes solids and shoots again.");
    // On the eight, once the group is gone.
    for b in 1..=7 {
        g.table.balls[b].on = false;
    }
    assert_eq!(said(&g).0, "Player 1 to shoot, on the eight");
    g.rules.outcome = Outcome::Won(1);
    g.rules.end = Some(End::EightEarly);
    assert_eq!(
        said(&g),
        (
            "Player 2 wins: Player 1 potted the eight early".into(),
            String::new()
        )
    );
}

#[test]
fn the_guide_is_drawn_from_anywhere_at_every_angle() {
    // The rack; the cue ball touching a ball; pressed into a cushion; in
    // a pocket's mouth; alone on the table.
    let place = |x: i64, y: i64| Ball::at(x, y);
    let mut tables = vec![crate::physics::Table::racked()];
    let mut t = crate::physics::Table::racked();
    t.balls[0] = place(t.balls[1].x - 2 * R, t.balls[1].y);
    tables.push(t);
    let mut t = crate::physics::Table::racked();
    t.balls[0] = place(R, H / 3);
    tables.push(t);
    let mut t = crate::physics::Table::racked();
    t.balls[0] = place(20 * MM, 20 * MM);
    tables.push(t);
    let mut t = crate::physics::Table::EMPTY;
    t.balls[0] = place(W / 2, H / 2);
    tables.push(t);
    for table in tables {
        let (mut g, mut h) = aimed();
        g.table = table;
        for _ in 0..1024 {
            g.input(IN_KEY, 0, 0, KEY_RIGHT, &mut h);
            g.frame(16, &mut h);
        }
        assert!(h.most < 24 * 1024, "{}", h.most);
    }
}

#[test]
fn a_break_klacks_the_same_on_both_sides_and_a_still_table_is_silent() {
    let mut t = Table2::new();
    t.settle();
    assert!(
        t.hosts.iter().all(|h| h.sounds.is_empty()),
        "silence before"
    );
    let k = 0;
    t.games[k].input(IN_KEY, 0, 0, KEY_UP, &mut t.hosts[k]);
    t.games[k].input(IN_KEY, 0, 0, KEY_SPACE, &mut t.hosts[k]);
    t.pump();
    t.settle();
    let heard = &t.hosts[0].sounds;
    // The cue first, then balls on balls, cushions, maybe a pocket.
    assert_eq!(heard.first().map(|s| s.0), Some(SOUND_CUE), "{heard:?}");
    assert!(heard.iter().any(|s| s.0 == SOUND_BALL), "{heard:?}");
    assert!(heard.iter().any(|s| s.0 == SOUND_CUSHION), "{heard:?}");
    for (kind, volume) in heard {
        assert!((1..=4).contains(kind), "{kind}");
        assert!((1..=1000).contains(volume), "{volume}");
    }
    // A full break: its first klack is loud.
    let first_ball = heard.iter().find(|s| s.0 == SOUND_BALL).unwrap();
    assert!(first_ball.1 > 500, "{first_ball:?}");
    // Both games computed the same table, so heard the same.
    assert_eq!(t.hosts[0].sounds, t.hosts[1].sounds);
    // Once it is still, nothing more.
    let before = t.hosts[0].sounds.len();
    for _ in 0..10 {
        t.settle();
    }
    assert_eq!(t.hosts[0].sounds.len(), before);
}

#[test]
fn a_frame_asks_for_few_sounds() {
    // A break, frame by frame as a window draws it: at most one of each
    // kind in a frame (the cue's comes with the shot).
    let mut g = Box::new(Game::new());
    let mut h = Rec::default();
    g.start(2, 0);
    g.frame(0, &mut h);
    g.input(IN_KEY, 0, 0, KEY_SPACE, &mut h);
    let shot = h.out.pop().unwrap();
    g.message(0, &shot, &mut h);
    let mut now = 0;
    for _ in 0..2000 {
        now += 16;
        h.sounds.clear();
        g.frame(now, &mut h);
        assert!(h.sounds.len() <= 3, "{:?}", h.sounds);
    }
}
