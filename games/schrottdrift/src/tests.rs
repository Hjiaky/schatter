//! Several games side by side, as the clients at one table would run
//! them, with the relay's one order played by the test.

use std::alloc::{Layout, alloc_zeroed};
use std::collections::VecDeque;

use crate::data::*;
use crate::game::*;
use crate::world::*;

#[derive(Default)]
struct Rec {
    out: Vec<Vec<u8>>,
    finished: Vec<String>,
    logs: Vec<String>,
    /// The most bytes a frame's shapes took, and this frame's so far.
    most: usize,
    frame: usize,
    seed: u64,
    sounds: Vec<i32>,
}

impl Host for Rec {
    fn send(&mut self, bytes: &[u8]) -> bool {
        self.out.push(bytes.to_vec());
        true
    }
    fn draw(&mut self, shapes: &[u8]) {
        assert_eq!(shapes.len() % 4, 0);
        self.frame += shapes.len();
        self.most = self.most.max(self.frame);
    }
    fn log(&mut self, text: &str) {
        self.logs.push(text.to_owned());
    }
    fn finish(&mut self, text: &str) {
        self.finished.push(text.to_owned());
    }
    fn sound(&mut self, kind: i32, volume: i32) {
        assert!((1..=9).contains(&kind) && (1..=1000).contains(&volume));
        self.sounds.push(kind);
    }
    fn random(&mut self, out: &mut [u8]) {
        for b in out {
            self.seed = self
                .seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            *b = (self.seed >> 33) as u8;
        }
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

/// A game in the zeros it is made for.
fn boxed() -> Box<Game> {
    unsafe { Box::from_raw(alloc_zeroed(Layout::new::<Game>()).cast::<Game>()) }
}

struct Table {
    games: Vec<Box<Game>>,
    hosts: Vec<Rec>,
    /// The seat of each game; -1 watches.
    seats: Vec<i32>,
    relay: VecDeque<(i32, Vec<u8>)>,
    now: i64,
}

impl Table {
    /// `players` seats, each with a client, and `watchers` more who watch.
    fn new(players: i32, watchers: i32, seed: u64) -> Table {
        let mut t = Table {
            games: Vec::new(),
            hosts: Vec::new(),
            seats: Vec::new(),
            relay: VecDeque::new(),
            now: 0,
        };
        for k in 0..players + watchers {
            let seat = if k < players { k } else { -1 };
            let mut g = boxed();
            g.start(players, seat);
            t.games.push(g);
            t.hosts.push(Rec {
                seed: seed.wrapping_add(k as u64 * 77),
                ..Rec::default()
            });
            t.seats.push(seat);
        }
        t
    }

    /// Everything sent goes to all, in one order.
    fn pump(&mut self) {
        loop {
            for k in 0..self.games.len() {
                for bytes in self.hosts[k].out.drain(..) {
                    assert!(self.seats[k] >= 0, "someone who watches sent something");
                    self.relay.push_back((self.seats[k], bytes));
                }
            }
            let Some((seat, bytes)) = self.relay.pop_front() else {
                return;
            };
            for k in 0..self.games.len() {
                self.games[k].message(seat, &bytes, &mut self.hosts[k]);
            }
        }
    }

    fn frame(&mut self) -> Vec<i32> {
        self.now += 16;
        let mut flags = Vec::new();
        for k in 0..self.games.len() {
            self.hosts[k].frame = 0;
            flags.push(self.games[k].frame(self.now, &mut self.hosts[k]));
            assert!(self.games[k].shapes.count <= crate::draw::MAX_SHAPES);
        }
        self.pump();
        flags
    }

    /// Frames until someone is waited for, or the game is over.
    fn settle(&mut self) -> Option<usize> {
        for _ in 0..200_000 {
            let flags = self.frame();
            if let Some(k) = flags.iter().position(|f| f & FRAME_YOUR_TURN != 0) {
                return Some(k);
            }
            if self.games[0].stage == STAGE_PLAY
                && self.games[0].world.phase == OVER
                && !self.games[0].world.busy()
            {
                return None;
            }
            assert!(
                self.hosts.iter().all(|h| h.finished.is_empty()),
                "{:?}",
                self.hosts[0].finished
            );
        }
        panic!("the game never came to rest");
    }

    /// Presses the button `id` with `arg` of client `k`, where its layout has it.
    fn press(&mut self, k: usize, id: u8, arg: i8) {
        let mut buttons = [Btn::default(); MAX_BTN];
        let n = self.games[k].layout(&mut buttons);
        let b = buttons[..n]
            .iter()
            .find(|b| b.id == id && b.arg == arg)
            .expect("the button is there");
        self.games[k].input(IN_DOWN, b.x + b.w / 2, b.y + b.h / 2, 0, &mut self.hosts[k]);
        self.games[k].input(IN_UP, b.x + b.w / 2, b.y + b.h / 2, 0, &mut self.hosts[k]);
        self.pump();
    }

    fn key(&mut self, k: usize, key: u8) {
        self.games[k].input(IN_KEY, 0, 0, i32::from(key), &mut self.hosts[k]);
        self.pump();
    }

    /// Everyone says ready with what the lobby starts with; seat 0 picked `size`.
    fn ready(&mut self, size: u8) {
        self.frame();
        for _ in 0..16 {
            let by = (size as i8 - self.games[0].my_size as i8).signum();
            if by == 0 {
                break;
            }
            self.press(0, B_SIZE, by);
        }
        assert_eq!(self.games[0].my_size, size);
        for k in 0..self.games.len() {
            if self.seats[k] >= 0 {
                self.key(k, b' ');
            }
        }
        self.frame();
        assert!(self.games.iter().all(|g| g.stage == STAGE_PLAY));
    }

    /// A turn as someone who presses about would play it.
    fn turn(&mut self, k: usize, rng: &mut Lcg) {
        let before = self.games[k].world.turn;
        if rng.next().is_multiple_of(3) {
            let key = if rng.next().is_multiple_of(2) {
                b'a'
            } else {
                b'd'
            };
            self.key(k, key);
            for _ in 0..(rng.next() % 90) {
                self.frame();
            }
            self.games[k].input(IN_KEY_UP, 0, 0, i32::from(key), &mut self.hosts[k]);
            if rng.next().is_multiple_of(3) {
                self.key(k, b"qwe"[(rng.next() % 3) as usize]);
            }
            if self.settle() != Some(k) {
                return;
            }
        }
        for _ in 0..3 {
            if self.games[k].world.turn != before || !self.games[k].my_turn() {
                return;
            }
            match rng.next() % 4 {
                0 => self.key(k, b'g'),
                1 => {
                    for _ in 0..(rng.next() % 4) {
                        self.key(k, b'c');
                    }
                }
                _ => self.key(k, b'f'),
            }
            let x = (rng.next() % VIEW_W as u32) as i32;
            let y = (rng.next() % HUD_Y as u32) as i32;
            self.games[k].input(IN_DOWN, x, y, 0, &mut self.hosts[k]);
            self.games[k].input(IN_UP, x, y, 0, &mut self.hosts[k]);
            self.key(k, b' ');
            self.frame();
            self.frame();
        }
        if self.games[k].world.turn == before && self.games[k].my_turn() {
            self.key(k, b'p');
        }
    }

    /// A whole match. Returns the turns played.
    fn play(&mut self, rng: &mut Lcg) -> u16 {
        while let Some(k) = self.settle() {
            self.turn(k, rng);
            self.agree();
        }
        self.agree();
        self.games[0].world.turn
    }

    /// Every client has the same arena at the turns all have reached.
    fn agree(&self) {
        let turn = self.games.iter().map(|g| g.world.turn).min().unwrap();
        for g in &self.games {
            assert_eq!(g.stopped, 0);
            assert_eq!(g.hash_of(turn), self.games[0].hash_of(turn), "turn {turn}");
        }
    }
}

#[test]
fn a_duel_starts_in_the_small_arena_with_everyone_standing() {
    let mut t = Table::new(2, 0, 1);
    t.ready(2);
    let w = &t.games[0].world;
    assert_eq!((w.arena, w.nf, w.teams, w.size), (ARENA_NIET, 4, 2, 2));
    assert!(!w.busy());
    for i in 0..w.nf {
        let f = w.fighter(i).unwrap();
        assert!(w.fits(f.x, f.y) && w.grounded(f.x, f.y), "machine {i}");
        assert_eq!(f.hp, 100);
        assert_eq!(f.team, i / 2);
    }
    // Both teams have one machine on either side.
    for team in 0..2 {
        let left = w.fighter(team * 2).unwrap();
        let right = w.fighter(team * 2 + 1).unwrap();
        assert!(left.x < w.w * CELL / 2);
        assert!(right.x >= w.w * CELL / 2);
    }
    // Every item starts with a team charge.
    assert!(w.inv[0].iter().all(|n| *n == 1));
    assert_eq!(w.inv[0][usize::from(BANANA)], 1);
    assert_eq!(w.inv[0][usize::from(RELIC)], 1);
    assert_eq!(t.games[0].hash_of(0), t.games[1].hash_of(0));
}

#[test]
fn every_size_has_its_arena_and_ground_under_every_machine() {
    for (players, size, arena) in [
        (2, 1, ARENA_NIET),
        (2, 4, ARENA_KRAN),
        (3, 3, ARENA_KRAN),
        (2, 8, ARENA_SCHMELZ),
        (4, 4, ARENA_SCHMELZ),
        (8, 2, ARENA_SCHMELZ),
        (5, 3, ARENA_SCHMELZ),
    ] {
        let mut t = Table::new(players, 0, 5);
        t.ready(size);
        let w = &t.games[0].world;
        assert_eq!(w.arena, arena, "{players} x {size}");
        assert_eq!(i32::from(w.nf), players * i32::from(size));
        assert!(
            !w.busy(),
            "{players} x {size}: something moves at the start"
        );
        for i in 0..w.nf {
            let f = w.fighter(i).unwrap();
            assert!(
                w.fits(f.x, f.y) && w.grounded(f.x, f.y),
                "{players} x {size}: machine {i}"
            );
            assert!(f.y < w.death_y - 2 * U);
            for o in 0..i {
                let other = w.fighter(o).unwrap();
                assert!(
                    (other.x - f.x).abs() > U || (other.y - f.y).abs() > U,
                    "{players} x {size}: {o} and {i} share a place"
                );
            }
        }
    }
}

#[test]
fn whole_matches_end_and_every_client_agrees() {
    for (players, size, seed) in [(2, 2, 11u64), (2, 1, 12), (3, 2, 13), (2, 4, 14)] {
        let mut t = Table::new(players, 1, seed);
        t.ready(size);
        let turns = t.play(&mut Lcg(seed));
        assert!(turns > 3, "{turns} turns");
        for h in &t.hosts {
            assert_eq!(h.finished.len(), 1, "{:?}", h.finished);
            assert!(
                h.finished[0].starts_with("Schrottdrift: "),
                "{}",
                h.finished[0]
            );
            assert!(h.most < 1024 * 1024, "a frame of {} bytes", h.most);
        }
        // Someone who watches saw the same match.
        let last = t.games[0].world.turn;
        assert_eq!(
            t.games.last().unwrap().hash_of(last),
            t.games[0].hash_of(last)
        );
    }
}

#[test]
fn a_large_match_runs_too() {
    let mut t = Table::new(2, 0, 21);
    t.ready(8);
    let mut rng = Lcg(21);
    for _ in 0..40 {
        let Some(k) = t.settle() else { break };
        t.turn(k, &mut rng);
        t.agree();
    }
    assert!(t.games[0].world.turn >= 16);
    assert!(t.hosts[0].most < 1024 * 1024);
}

#[test]
fn the_same_presses_give_the_same_match() {
    let run = || {
        let mut t = Table::new(2, 0, 31);
        t.ready(2);
        let mut rng = Lcg(31);
        for _ in 0..12 {
            let Some(k) = t.settle() else { break };
            t.turn(k, &mut rng);
        }
        t.settle();
        (t.games[0].world.turn, t.games[0].world.hash())
    };
    assert_eq!(run(), run());
}

#[test]
fn a_slow_client_catches_up_to_the_same_arena() {
    // One client gets frames a tenth as often as the other.
    let mut t = Table::new(2, 0, 41);
    t.ready(2);
    let mut rng = Lcg(41);
    for round in 0..10 {
        let Some(k) = t.settle() else { break };
        t.turn(k, &mut rng);
        for n in 0..400 {
            t.now += 16;
            t.hosts[0].frame = 0;
            t.games[0].frame(t.now, &mut t.hosts[0]);
            if n % 10 == 0 {
                t.hosts[1].frame = 0;
                t.games[1].frame(t.now, &mut t.hosts[1]);
            }
            t.pump();
        }
        t.settle();
        t.agree();
        assert!(t.games[0].world.turn > 0 || round == 0);
    }
}

fn cmd(kind: u8, turn: u16, body: &[u8]) -> Vec<u8> {
    let mut b = vec![kind];
    b.extend_from_slice(&turn.to_le_bytes());
    b.extend_from_slice(body);
    b
}

fn act(turn: u16, fighter: u8, action: u8, angle: u16, power: u16, tx: i32, ty: i32) -> Vec<u8> {
    let mut body = vec![fighter, action];
    body.extend_from_slice(&angle.to_le_bytes());
    body.extend_from_slice(&power.to_le_bytes());
    body.extend_from_slice(&tx.to_le_bytes());
    body.extend_from_slice(&ty.to_le_bytes());
    cmd(MSG_ACT, turn, &body)
}

/// A started duel and whose turn it is first.
fn duel(size: u8, seed: u64) -> (Table, u8) {
    let mut t = Table::new(2, 0, seed);
    t.ready(size);
    t.settle();
    let team = t.games[0].world.team;
    (t, team)
}

impl Table {
    /// A message as `seat` would have sent it, to everyone.
    fn say(&mut self, seat: u8, bytes: Vec<u8>) {
        self.relay.push_back((i32::from(seat), bytes));
        self.pump();
    }

    fn rest(&mut self) {
        for _ in 0..100_000 {
            self.frame();
            if !self.games[0].world.busy() {
                return;
            }
        }
        panic!("the arena never came to rest");
    }
}

#[test]
fn what_is_not_a_players_to_do_changes_nothing() {
    let (mut t, team) = duel(2, 51);
    let other = 1 - team;
    let before = t.games[0].world.hash();
    let mine = team * 2;
    let theirs = other * 2;
    let turn = t.games[0].world.turn;
    // Out of turn; with someone else's machine; for a turn that is not on;
    // an action there is not; a reserved action; a lobby
    // message in the match; a seat there is not; lengths that are none.
    t.say(other, cmd(MSG_WALK, turn, &[theirs, 1, 40, 0]));
    t.say(other, act(turn, theirs, 0, 8000, 500, 0, 0));
    t.say(team, cmd(MSG_WALK, turn, &[theirs, 1, 40, 0]));
    t.say(team, act(turn, theirs, 0, 8000, 500, 0, 0));
    t.say(team, cmd(MSG_WALK, turn + 1, &[mine, 1, 40, 0]));
    t.say(team, act(turn + 7, mine, 0, 8000, 500, 0, 0));
    t.say(team, act(turn, mine, 99, 8000, 500, 0, 0));
    t.say(team, act(turn, mine, 1, 8000, 500, 0, 0));
    t.say(team, act(turn, 200, 0, 8000, 500, 0, 0));
    t.say(team, cmd(MSG_JUMP, turn, &[77, 1]));
    t.say(team, vec![MSG_READY; READY_LEN]);
    t.say(team, vec![MSG_SIZE, 8]);
    t.say(team, vec![]);
    t.say(team, vec![MSG_ACT, 0, 0, 1]);
    t.say(team, vec![0xff; 4096]);
    t.relay.push_back((9, cmd(MSG_END, turn, &[])));
    t.relay.push_back((-1, cmd(MSG_END, turn, &[])));
    t.pump();
    t.rest();
    for g in &t.games {
        assert_eq!(g.world.hash(), before);
        assert_eq!(g.world.turn, turn);
        assert_eq!(g.stopped, 0);
    }
    // Aimed at places as far away as a number goes: nothing breaks.
    for (tx, ty) in [(i32::MAX, i32::MIN), (i32::MIN, i32::MAX), (0, 0)] {
        for action in 0..ACT_ITEM + ITEMS as u8 {
            t.say(
                team,
                act(
                    t.games[0].world.turn,
                    t.games[0].world.team * 2,
                    action,
                    0xffff,
                    0xffff,
                    tx,
                    ty,
                ),
            );
            t.rest();
        }
    }
    t.agree();
}

#[test]
fn noise_from_a_seat_never_breaks_a_game() {
    let (mut t, _) = duel(2, 61);
    let mut rng = Lcg(61);
    for _ in 0..4000 {
        let len = (rng.next() % 24) as usize;
        let mut bytes: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
        if let Some(first) = bytes.first_mut() {
            *first %= 9;
        }
        if bytes.len() > 2 && rng.next().is_multiple_of(2) {
            // Often for the turn that is on, so that some of it is taken.
            let turn = t.games[0].world.turn.to_le_bytes();
            bytes[1] = turn[0];
            bytes[2] = turn[1];
        }
        t.relay.push_back(((rng.next() % 3) as i32, bytes));
        t.pump();
        if rng.next().is_multiple_of(4) {
            t.frame();
        }
        if t.games[0].stopped != 0 {
            // By too much at once, or by a hash that is not the arena's:
            // neither is what an honest client sends.
            assert!(matches!(t.games[0].stopped, STOP_OVERRUN | STOP_DIFFER));
            return;
        }
    }
    t.rest();
    assert_eq!(t.games[0].world.hash(), t.games[1].world.hash());
}

#[test]
fn a_lobby_takes_only_teams_that_can_be() {
    let mut t = Table::new(2, 0, 71);
    t.frame();
    let mut ready = vec![MSG_READY, 2];
    ready.extend_from_slice(&[0, 1, 2, 3, 4, 5, 6, 7]);
    ready.extend_from_slice(&[0, 1]);
    ready.extend_from_slice(&[9; 8]);
    // A skin twice or an unknown skin.
    for (at, v) in [(3, 0u8), (4, 8)] {
        let mut bad = ready.clone();
        bad[at] = v;
        t.say(1, bad);
        assert!(!t.games[0].ready[1]);
    }
    t.say(1, ready.clone());
    assert!(t.games[0].ready[1]);
    // Said once; and a size only seat 0 says, held to what the table has room for.
    let mut again = ready.clone();
    again[2..10].copy_from_slice(&[7, 6, 5, 4, 3, 2, 1, 0]);
    t.say(1, again);
    t.say(1, vec![MSG_SIZE, 5]);
    assert_eq!(t.games[0].size, 2);
    t.say(0, vec![MSG_SIZE, 200]);
    assert_eq!(t.games[0].size, 8);
    ready[1] = 99;
    t.say(0, ready);
    let w = &t.games[1].world;
    assert_eq!(t.games[1].stage, STAGE_PLAY);
    assert_eq!((w.size, w.nf, w.fighters[8].model), (8, 16, 0));
}

#[test]
fn only_two_to_eight_can_play() {
    for seats in [0, 1, 9, 16, -3] {
        let mut g = boxed();
        let mut host = Rec::default();
        g.start(seats, 0);
        g.frame(0, &mut host);
        g.message(0, &[MSG_READY; READY_LEN], &mut host);
        g.input(IN_KEY, 0, 0, 32, &mut host);
        assert_eq!(host.finished.len(), 1);
        assert!(host.out.is_empty());
    }
}

/// Puts the machine `i` on flat ground made for the test, at cell (`cx`, `cy`).
fn place(w: &mut World, i: usize, cx: i32, cy: i32) {
    for x in cx - 6..cx + 6 {
        w.set(x, cy, STEEL);
    }
    let f = &mut w.fighters[i];
    f.x = cx * CELL;
    f.y = cy * CELL;
    f.ground = true;
    f.vx = 0;
    f.vy = 0;
}

#[test]
fn a_grenade_hurts_by_distance_and_not_behind_cover() {
    let (mut t, team) = duel(2, 81);
    let me = usize::from(team) * 2;
    let foe = usize::from(1 - team) * 2;
    for g in &mut t.games {
        let w = &mut g.world;
        for y in 0..w.h {
            for x in 0..w.w {
                w.set(x, y, EMPTY);
            }
        }
        w.wind = 0;
        place(w, me, 100, 100);
        place(w, me + 1, 60, 100);
        place(w, foe, 140, 100);
        // The other foe stands behind a wall of steel, as near to where the shot lands.
        place(w, foe + 1, 152, 100);
        for x in 40..170 {
            w.set(x, 100, STEEL);
        }
        for y in 80..100 {
            for x in 146..148 {
                w.set(x, y, STEEL);
            }
        }
    }
    let turn = t.games[0].world.turn;
    // Straight at the foe's feet, 5 U away.
    t.say(team, act(turn, me as u8, ACT_SHOT, 0, 1000, 0, 0));
    t.rest();
    t.agree();
    let w = &t.games[0].world;
    assert_eq!(w.fighters[foe].hp, 65, "a direct hit");
    assert_eq!(w.fighters[foe + 1].hp, 100, "cover holds");
    assert_eq!(w.fighters[me].hp, 100);
    assert_eq!(w.turn, turn + 1);
    assert!(w.fighters[me].acted);
}

#[test]
fn a_fall_hurts_from_three_units_and_the_line_ends_it() {
    let (mut t, team) = duel(2, 91);
    let me = usize::from(team) * 2;
    for g in &mut t.games {
        let w = &mut g.world;
        for y in 0..w.h {
            for x in 0..w.w {
                w.set(x, y, EMPTY);
            }
        }
        place(w, me, 100, 60);
        place(w, me + 1, 200, 60);
        place(w, 2 - me, 300, 60);
        place(w, 3 - me, 340, 60);
        // Ground five U below the first, none below the second.
        for x in 80..120 {
            w.set(x, 100, STEEL);
        }
        for x in 94..106 {
            w.set(x, 60, EMPTY);
        }
        for x in 190..210 {
            w.set(x, 60, EMPTY);
        }
    }
    t.rest();
    t.agree();
    let w = &t.games[0].world;
    assert_eq!(w.fighters[me].hp, 85, "5 U: three more than two");
    assert!(!w.fighters[me + 1].alive, "below the line");
    assert_eq!(w.phase, PLAY);
}

#[test]
fn a_machine_can_use_a_skill_from_another_skin() {
    let (mut t, team) = duel(1, 101);
    assert_eq!(t.games[0].world.fighters[usize::from(team)].model, KLINK);
    let wind_shot = ACT_ITEM + BASE_ITEMS as u8 + LOTSE;
    let turn = t.games[0].world.turn;
    t.say(team, act(turn, team, wind_shot, 16384, 300, 0, 0));
    t.rest();
    let w = &t.games[0].world;
    assert!(!w.can(team, wind_shot));
    assert_eq!(w.turn, turn + 1);
    assert_eq!(w.team, 1 - team);
}

#[test]
fn rounds_change_who_opens_and_a_team_without_anyone_is_passed_over() {
    let (mut t, first) = duel(2, 111);
    let mut order = Vec::new();
    for _ in 0..8 {
        let w = &t.games[0].world;
        order.push((w.round, w.team));
        t.say(w.team, cmd(MSG_END, w.turn, &[]));
        t.rest();
    }
    let other = 1 - first;
    assert_eq!(
        order,
        [
            (1, first),
            (1, other),
            (1, first),
            (1, other),
            (2, other),
            (2, first),
            (2, other),
            (2, first)
        ]
    );
    // One of a team is out: the other team moves twice at the end of the round.
    for g in &mut t.games {
        g.world.fighters[usize::from(first) * 2].alive = false;
    }
    let mut order = Vec::new();
    for _ in 0..3 {
        let w = &t.games[0].world;
        order.push((w.round, w.team));
        t.say(w.team, cmd(MSG_END, w.turn, &[]));
        t.rest();
    }
    assert_eq!(order, [(3, first), (3, other), (3, other)]);
    assert_eq!(t.games[0].world.round, 4);
}

#[test]
fn a_boom_comes_down_when_its_supports_are_gone() {
    let mut t = Table::new(2, 0, 121);
    t.ready(4);
    t.settle();
    let team = t.games[0].world.team;
    let me = team * 4;
    let supports: Vec<usize> = {
        let w = &t.games[0].world;
        assert_eq!(w.arena, ARENA_KRAN);
        assert_eq!(w.segs[0].state, 1);
        (0..MAX_STRUCT)
            .filter(|s| {
                w.structs[*s].on && w.structs[*s].seg == 0 && w.structs[*s].kind == S_SUPPORT
            })
            .collect()
    };
    assert_eq!(supports.len(), 2);
    let was = t.games[0].world.segs[0].y0;
    // Echo stands on the deck by the joint and marks it; the strut is too far.
    for g in &mut t.games {
        let w = &mut g.world;
        // Leave the left deck clear for this shot even when the arena
        // normally interleaves teams.
        let mut spectators = (0..w.nf).filter(|&i| i != me && i != me + 1);
        for slot in 8..usize::from(w.nspawn) {
            let Some(i) = spectators.next() else { break };
            let (sx, sy) = w.spawns[slot];
            let x = i32::from(sx) * CELL + CELL / 2;
            let mut y = i32::from(sy) * CELL;
            while !w.fits(x, y) || !w.grounded(x, y) {
                y += CELL;
            }
            let f = &mut w.fighters[usize::from(i)];
            f.x = x;
            f.y = y;
            f.fall_from = y;
        }
        for (i, x) in [(me, 60), (me + 1, 92)] {
            let f = &mut w.fighters[usize::from(i)];
            f.model = ECHO;
            f.x = x * CELL;
            f.y = 104 * CELL;
        }
        w.wind = 0;
    }
    let turn = t.games[0].world.turn;
    t.say(
        team,
        act(turn, me, ACT_ITEM + BASE_ITEMS as u8 + ECHO, 0, 0, 0, 0),
    );
    t.rest();
    {
        let w = &t.games[0].world;
        assert_eq!(w.turn, turn);
        assert!(t.games[usize::from(team)].my_turn());
        assert_eq!(w.structs[supports[0]].mark, team + 1);
        assert_eq!(w.structs[supports[1]].mark, 0);
        assert_eq!(w.inv[usize::from(team)][BASE_ITEMS + usize::from(ECHO)], 1);
    }
    t.say(team, cmd(MSG_END, turn, &[]));
    t.rest();
    let w = &t.games[0].world;
    t.say(w.team, cmd(MSG_END, w.turn, &[]));
    t.rest();
    // The team's other machine lobs a grenade beside the joint: marked, it
    // takes half as much again.
    let turn = t.games[0].world.turn;
    assert_eq!(t.games[0].world.team, team);
    t.say(team, act(turn, me + 1, ACT_SHOT, 0, 400, 0, 0));
    t.rest();
    t.agree();
    let left = t.games[0].world.structs[supports[0]].hp;
    assert_eq!(left, 7, "22 from the grenade, and half as much again");
    assert_eq!(
        t.games[0].world.segs[0].state, 1,
        "it stands while a support does"
    );
    // With the strut gone and the joint about to break, the next grenade
    // brings the boom down.
    for g in &mut t.games {
        let w = &mut g.world;
        let st = w.structs[supports[1]];
        for cy in i32::from(st.y)..i32::from(st.y + st.h) {
            for cx in i32::from(st.x)..i32::from(st.x + st.w) {
                w.set(cx, cy, EMPTY);
            }
        }
        w.structs[supports[1]].on = false;
        w.structs[supports[0]].hp = 1;
        w.fighters[usize::from(me) + 2].x = 36 * CELL;
        w.fighters[usize::from(me) + 2].y = 104 * CELL;
    }
    let w = &t.games[0].world;
    t.say(w.team, cmd(MSG_END, w.turn, &[]));
    t.rest();
    let w = &t.games[0].world;
    assert_eq!(w.team, team);
    // A lob of 8 U, over the other machines, onto the joint.
    t.say(team, act(w.turn, me + 2, ACT_SHOT, 8192, 575, 0, 0));
    t.rest();
    t.agree();
    let w = &t.games[0].world;
    assert!(!w.structs[supports[0]].on);
    assert_eq!(w.segs[0].state, 3);
    assert!(
        w.segs[0].y0 > was + 40,
        "it fell {} cells",
        w.segs[0].y0 - was
    );
    // It is ground now, and whoever was in its way stands free.
    assert!(
        (0..=5).any(|d| w.cell(i32::from(w.segs[0].x1) - 4, i32::from(w.segs[0].y0) + d) == SOFT)
    );
    for i in 0..w.nf {
        if let Some(f) = w.fighter(i) {
            assert!(w.fits(f.x, f.y));
        }
    }
}

#[test]
fn crates_come_by_the_round_and_are_picked_up_once_a_turn() {
    let (mut t, _) = duel(2, 131);
    // Teams of two: one crate every second round, from round 2.
    for _ in 0..4 {
        let w = &t.games[0].world;
        assert!(!w.crates[0].on);
        t.say(w.team, cmd(MSG_END, w.turn, &[]));
        t.rest();
    }
    let w = &t.games[0].world;
    assert_eq!(w.round, 2);
    assert!(w.crates[0].on);
    assert_eq!(w.next_wave().0, 4);
    let (team, turn) = (w.team, w.turn);
    let me = team * 2;
    let (px, py) = w.peds[0];
    let before: u32 = w.inv[usize::from(team)].iter().map(|n| u32::from(*n)).sum();
    for g in &mut t.games {
        let f = &mut g.world.fighters[usize::from(me)];
        f.x = (i32::from(px) - 10) * CELL;
        f.y = i32::from(py) * CELL - 8 * CELL;
        f.ground = false;
    }
    t.rest();
    t.say(team, cmd(MSG_WALK, turn, &[me, 1, 100, 0]));
    t.rest();
    t.agree();
    let w = &t.games[0].world;
    assert!(!w.crates[0].on);
    let after: u32 = w.inv[usize::from(team)].iter().map(|n| u32::from(*n)).sum();
    assert_eq!(after, before + 1);
    assert_eq!(w.cur, me);
}

#[test]
fn walking_and_jumping_can_exceed_the_old_limit() {
    let (mut t, team) = duel(2, 141);
    let me = team * 2;
    for g in &mut t.games {
        let w = &mut g.world;
        for y in 0..w.h {
            for x in 0..w.w {
                w.set(x, y, if y == 150 { STEEL } else { EMPTY });
            }
        }
        for i in 0..4 {
            let f = &mut w.fighters[i];
            f.x = (60 + 80 * i as i32) * CELL;
            f.y = 150 * CELL;
        }
    }
    let from = t.games[0].world.fighters[usize::from(me)].x;
    let turn = t.games[0].world.turn;
    for _ in 0..12 {
        t.say(team, cmd(MSG_WALK, turn, &[me, 1, 255, 255]));
        t.rest();
    }
    t.say(team, cmd(MSG_JUMP, turn, &[me, 2]));
    t.rest();
    t.agree();
    let w = &t.games[0].world;
    assert!(w.fighters[usize::from(me)].x - from > 12 * U);
    assert_eq!(w.turn, turn);
}

#[test]
fn a_turn_ends_when_its_time_is_up() {
    let (mut t, team) = duel(2, 151);
    let turn = t.games[0].world.turn;
    for _ in 0..(TURN_MS / 16 + 20) {
        t.frame();
    }
    t.rest();
    let w = &t.games[0].world;
    assert_eq!(w.turn, turn + 1);
    assert_eq!(w.team, 1 - team);
    // The first of the team that could have moved is the one that did.
    assert!(w.fighters[usize::from(team) * 2].acted);
    assert!(!w.fighters[usize::from(team) * 2 + 1].acted);
}

#[test]
fn games_that_differ_stop() {
    let (mut t, team) = duel(2, 161);
    t.games[1].world.fighters[0].hp = 99;
    let turn = t.games[0].world.turn;
    t.say(team, cmd(MSG_END, turn, &[]));
    t.rest();
    t.frame();
    assert_eq!(t.games[0].stopped, STOP_DIFFER);
    assert!(t.hosts[0].finished[0].starts_with("Stopped: your games differ after turn 1"));
}

#[test]
fn the_lobby_is_pressed_where_it_is_drawn() {
    let mut t = Table::new(2, 0, 171);
    t.frame();
    // Choose the Mull skin, then ready.
    t.games[0].input(IN_DOWN, 1500, 700, 0, &mut t.hosts[0]);
    assert_eq!(t.games[0].my_order[0], MULL);
    t.games[0].input(IN_DOWN, 3300, 1500, 0, &mut t.hosts[0]);
    assert!(t.games[0].sent_ready);
    t.pump();
    assert!(t.games[1].ready[0] && !t.games[1].ready[1]);
}

#[test]
fn the_special_bombs_play_their_sounds_on_every_client() {
    for (item, angle, sounds) in [(BANANA, 49152, &[5][..]), (RELIC, 16384, &[6, 6, 6, 7][..])] {
        let (mut t, team) = duel(2, 171);
        for g in &mut t.games {
            g.world.wind = 0;
        }
        let turn = t.games[0].world.turn;
        t.say(team, act(turn, team * 2, ACT_ITEM + item, angle, 300, 0, 0));
        if item == RELIC {
            for _ in 0..60 {
                t.frame();
            }
            assert!(t.games[0].world.busy());
            assert!(!t.hosts[0].sounds.contains(&7));
        }
        t.rest();
        t.agree();
        for host in &t.hosts {
            let heard: Vec<_> = host
                .sounds
                .iter()
                .copied()
                .filter(|kind| *kind >= 5)
                .collect();
            if item == BANANA {
                assert!(heard.starts_with(sounds));
                assert!(
                    heard.len() >= 2,
                    "the first blast must scatter more charges"
                );
            } else {
                assert_eq!(heard, sounds);
            }
        }
        assert_eq!(
            t.games[0].world.inv[usize::from(team)][usize::from(item)],
            0
        );
    }
}

#[test]
fn the_field_weapons_take_a_charge_and_end_the_turn() {
    for item in [RAKETE, NIETENSCHROT, ZEITZUENDER, ROSTMINE] {
        let (mut t, team) = duel(2, 211);
        let turn = t.games[0].world.turn;
        let angle = if item == ROSTMINE { 49152 } else { 16384 };
        t.say(team, act(turn, team * 2, ACT_ITEM + item, angle, 300, 0, 0));
        t.rest();
        t.agree();
        let w = &t.games[0].world;
        assert_eq!(w.turn, turn + 1);
        assert_eq!(w.inv[usize::from(team)][usize::from(item)], 0);
        if item == ROSTMINE {
            assert!(w.zones.iter().any(|z| z.kind == Z_MINE && z.team == team));
        }
    }
}

#[test]
fn the_fall_sail_leaves_time_to_act_and_breaks_one_fall() {
    let (mut t, team) = duel(2, 221);
    let fi = team * 2;
    let turn = t.games[0].world.turn;
    t.say(team, act(turn, fi, ACT_ITEM + FALLSEGEL, 0, 0, 0, 0));
    assert!(t.games[usize::from(team)].my_turn());
    for g in &mut t.games {
        let f = &mut g.world.fighters[usize::from(fi)];
        assert!(f.sail);
        f.y -= 5 * U;
        f.fall_from = f.y;
        f.ground = false;
    }
    t.rest();
    t.agree();
    let w = &t.games[0].world;
    let f = w.fighter(fi).unwrap();
    assert_eq!(w.turn, turn);
    assert_eq!(f.hp, 100);
    assert!(f.ground && !f.sail);
    assert_eq!(w.inv[usize::from(team)][usize::from(FALLSEGEL)], 0);
}

#[test]
fn holding_walk_cannot_extend_the_turn() {
    let (mut t, team) = duel(2, 231);
    let seat = usize::from(team);
    let turn = t.games[seat].world.turn;
    for g in &mut t.games {
        g.turn_start = g.clock - TURN_MS + 80;
    }
    t.key(seat, b'd');
    for _ in 0..100 {
        t.frame();
    }
    t.agree();
    assert_eq!(t.games[seat].world.turn, turn + 1);
}

#[test]
fn the_drone_waits_for_the_active_team_at_both_waypoints() {
    let (mut t, team) = duel(2, 241);
    let seat = usize::from(team);
    let turn = t.games[seat].world.turn;
    t.games[seat].act = ACT_ITEM + DROHNE;
    t.games[seat].angle = 16384;
    t.games[seat].power = 700;
    t.key(seat, b' ');
    t.rest();
    let drone = *t.games[seat].world.drone_waiting().unwrap();
    assert_eq!(drone.age, 24);
    assert!(t.games[seat].my_turn());
    let angle = 16384u16.to_le_bytes();
    t.say(1 - team, cmd(MSG_GUIDE, turn, &[24, angle[0], angle[1]]));
    t.say(team, cmd(MSG_WALK, turn, &[team * 2, 1, 200, 0]));
    assert_eq!(t.games[seat].world.drone_waiting().unwrap().age, 24);

    t.key(seat, b' ');
    t.rest();
    assert_eq!(t.games[seat].world.drone_waiting().unwrap().age, 52);
    t.say(team, cmd(MSG_GUIDE, turn, &[24, angle[0], angle[1]]));
    assert_eq!(t.games[seat].world.drone_waiting().unwrap().age, 52);
    t.key(seat, b'p');
    t.rest();
    t.agree();
    assert_eq!(t.games[seat].world.turn, turn + 1);
    assert_eq!(t.games[seat].world.inv[seat][usize::from(DROHNE)], 0);
    for host in &t.hosts {
        assert_eq!(host.sounds.iter().filter(|&&kind| kind == 8).count(), 2);
    }
}

#[test]
fn the_airstrike_drops_three_charges_and_spends_one() {
    let (mut t, team) = duel(2, 251);
    let seat = usize::from(team);
    let turn = t.games[seat].world.turn;
    let x = 58 * CELL;
    t.say(
        team,
        act(turn, team * 2, ACT_ITEM + SCHROTTREGEN, 0, 0, x, 0),
    );
    for g in &t.games {
        let columns: Vec<_> = g.world.projs.iter().filter(|p| p.on).map(|p| p.x).collect();
        assert_eq!(columns, g.world.air_columns(x));
    }
    t.rest();
    t.agree();
    assert_eq!(t.games[seat].world.turn, turn + 1);
    assert_eq!(t.games[seat].world.inv[seat][usize::from(SCHROTTREGEN)], 0);
    assert!(
        t.hosts
            .iter()
            .all(|host| host.sounds.contains(&9) && host.sounds.contains(&5))
    );
}
