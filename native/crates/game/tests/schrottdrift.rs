//! Schrottdrift, the module the client ships, in the host: the instances
//! of one table get the same commands and compute the same arena, in every
//! size of arena, and no call takes more than the fuel a call has.

use std::collections::VecDeque;

use schatter_game::{
    Ends, FRAME_YOUR_TURN, Game, SCHROTTDRIFT, SCHROTTDRIFT_SHA256, hot_seat, input,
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

/// What a game said after each turn: "settled <n> <hash>".
fn settled(logs: &[String]) -> Vec<String> {
    logs.iter()
        .filter(|l| l.starts_with("settled "))
        .cloned()
        .collect()
}

#[test]
fn the_shipped_module_is_the_one_built() {
    let hash = hex::encode(sha2::Sha256::digest(SCHROTTDRIFT));
    assert_eq!(
        hash,
        SCHROTTDRIFT_SHA256.trim(),
        "run games/schrottdrift/build.sh"
    );
}

/// The clients of one table, the relay played by the test: what any sends
/// goes to all, in one order.
struct Table {
    games: Vec<Game>,
    logs: Vec<Vec<String>>,
    finished: Vec<Option<String>>,
    relay: VecDeque<(u32, Vec<u8>)>,
    now: i64,
    most_fuel: u64,
    most_shapes: usize,
}

impl Table {
    fn new(seats: u32) -> Self {
        // No rate on messages or log lines: the test plays faster than
        // people do, and the rate goes by the clock.
        let ends = Ends {
            messages_burst: 1000,
            messages_per_second: 1000,
            logs_burst: 100_000,
            logs_per_second: 100_000,
            ..Ends::default()
        };
        let games: Vec<Game> = (0..seats)
            .map(|seat| Game::start_with(SCHROTTDRIFT, seats, Some(seat), ends).unwrap())
            .collect();
        Table {
            logs: vec![Vec::new(); games.len()],
            finished: vec![None; games.len()],
            games,
            relay: VecDeque::new(),
            now: 0,
            most_fuel: 0,
            most_shapes: 0,
        }
    }

    fn took(&mut self, k: usize, out: schatter_game::runtime::Output) -> i32 {
        self.most_fuel = self.most_fuel.max(out.fuel);
        if let Some(shapes) = &out.shapes {
            self.most_shapes = self.most_shapes.max(shapes.len());
        }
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
            for k in 0..self.games.len() {
                let out = self.games[k].message(seat, &m);
                self.took(k, out);
            }
        }
    }

    fn frame(&mut self) -> Vec<i32> {
        self.now += 16;
        let flags = (0..self.games.len())
            .map(|k| {
                let out = self.games[k].frame(self.now);
                self.took(k, out)
            })
            .collect();
        self.pump();
        flags
    }

    fn key(&mut self, k: usize, key: i32) {
        let out = self.games[k].input(input::KEY, 0, 0, key);
        self.took(k, out);
        self.pump();
    }

    /// Frames until someone is waited for; none once the game is over.
    fn settle(&mut self) -> Option<usize> {
        for _ in 0..20_000 {
            let flags = self.frame();
            if let Some(k) = flags.iter().position(|f| f & FRAME_YOUR_TURN != 0) {
                return Some(k);
            }
            if self.finished.iter().all(Option::is_some) {
                return None;
            }
        }
        panic!("the arena never came to rest");
    }

    /// Seat 0 sets the teams to `size` machines, in German; all say ready.
    fn ready(&mut self, size: u32) {
        self.frame();
        for k in 0..self.games.len() {
            let out = self.games[k].input(input::LANGUAGE, 0, 0, 1);
            self.took(k, out);
        }
        // The button that makes teams larger, where the lobby draws it.
        for _ in 2..size {
            let out = self.games[0].input(input::DOWN, 1880, 400, 0);
            self.took(0, out);
            self.frame();
        }
        for k in 0..self.games.len() {
            self.key(k, input::SPACE);
        }
        self.frame();
    }

    /// Turns as someone who presses about would play them.
    fn play(&mut self, rng: &mut Lcg, turns: usize) {
        for _ in 0..turns {
            let Some(k) = self.settle() else { return };
            if rng.next().is_multiple_of(2) {
                let key = i32::from(if rng.next().is_multiple_of(2) {
                    b'a'
                } else {
                    b'd'
                });
                self.key(k, key);
                for _ in 0..rng.next() % 60 {
                    self.frame();
                }
                let out = self.games[k].input(input::KEY_UP, 0, 0, key);
                self.took(k, out);
                if self.settle() != Some(k) {
                    continue;
                }
            }
            let (x, y) = ((rng.next() % 3840) as i32, 130 + (rng.next() % 1500) as i32);
            for kind in [input::DOWN, input::UP] {
                let out = self.games[k].input(kind, x, y, 0);
                self.took(k, out);
            }
            self.key(k, i32::from(b"fgc"[(rng.next() % 3) as usize]));
            self.key(k, input::SPACE);
            self.frame();
            self.frame();
            // What could not be done so ends the turn another way.
            self.key(k, i32::from(b'p'));
        }
        self.settle();
    }
}

#[test]
fn every_arena_is_computed_alike_within_a_calls_fuel() {
    for (seats, size, turns) in [(2, 2, 14), (3, 3, 12), (2, 8, 20), (8, 2, 18)] {
        let mut table = Table::new(seats);
        table.ready(size);
        table.play(&mut Lcg(u64::from(seats * 10 + size)), turns);
        let first = settled(&table.logs[0]);
        assert!(
            first.len() >= turns / 2,
            "{seats} x {size}: {} turns",
            first.len()
        );
        for logs in &table.logs {
            assert_eq!(settled(logs), first, "{seats} x {size}");
        }
        println!(
            "{seats} x {size}: {} turns; the most fuel a call took: {}; the most shapes in a frame: {}",
            first.len(),
            table.most_fuel,
            table.most_shapes
        );
        assert!(table.most_fuel < schatter_game::ends::FUEL / 2);
        assert!(table.most_shapes < schatter_game::ends::SHAPES);
    }
}

#[test]
fn the_whole_arena_is_drawn_within_a_calls_fuel() {
    // Sixteen machines in the largest arena, seen whole: the most there is to draw.
    let mut table = Table::new(2);
    table.ready(8);
    let k = table.settle().unwrap();
    table.key(k, i32::from(b'z'));
    for _ in 0..10 {
        table.frame();
    }
    println!("the most fuel a call took: {}", table.most_fuel);
    assert!(table.most_fuel < schatter_game::ends::FUEL / 2);
}

#[test]
fn it_is_played_by_as_many_as_sit_at_one_window() {
    for seats in [2, 5, 8] {
        let handle = hot_seat(std::sync::Arc::from(SCHROTTDRIFT), seats).unwrap();
        let started = std::time::Instant::now();
        let picture = loop {
            handle.frame();
            if let Some(picture) = handle.newest() {
                break picture;
            }
            assert!(started.elapsed() < std::time::Duration::from_secs(20));
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert_eq!(picture.view, (3840, 2160));
        // The lobby waits for the first seat.
        assert_eq!(picture.seat, Some(0));
        assert!(handle.events().is_empty());
    }
}
