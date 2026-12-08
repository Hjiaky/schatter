//! Modules and messages that break the rules: each is stopped or refused,
//! and nothing they do panics or hangs the host.

use std::sync::Arc;
use std::time::{Duration, Instant};

use schatter_core::Identity;
use schatter_game::seal::{self, Context};
use schatter_game::table::{EVENTS, GameHandle, Loopback, Setup};
use schatter_game::{Event, Game, POOL, Shape, ends};
use sha2::Digest;

/// A game in text, with the parts a test changes.
struct Wat {
    imports: &'static str,
    memory: &'static str,
    start: String,
    inbox: String,
    message: String,
    input: String,
    frame: String,
    view: u32,
    abi: i32,
    extra: String,
}

impl Default for Wat {
    fn default() -> Self {
        Wat {
            imports: r#"
              (import "schatter" "draw" (func $draw (param i32 i32)))
              (import "schatter" "send" (func $send (param i32 i32) (result i32)))
              (import "schatter" "log" (func $log (param i32 i32)))
              (import "schatter" "finish" (func $finish (param i32 i32)))
              (import "schatter" "random" (func $random (param i32 i32)))"#,
            memory: r#"(memory (export "memory") 2)"#,
            start: String::new(),
            inbox: "i32.const 4096".into(),
            message: String::new(),
            input: String::new(),
            // One shape: clear, black.
            frame: "i32.const 0 i32.const 8 call $draw i32.const 0".into(),
            view: (256 << 16) | 256,
            abi: 1,
            extra: r#"(data (i32.const 0) "\01\00\00\00\00\00\00\ff")"#.into(),
        }
    }
}

impl Wat {
    fn bytes(&self) -> Vec<u8> {
        let text = format!(
            r#"(module
              {imports}
              {memory}
              (func (export "game_abi") (result i32) i32.const {abi})
              (func (export "game_view") (result i32) i32.const {view})
              (func (export "game_start") (param i32 i32) {start})
              (func (export "game_inbox") (result i32) {inbox})
              (func (export "game_message") (param i32 i32) {message})
              (func (export "game_input") (param i32 i32 i32 i32) {input})
              (func (export "game_frame") (param i64) (result i32) {frame})
              {extra})"#,
            imports = self.imports,
            memory = self.memory,
            abi = self.abi,
            view = self.view as i32,
            start = self.start,
            inbox = self.inbox,
            message = self.message,
            input = self.input,
            frame = self.frame,
            extra = self.extra,
        );
        wat::parse_str(&text).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    fn start(&self) -> Result<Game, String> {
        Game::start(&self.bytes(), 2, Some(0))
    }

    fn frame_kills(&self, why: &str) {
        let mut game = self.start().unwrap();
        let started = Instant::now();
        let out = game.frame(0);
        let dead = game
            .dead()
            .unwrap_or_else(|| panic!("not stopped: {out:?}"));
        assert!(dead.contains(why), "{dead}");
        assert!(out.shapes.is_none() && out.messages.is_empty());
        // Dead stays dead, and costs nothing more.
        assert_eq!(game.frame(1).fuel, 0);
        assert!(game.input(1, 0, 0, 0).messages.is_empty());
        assert_eq!(game.message(0, b"x").fuel, 0);
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}

#[test]
fn a_good_module_draws() {
    let mut game = Wat::default().start().unwrap();
    assert_eq!(game.view(), (256, 256));
    let out = game.frame(0);
    assert_eq!(
        out.shapes,
        Some(vec![Shape::Clear {
            colour: 0xff00_0000
        }])
    );
    assert!(game.dead().is_none());
}

#[test]
fn a_module_that_loops_for_ever_is_stopped() {
    let forever = "(loop $l br $l) i32.const 0".to_owned();
    let started = Instant::now();
    Wat {
        frame: forever.clone(),
        ..Wat::default()
    }
    .frame_kills("worked too long");
    println!("stopped after {:?}", started.elapsed());
    // In every export.
    let err = Wat {
        start: "(loop $l br $l)".into(),
        ..Wat::default()
    }
    .start()
    .err()
    .unwrap();
    assert!(err.contains("worked too long"), "{err}");
    for wat in [
        Wat {
            inbox: forever.clone(),
            ..Wat::default()
        },
        Wat {
            message: "(loop $l br $l)".into(),
            ..Wat::default()
        },
    ] {
        let mut game = wat.start().unwrap();
        game.message(1, b"hello");
        assert!(game.dead().unwrap().contains("worked too long"));
    }
    let mut game = Wat {
        input: "(loop $l br $l)".into(),
        ..Wat::default()
    }
    .start()
    .unwrap();
    game.input(1, 2, 3, 4);
    assert!(game.dead().unwrap().contains("worked too long"));
}

#[test]
fn a_module_that_wants_too_much_memory_does_not_get_it() {
    // Asks for more than 16 MB at the start.
    let err = Wat {
        memory: r#"(memory (export "memory") 257)"#,
        ..Wat::default()
    }
    .start()
    .err()
    .unwrap();
    assert!(err.contains("cannot be run"), "{err}");
    // Grows: up to 16 MB it may, past that `memory.grow` says no.
    let mut game = Wat {
        frame: "i32.const 254 memory.grow drop i32.const 1 memory.grow".into(),
        ..Wat::default()
    }
    .start()
    .unwrap();
    let out = game.frame(0);
    assert_eq!(out.flags, -1, "the 257th page was refused");
    assert!(game.dead().is_none());
    // A memory with no end of its own is still held to it.
    let mut game = Wat {
        frame: "(block $done (loop $l i32.const 1 memory.grow i32.const -1 i32.eq br_if $done br $l)) memory.size".into(),
        ..Wat::default()
    }
    .start()
    .unwrap();
    let out = game.frame(0);
    assert_eq!(out.flags, 256);
}

#[test]
fn garbage_pointers_and_lengths_stop_the_game() {
    for (call, why) in [
        ("i32.const -1 i32.const 8 call $draw", "outside its memory"),
        (
            "i32.const 131070 i32.const 8 call $draw",
            "outside its memory",
        ),
        ("i32.const 0 i32.const -8 call $draw", "outside its memory"),
        ("i32.const 0 i32.const 2000000 call $draw", "bytes where"),
        (
            "i32.const 131000 i32.const 4000 call $send drop",
            "outside its memory",
        ),
        ("i32.const 0 i32.const 4097 call $send drop", "bytes where"),
        ("i32.const 0 i32.const 257 call $log", "bytes where"),
        (
            "i32.const -5 i32.const 3 call $finish",
            "outside its memory",
        ),
        (
            "i32.const -1 i32.const 4 call $random",
            "randomness wrongly",
        ),
        (
            "i32.const 131070 i32.const 4 call $random",
            "outside its memory",
        ),
        (
            "i32.const 0 i32.const 1000 call $random",
            "too much randomness",
        ),
    ] {
        Wat {
            frame: format!("{call} i32.const 0"),
            ..Wat::default()
        }
        .frame_kills(why);
    }
    // A place for messages outside its memory.
    for inbox in ["i32.const -1", "i32.const 129025", "i32.const 2147483647"] {
        let mut game = Wat {
            inbox: inbox.into(),
            ..Wat::default()
        }
        .start()
        .unwrap();
        game.message(0, b"shot");
        assert!(
            game.dead().unwrap().contains("outside its memory"),
            "{inbox}"
        );
    }
}

#[test]
fn shapes_that_do_not_read_or_are_too_many_stop_the_game() {
    // A kind that does not exist.
    Wat {
        extra: r#"(data (i32.const 0) "\63\00\00\00\00\00\00\ff")"#.into(),
        ..Wat::default()
    }
    .frame_kills("no known kind");
    // A text that runs past the end of the list.
    Wat {
        extra: r#"(data (i32.const 0) "\06\00\00\00\00\00\00\00\00\00\00\00\00\00\00\00\00\00\00\00\ff\00\00\00")"#
            .into(),
        frame: "i32.const 0 i32.const 24 call $draw i32.const 0".into(),
        ..Wat::default()
    }
    .frame_kills("cut off");
    // 10 001 shapes in one list, and 10 000 then one more in two.
    let fill = r#"
        (func $fill (param $n i32) (local $i i32)
          (loop $l
            local.get $i i32.const 8 i32.mul i32.const 1 i32.store
            local.get $i i32.const 8 i32.mul i32.const 4 i32.add i32.const -16777216 i32.store
            local.get $i i32.const 1 i32.add local.tee $i
            local.get $n i32.lt_u br_if $l))"#;
    Wat {
        memory: r#"(memory (export "memory") 4)"#,
        start: "i32.const 10001 call $fill".into(),
        frame: "i32.const 0 i32.const 80008 call $draw i32.const 0".into(),
        inbox: "i32.const 200000".into(),
        extra: fill.into(),
        ..Wat::default()
    }
    .frame_kills("too many shapes");
    Wat {
        memory: r#"(memory (export "memory") 4)"#,
        start: "i32.const 10000 call $fill".into(),
        frame:
            "i32.const 0 i32.const 80000 call $draw i32.const 0 i32.const 8 call $draw i32.const 0"
                .into(),
        inbox: "i32.const 200000".into(),
        extra: fill.into(),
        ..Wat::default()
    }
    .frame_kills("too many shapes");
    // Exactly 10 000 is fine, frame after frame.
    let mut game = Wat {
        memory: r#"(memory (export "memory") 4)"#,
        start: "i32.const 10000 call $fill".into(),
        frame: "i32.const 0 i32.const 80000 call $draw i32.const 0".into(),
        inbox: "i32.const 200000".into(),
        extra: fill.into(),
        ..Wat::default()
    }
    .start()
    .unwrap();
    for t in 0..3 {
        assert_eq!(game.frame(t).shapes.map(|s| s.len()), Some(ends::SHAPES));
    }
}

#[test]
fn a_flood_of_messages_or_lines_is_cut_to_the_rate() {
    let mut game = Wat {
        frame: "(local $i i32) (local $n i32) (loop $l i32.const 0 i32.const 8 call $send local.get $n i32.add local.set $n i32.const 0 i32.const 8 call $log local.get $i i32.const 1 i32.add local.tee $i i32.const 1000 i32.lt_u br_if $l) local.get $n".into(),
        ..Wat::default()
    }
    .start()
    .unwrap();
    let out = game.frame(0);
    assert_eq!(out.flags, ends::MESSAGES_BURST as i32, "taken");
    assert_eq!(out.messages.len(), ends::MESSAGES_BURST as usize);
    assert_eq!(out.logs.len(), ends::LOGS_BURST as usize);
    // An empty message is no message.
    let mut game = Wat {
        frame: "i32.const 0 i32.const 0 call $send".into(),
        ..Wat::default()
    }
    .start()
    .unwrap();
    assert_eq!(game.frame(0).flags, 0);
    // Only the first end counts, and a line shows no control characters.
    let mut game = Wat {
        frame:
            "i32.const 16 i32.const 6 call $finish i32.const 0 i32.const 8 call $finish i32.const 0"
                .into(),
        extra: r#"(data (i32.const 16) "a\0ab\1bc")"#.into(),
        ..Wat::default()
    }
    .start()
    .unwrap();
    assert_eq!(game.frame(0).finished.as_deref(), Some("abc"));
}

/// The imports of every test module, and `sound`.
const WITH_SOUND: &str = r#"
  (import "schatter" "draw" (func $draw (param i32 i32)))
  (import "schatter" "send" (func $send (param i32 i32) (result i32)))
  (import "schatter" "log" (func $log (param i32 i32)))
  (import "schatter" "finish" (func $finish (param i32 i32)))
  (import "schatter" "random" (func $random (param i32 i32)))
  (import "schatter" "sound" (func $sound (param i32 i32)))"#;

#[test]
fn sounds_are_held_to_what_there_is_and_cut_to_the_rate() {
    // A thousand calls, with kinds from -2 to 5 and volumes from far
    // below nothing to far above full.
    let mut game = Wat {
        imports: WITH_SOUND,
        frame: "(local $i i32) (loop $l local.get $i i32.const 8 i32.rem_u i32.const 2 i32.sub local.get $i i32.const 7919 i32.mul i32.const 3000000 i32.sub call $sound local.get $i i32.const 1 i32.add local.tee $i i32.const 1000 i32.lt_u br_if $l) i32.const 0".into(),
        ..Wat::default()
    }
    .start()
    .unwrap();
    let out = game.frame(0);
    assert!(game.dead().is_none(), "{:?}", game.dead());
    assert!(!out.sounds.is_empty());
    assert!(
        out.sounds.len() <= ends::SOUNDS_BURST as usize,
        "{}",
        out.sounds.len()
    );
    for sound in &out.sounds {
        assert!((1..=1000).contains(&sound.volume), "{sound:?}");
    }
    // The bucket is empty now: the next call right after hears little.
    assert!(game.frame(1).sounds.len() < ends::SOUNDS_BURST as usize);
    // Asked for with other types, `sound` is not what a game gets.
    let err = Wat {
        imports: r#"(import "schatter" "sound" (func $sound (param i64 i32)))"#,
        frame: "i32.const 0".into(),
        extra: String::new(),
        ..Wat::default()
    }
    .start()
    .err()
    .unwrap();
    assert!(err.contains("schatter.sound"), "{err}");
}

#[test]
fn at_one_window_a_sound_is_heard_once() {
    // Each seat's game says its seat in the volume: 1 for seat 0, 2 for 1.
    let wasm = Wat {
        imports: WITH_SOUND,
        start: "local.get 1 global.set $me".into(),
        frame: "i32.const 1 global.get $me i32.const 1 i32.add call $sound i32.const 0 i32.const 8 call $draw i32.const 1".into(),
        extra: r#"(global $me (mut i32) (i32.const 0)) (data (i32.const 0) "\01\00\00\00\00\00\00\ff")"#.into(),
        ..Wat::default()
    }
    .bytes();
    let (a, b) = (
        Identity::generate("a").unwrap(),
        Identity::generate("b").unwrap(),
    );
    let handle = GameHandle::spawn(
        Setup {
            blob: None,
            wasm: Arc::from(wasm),
            server: "srv".into(),
            table: "t".into(),
            seats: vec![a.id().into(), b.id().into()],
            locals: vec![(0, a), (1, b)],
        },
        |_| Box::new(Loopback::new().link()),
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut heard = Vec::new();
    while heard.len() < 10 {
        assert!(Instant::now() < deadline, "{heard:?}");
        for event in handle.events() {
            if let Event::Sound(sound) = event {
                heard.push(sound.volume);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(heard.iter().all(|v| *v == 1), "{heard:?}");
}

#[test]
fn a_module_that_goes_too_deep_or_traps_is_stopped() {
    Wat {
        frame: "call $deep i32.const 0".into(),
        extra: "(func $deep call $deep)".into(),
        ..Wat::default()
    }
    .frame_kills("too deep");
    Wat {
        frame: "unreachable".into(),
        ..Wat::default()
    }
    .frame_kills("failed");
    Wat {
        frame: "i32.const 1 i32.const 0 i32.div_u".into(),
        ..Wat::default()
    }
    .frame_kills("failed");
    Wat {
        frame: "i32.const 200000 i32.load".into(),
        ..Wat::default()
    }
    .frame_kills("failed");
}

#[test]
fn modules_that_are_not_games_are_not_run() {
    let refused = |wat: Wat, why: &str| {
        let err = wat.start().err().unwrap();
        assert!(err.contains(why), "{err}");
    };
    // Asks for what no game gets.
    refused(
        Wat {
            imports: r#"(import "env" "open" (func (param i32)))"#,
            frame: "i32.const 0".into(),
            ..Wat::default()
        },
        "asks for env.open",
    );
    refused(
        Wat {
            imports: r#"(import "schatter" "draw" (func $draw (param i32 i32 i32)))"#,
            frame: "i32.const 0".into(),
            ..Wat::default()
        },
        "asks for schatter.draw",
    );
    refused(
        Wat {
            imports: r#"(import "schatter" "draw" (func $draw (param i32 i32))) (import "schatter" "memory" (memory 1))"#,
            memory: "",
            frame: "i32.const 0".into(),
            extra: String::new(),
            ..Wat::default()
        },
        "asks for schatter.memory",
    );
    // Floats, a start function, threads, two memories.
    refused(
        Wat {
            extra: "(func (result f32) f32.const 1 f32.const 2 f32.add)".into(),
            ..Wat::default()
        },
        "cannot be run",
    );
    refused(
        Wat {
            extra: "(func $s) (start $s)".into(),
            ..Wat::default()
        },
        "cannot be run",
    );
    refused(
        Wat {
            memory: r#"(memory (export "memory") 1 1 shared)"#,
            ..Wat::default()
        },
        "cannot be run",
    );
    refused(
        Wat {
            extra: "(memory 1)".into(),
            ..Wat::default()
        },
        "cannot be run",
    );
    // Another interface, a view that cannot be drawn.
    refused(
        Wat {
            abi: 2,
            ..Wat::default()
        },
        "another version",
    );
    for view in [0, 1 << 16, 1, (5000 << 16) | 10, (10 << 16) | 5000] {
        refused(
            Wat {
                view,
                ..Wat::default()
            },
            "view",
        );
    }
    // Missing an export.
    let text = r#"(module (memory (export "memory") 1) (func (export "game_abi") (result i32) i32.const 1) (func (export "game_view") (result i32) i32.const 65537))"#;
    let err = Game::start(&wat::parse_str(text).unwrap(), 2, None)
        .err()
        .unwrap();
    assert!(err.contains("not a Schatter game"), "{err}");
    // Not WebAssembly, or too large to look at.
    for bytes in [vec![], b"\0asm".to_vec(), vec![0xff; 100]] {
        assert!(Game::start(&bytes, 2, None).is_err());
    }
    let mut huge = Wat::default().bytes();
    huge.resize(ends::MODULE + 1, 0);
    assert_eq!(
        Game::start(&huge, 2, None).err().unwrap(),
        "The game is too large."
    );
}

#[test]
fn the_pool_module_has_no_floats_and_imports_only_what_a_game_gets() {
    // The host refuses floats: that it runs at all says it has none.
    let mut game = Game::start(POOL, 2, Some(0)).unwrap();
    assert!(game.frame(0).shapes.is_some_and(|s| !s.is_empty()));
}

// ------------------------------------------------- what arrives at a table

struct Table {
    handle: GameHandle,
    other: Identity,
    context: Context,
}

fn table() -> Table {
    let (me, other) = (
        Identity::generate("me").unwrap(),
        Identity::generate("other").unwrap(),
    );
    let context = Context {
        server: "srv".into(),
        table: "table0000000000000001".into(),
        module: hex::encode(sha2::Sha256::digest(POOL)),
    };
    let setup = Setup {
        blob: None,
        wasm: Arc::from(POOL),
        server: context.server.clone(),
        table: context.table.clone(),
        seats: vec![me.id().to_owned(), other.id().to_owned()],
        locals: vec![(0, me)],
    };
    let hub = Loopback::new();
    let handle = GameHandle::spawn(setup, |_| Box::new(hub.link()));
    hub.attach(handle.inlet());
    Table {
        handle,
        other,
        context,
    }
}

impl Table {
    fn events_until(&self, what: &str, mut done: impl FnMut(&Event) -> bool) -> Vec<Event> {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut seen = Vec::new();
        loop {
            for e in self.handle.events() {
                let hit = done(&e);
                seen.push(e);
                if hit {
                    return seen;
                }
            }
            assert!(Instant::now() < deadline, "never: {what}; saw {seen:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn alive(&self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !self.handle.newest().is_some_and(|p| p.your_turn) {
            assert!(
                Instant::now() < deadline,
                "the game no longer waits for its player"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(self.handle.running());
    }
}

#[test]
fn messages_that_are_not_right_are_refused_and_the_game_goes_on() {
    let t = table();
    t.alive();
    let inlet = t.handle.inlet();
    let stranger = Identity::generate("x").unwrap();
    let good = seal::seal(&t.context, &t.other, 1, &[9, 9, 9]);
    let mut forged = good.clone();
    forged[20] ^= 1;
    let elsewhere = seal::seal(
        &Context {
            table: "table0000000000000002".into(),
            ..t.context.clone()
        },
        &t.other,
        1,
        b"shot",
    );
    let cases: Vec<(String, Vec<u8>, &str)> = vec![
        (t.other.id().into(), vec![], "does not read"),
        (t.other.id().into(), vec![1; 50], "does not read"),
        (t.other.id().into(), vec![7; 200], "does not read"),
        (
            stranger.id().into(),
            seal::seal(&t.context, &stranger, 1, b"x"),
            "without a seat",
        ),
        ("not a key".into(), good.clone(), "without a seat"),
        (t.other.id().into(), forged, "not signed"),
        (t.other.id().into(), elsewhere, "not signed"),
    ];
    for (from, bytes, why) in cases {
        assert!(inlet.deliver(&from, bytes));
        let seen = t.events_until(why, |e| matches!(e, Event::Refused(_)));
        assert!(
            matches!(seen.last(), Some(Event::Refused(r)) if r.contains(why)),
            "{seen:?}"
        );
    }
    // Too long is not even taken in.
    assert!(!inlet.deliver(t.other.id(), vec![1; seal::MAX_SEALED + 1]));
    assert!(!inlet.deliver(&"a".repeat(1000), vec![1; 80]));
    // Signed, numbered, but nothing a game understands: the game leaves it.
    assert!(inlet.deliver(t.other.id(), good.clone()));
    t.events_until(
        "the game left it aside",
        |e| matches!(e, Event::Log { text, .. } if text.contains("left aside")),
    );
    // The same again: a repeat.
    assert!(inlet.deliver(t.other.id(), good));
    t.events_until(
        "a repeat",
        |e| matches!(e, Event::Refused(r) if r.contains("twice")),
    );
    t.alive();
    // A flood: what does not fit is not taken, and nothing waits on it.
    let started = Instant::now();
    let taken = (0..20_000)
        .filter(|_| inlet.deliver(t.other.id(), vec![7; 200]))
        .count();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(taken < 20_000, "a queue without an end");
    t.alive();
    // A message from further on: some were lost, and the game stops.
    let later = seal::seal(&t.context, &t.other, 9, &[1]);
    let deadline = Instant::now() + Duration::from_secs(20);
    while !inlet.deliver(t.other.id(), later.clone()) {
        assert!(Instant::now() < deadline, "the queue never drained");
        std::thread::sleep(Duration::from_millis(5));
    }
    t.events_until(
        "stopped",
        |e| matches!(e, Event::Stopped(why) if why.contains("lost")),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while t.handle.running() {
        assert!(Instant::now() < deadline, "the thread did not end");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_end_of_a_game_is_not_lost_in_a_crowd_of_events() {
    let t = table();
    t.alive();
    let inlet = t.handle.inlet();
    // Twice as many refusals as the window's queue of events holds, and
    // nobody looking at it.
    let deliver = |bytes: Vec<u8>| {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !inlet.deliver(t.other.id(), bytes.clone()) {
            assert!(Instant::now() < deadline, "the queue never drained");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    for _ in 0..2 * EVENTS {
        deliver(vec![7; 200]);
    }
    // Then a message from further on: the game stops, and says why.
    deliver(seal::seal(&t.context, &t.other, 9, &[1]));
    let deadline = Instant::now() + Duration::from_secs(10);
    while t.handle.running() {
        assert!(Instant::now() < deadline, "the thread did not end");
        std::thread::sleep(Duration::from_millis(5));
    }
    let events = t.handle.events();
    assert!(events.len() <= EVENTS + 2, "{}", events.len());
    assert!(
        matches!(events.last(), Some(Event::Stopped(why)) if why.contains("lost")),
        "{events:?}"
    );
    assert!(t.handle.events().is_empty());
}

#[test]
fn a_game_that_dies_on_its_thread_says_so() {
    let wasm = Wat {
        frame: "unreachable".into(),
        ..Wat::default()
    }
    .bytes();
    let me = Identity::generate("me").unwrap();
    let handle = GameHandle::spawn(
        Setup {
            blob: None,
            wasm: Arc::from(wasm),
            server: "srv".into(),
            table: "t".into(),
            seats: vec![me.id().into()],
            locals: vec![(0, me)],
        },
        |_| Box::new(Loopback::new().link()),
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(Event::Stopped(why)) = handle.events().into_iter().next() {
            assert!(why.contains("failed"), "{why}");
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_module_that_always_says_it_is_behind_is_called_so_often_and_no_more() {
    // Its frame counts its calls into the colour it clears with, asks for
    // another frame, and says that it is behind its clock: the thread
    // calls it again at once, a few times a frame, and then waits for the
    // next frame like for any game. A window that asks for frames faster
    // than they may come gets them no faster.
    let wasm = Wat {
        frame: "global.get $n i32.const 1 i32.add global.set $n
                i32.const 4 global.get $n i32.store
                i32.const 0 i32.const 8 call $draw i32.const 5"
            .into(),
        extra:
            r#"(global $n (mut i32) (i32.const 0)) (data (i32.const 0) "\01\00\00\00\00\00\00\ff")"#
                .into(),
        ..Wat::default()
    }
    .bytes();
    let a = Identity::generate("a").unwrap();
    let handle = GameHandle::spawn(
        Setup {
            blob: None,
            wasm: Arc::from(wasm),
            server: "srv".into(),
            table: "t".into(),
            seats: vec![a.id().into()],
            locals: vec![(0, a)],
        },
        |_| Box::new(Loopback::new().link()),
    );
    let calls = |handle: &GameHandle| match handle
        .newest()
        .as_deref()
        .map(|p| p.shapes.first().cloned())
    {
        Some(Some(Shape::Clear { colour })) => colour,
        _ => 0,
    };
    // By itself: a frame every 16 ms, 8 calls in each.
    let started = Instant::now();
    std::thread::sleep(Duration::from_millis(400));
    let (alone, took) = (calls(&handle), started.elapsed().as_millis() as u32);
    assert!(alone >= 8 * 8, "{alone} calls in {took} ms");
    assert!(alone <= 8 * (took / 16 + 2), "{alone} calls in {took} ms");
    assert_eq!(alone % 8, 0, "{alone}: a go was cut short");
    // Asked 20 000 times in a moment: frames 4 ms apart at the closest.
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(300) {
        for _ in 0..100 {
            handle.frame();
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let (asked, took) = (calls(&handle) - alone, started.elapsed().as_millis() as u32);
    assert!(asked >= 8 * 8, "{asked} calls in {took} ms");
    assert!(asked <= 8 * (took / 4 + 2), "{asked} calls in {took} ms");
    assert!(handle.running());
    assert!(handle.events().is_empty());
}

// fix-12: games. The work of the imports is paid for in fuel (R14-2), and
// a closed game's thread ends within a call.

/// How long a call that loops until its fuel is gone takes here.
fn a_plain_loop() -> Duration {
    let mut game = Wat {
        frame: "(loop $l br $l) i32.const 0".into(),
        ..Wat::default()
    }
    .start()
    .unwrap();
    let started = Instant::now();
    game.frame(0);
    assert!(game.dead().unwrap().contains("worked too long"));
    started.elapsed()
}

#[test]
fn an_import_called_in_a_loop_is_stopped_as_soon_as_a_plain_loop() {
    let plain = a_plain_loop();
    let bound = plain * 4 + Duration::from_millis(50);
    for (name, call) in [
        ("draw", "i32.const 0 i32.const 0 call $draw"),
        ("send", "i32.const 0 i32.const 4096 call $send drop"),
        ("log", "i32.const 0 i32.const 256 call $log"),
        ("finish", "i32.const 0 i32.const 256 call $finish"),
        ("random", "i32.const 0 i32.const 256 call $random"),
        ("sound", "i32.const 1 i32.const 1 call $sound"),
    ] {
        let mut game = Wat {
            imports: WITH_SOUND,
            frame: format!("(loop $l {call} br $l) i32.const 0"),
            ..Wat::default()
        }
        .start()
        .unwrap();
        let started = Instant::now();
        let out = game.frame(0);
        let took = started.elapsed();
        let dead = game.dead().unwrap_or_else(|| panic!("{name}: {out:?}"));
        assert!(dead.contains("worked too long"), "{name}: {dead}");
        assert!(
            took < bound,
            "{name}: stopped after {took:?}, a plain loop after {plain:?}"
        );
        println!("{name}: stopped after {took:?} (a plain loop: {plain:?})");
    }
}

#[test]
fn what_an_import_costs_goes_by_what_it_handles() {
    // One call of each, on fuel a test can read: a longer one costs more,
    // and the costs are the same at every client.
    let fuel = |call: &str| {
        let mut game = Wat {
            imports: WITH_SOUND,
            frame: format!("{call} i32.const 0"),
            ..Wat::default()
        }
        .start()
        .unwrap();
        let out = game.frame(0);
        assert!(game.dead().is_none(), "{call}");
        out.fuel
    };
    let short = fuel("i32.const 0 i32.const 1 call $log");
    let long = fuel("i32.const 0 i32.const 256 call $log");
    assert!(short >= ends::IMPORT, "{short}");
    assert_eq!(long - short, 255 * ends::IMPORT_BYTE);
    assert!(fuel("i32.const 0 i32.const 1 call $random") >= ends::RANDOM_CALL);
    assert!(fuel("i32.const 1 i32.const 1 call $sound") >= ends::IMPORT);
    assert_eq!(
        fuel("i32.const 0 i32.const 64 call $send drop"),
        fuel("i32.const 0 i32.const 64 call $send drop")
    );
}

#[test]
fn a_closed_game_ends_its_thread_within_a_call() {
    // Every message and every frame takes nearly all of a call's fuel, and
    // the frame says it is behind: a thread that looked at its stop only
    // between rounds would run on through every queued message.
    let burner = |n: u32| -> Vec<u8> {
        let burn = format!(
            "(local $i i32) (loop $l local.get $i i32.const 1 i32.add local.tee $i i32.const {n} i32.lt_u br_if $l)"
        );
        Wat {
            message: burn.clone(),
            frame: format!("{burn} i32.const 0 i32.const 8 call $draw i32.const 5"),
            ..Wat::default()
        }
        .bytes()
    };
    let mut probe = Game::start(&burner(1_000_000), 2, Some(0)).unwrap();
    let per = probe.message(1, b"x").fuel / 1_000_000;
    let n = u32::try_from(ends::FUEL * 9 / 10 / per.max(1)).unwrap();
    let wasm = burner(n);
    let mut one = Game::start(&wasm, 2, Some(0)).unwrap();
    let started = Instant::now();
    let out = one.message(1, b"x");
    let call = started.elapsed();
    assert!(one.dead().is_none() && out.fuel > ends::FUEL / 2, "{out:?}");

    let (me, other) = (
        Identity::generate("me").unwrap(),
        Identity::generate("other").unwrap(),
    );
    let context = Context {
        server: "srv".into(),
        table: "table0000000000000002".into(),
        module: hex::encode(sha2::Sha256::digest(&wasm)),
    };
    // Sealed before, so that they all wait at once.
    let sealed: Vec<_> = (1..=200)
        .map(|n| seal::seal(&context, &other, n, b"m"))
        .collect();
    let handle = GameHandle::spawn(
        Setup {
            blob: None,
            wasm: Arc::from(wasm),
            server: context.server.clone(),
            table: context.table.clone(),
            seats: vec![me.id().to_owned(), other.id().to_owned()],
            locals: vec![(0, me)],
        },
        |_| Box::new(Loopback::new().link()),
    );
    let inlet = handle.inlet();
    for m in sealed {
        assert!(inlet.deliver(other.id(), m));
    }
    std::thread::sleep(call * 2);
    assert!(handle.running());
    let closed = Instant::now();
    drop(handle);
    let bound = call * 3 + Duration::from_millis(100);
    while !inlet.closed() {
        assert!(
            closed.elapsed() < bound,
            "the thread runs on {:?} after its game was closed; a call takes {call:?}",
            closed.elapsed()
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    println!(
        "gone {:?} after it was closed; a call takes {call:?}",
        closed.elapsed()
    );
}

// ---- an app's blob: `load` and `save` (`docs/design/apps-proposal.md` §4.1) ----

use schatter_game::{Blob, Ends, SCHROTTDRIFT, hot_seat, input};
use std::path::{Path, PathBuf};

/// A directory of its own for each test, empty.
fn scratch(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("schatter-game-blob-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Where the answers go, and the room a test fills and loads into.
const ANSWER: u32 = 0x1_f000;
const PAGES: u32 = 2;
const END: i32 = (PAGES * 65536) as i32;

/// An app that does what its input says, and sends what it got back:
///
/// - 100: `save(x, y)`, sends the answer (4 bytes);
/// - 101: `load(x, y)`, sends the answer;
/// - 102: sends `y` bytes at `x`;
/// - 103: fills `y` bytes at `x` with `key`;
/// - 104: saves 10 bytes `key` times, sends how many were kept;
/// - 105: saves for ever.
fn blob_app() -> Vec<u8> {
    Wat {
        imports: r#"
          (import "schatter" "draw" (func $draw (param i32 i32)))
          (import "schatter" "send" (func $send (param i32 i32) (result i32)))
          (import "schatter" "log" (func $log (param i32 i32)))
          (import "schatter" "load" (func $load (param i32 i32) (result i32)))
          (import "schatter" "save" (func $save (param i32 i32) (result i32)))"#,
        memory: r#"(memory (export "memory") 2 2)"#,
        input: format!(
            r#"(local $n i32) (local $kept i32)
            (if (i32.eq (local.get 0) (i32.const 100)) (then
              (i32.store (i32.const {ANSWER}) (call $save (local.get 1) (local.get 2)))
              (drop (call $send (i32.const {ANSWER}) (i32.const 4)))))
            (if (i32.eq (local.get 0) (i32.const 101)) (then
              (i32.store (i32.const {ANSWER}) (call $load (local.get 1) (local.get 2)))
              (drop (call $send (i32.const {ANSWER}) (i32.const 4)))))
            (if (i32.eq (local.get 0) (i32.const 102)) (then
              (drop (call $send (local.get 1) (local.get 2)))))
            (if (i32.eq (local.get 0) (i32.const 103)) (then
              (memory.fill (local.get 1) (local.get 3) (local.get 2))))
            (if (i32.eq (local.get 0) (i32.const 104)) (then
              (block $out (loop $again
                (br_if $out (i32.ge_u (local.get $n) (local.get 3)))
                (local.set $kept (i32.add (local.get $kept)
                  (call $save (i32.const 0) (i32.const 10))))
                (local.set $n (i32.add (local.get $n) (i32.const 1)))
                (br $again)))
              (i32.store (i32.const {ANSWER}) (local.get $kept))
              (drop (call $send (i32.const {ANSWER}) (i32.const 4)))))
            (if (i32.eq (local.get 0) (i32.const 105)) (then
              (loop $again
                (drop (call $save (i32.const 0) (i32.const 10)))
                (br $again))))"#
        ),
        ..Wat::default()
    }
    .bytes()
}

/// No rate on messages: the test reads its answers that way.
fn open_ends() -> Ends {
    Ends {
        messages_burst: 100_000,
        messages_per_second: 100_000,
        ..Ends::default()
    }
}

fn app(blob: Option<&Path>, save: bool) -> Game {
    Game::start_kept(
        &blob_app(),
        1,
        Some(0),
        open_ends(),
        blob.map(|p| Blob {
            path: p.to_owned(),
            save,
        }),
    )
    .expect("the app starts")
}

/// What the app answered to one input.
fn ask(game: &mut Game, kind: i32, x: i32, y: i32, key: i32) -> i32 {
    let out = game.input(kind, x, y, key);
    assert!(game.dead().is_none(), "{:?}", game.dead());
    let m = out.messages.first().expect("an answer");
    i32::from_le_bytes(m[..4].try_into().unwrap())
}

fn save(game: &mut Game, bytes: &[u8]) -> i32 {
    // Written into its memory at 0, then saved from there.
    for (i, b) in bytes.iter().enumerate() {
        game.input(103, i as i32, 1, i32::from(*b));
    }
    ask(game, 100, 0, bytes.len() as i32, 0)
}

fn memory_at(game: &mut Game, at: i32, len: i32) -> Vec<u8> {
    let out = game.input(102, at, len, 0);
    out.messages.into_iter().next().unwrap_or_default()
}

/// Loads into 0x8000 with room for `cap`, and answers what it said and what
/// is there.
fn load(game: &mut Game, cap: i32) -> (i32, Vec<u8>) {
    let n = ask(game, 101, 0x8000, cap, 0);
    let got = if n > 0 {
        memory_at(game, 0x8000, n)
    } else {
        Vec::new()
    };
    (n, got)
}

#[test]
fn what_is_saved_is_there_in_the_next_run_and_length_0_forgets() {
    let dir = scratch("again");
    let path = dir.join("notes.data");
    {
        let mut game = app(Some(&path), true);
        assert_eq!(load(&mut game, 100), (0, vec![]), "nothing saved yet");
        assert_eq!(save(&mut game, b"hello"), 1);
    }
    assert_eq!(std::fs::read(&path).unwrap(), b"hello");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "its owner's only: {mode:o}");
    }
    let mut game = app(Some(&path), true);
    assert_eq!(load(&mut game, 100), (5, b"hello".to_vec()));
    // Exactly as long as the room is: it fits.
    assert_eq!(load(&mut game, 5), (5, b"hello".to_vec()));
    // Length 0 forgets: the file is gone, and so is what was saved.
    assert_eq!(ask(&mut game, 100, 0, 0, 0), 1);
    assert!(!path.exists());
    assert_eq!(load(&mut game, 100), (0, vec![]));
    // Forgetting what is not there is no failure either; then the rate is
    // used up (two saves at once, then one every 5 seconds).
    assert_eq!(ask(&mut game, 100, 0, 0, 0), 1);
    assert_eq!(ask(&mut game, 100, 0, 0, 0), 0);
    // No temporary file is left beside it.
    let left: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn without_a_blob_load_and_save_answer_0() {
    let mut game = app(None, true);
    assert_eq!(load(&mut game, 100), (0, vec![]));
    assert_eq!(save(&mut game, b"x"), 0);
    // A seat that may not save loads, and is refused a save.
    let dir = scratch("no-save");
    let path = dir.join("a.data");
    std::fs::write(&path, b"kept").unwrap();
    let mut game = app(Some(&path), false);
    assert_eq!(load(&mut game, 100), (4, b"kept".to_vec()));
    assert_eq!(save(&mut game, b"other"), 0);
    assert_eq!(ask(&mut game, 100, 0, 0, 0), 0, "nor forget");
    assert_eq!(std::fs::read(&path).unwrap(), b"kept");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saves_in_a_loop_are_cut_to_the_rate_and_a_loop_for_ever_is_stopped() {
    let dir = scratch("loop");
    let path = dir.join("a.data");
    let mut game = app(Some(&path), true);
    // A thousand saves: the first two are kept, then none for 5 seconds.
    assert_eq!(ask(&mut game, 104, 0, 0, 1000), ends::SAVES_BURST as i32);
    assert_eq!(save(&mut game, b"later"), 0, "refused is 0, not a fault");
    assert!(game.dead().is_none());
    // Saving for ever is stopped like a loop for ever, and soon.
    let started = Instant::now();
    let out = game.input(105, 0, 0, 0);
    assert!(out.messages.is_empty());
    let dead = game.dead().expect("stopped");
    assert!(dead.contains("worked too long"), "{dead}");
    assert!(started.elapsed() < Duration::from_secs(5));
    // Each call paid at least what an import costs and 4 a byte.
    let calls = ends::FUEL / (ends::IMPORT + 10 * ends::IMPORT_BYTE);
    assert!(calls < 20_000, "{calls}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_blob_too_long_or_out_of_memory_stops_the_app() {
    let dir = scratch("wrong");
    let path = dir.join("a.data");
    let kept = || std::fs::read(&path).ok();
    // One byte more than a blob may be.
    let mut game = app(Some(&path), true);
    game.input(100, 0, ends::BLOB as i32 + 1, 0);
    let dead = game.dead().expect("stopped");
    assert!(dead.contains("saved wrongly"), "{dead}");
    assert_eq!(kept(), None);
    // From memory it does not have, and from before it.
    for (ptr, len) in [(END - 5, 10), (-1, 10), (0, -1), (i32::MAX, 10)] {
        let mut game = app(Some(&path), true);
        game.input(100, ptr, len, 0);
        let dead = game.dead().expect("stopped");
        assert!(dead.contains("saved wrongly"), "{ptr} {len}: {dead}");
    }
    assert_eq!(kept(), None);
    // Into memory it does not have: stopped whether something is saved
    // or not, and with no blob at all, so that a mistake shows the same.
    std::fs::write(&path, b"abc").unwrap();
    for blob in [Some(path.as_path()), None] {
        for (ptr, cap) in [(END - 5, 10), (END, 1), (-1, 10), (i32::MAX, 1)] {
            let mut game = app(blob, true);
            game.input(101, ptr, cap, 0);
            let dead = game.dead().expect("stopped");
            assert!(dead.contains("loaded wrongly"), "{ptr} {cap}: {dead}");
        }
        // A negative room.
        let mut game = app(blob, true);
        game.input(101, 0, -1, 0);
        let dead = game.dead().expect("stopped");
        assert!(dead.contains("loaded wrongly"), "{dead}");
    }
    // Room past the end of memory is fine as far as a blob cannot reach.
    let mut game = app(Some(&path), true);
    assert_eq!(ask(&mut game, 101, END - ends::BLOB as i32, i32::MAX, 0), 3);
    assert_eq!(kept().unwrap(), b"abc");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_blob_longer_than_the_room_is_minus_one_and_nothing_is_written() {
    let dir = scratch("room");
    let path = dir.join("a.data");
    std::fs::write(&path, b"0123456789").unwrap();
    let mut game = app(Some(&path), true);
    game.input(103, 0x8000, 16, i32::from(b'#'));
    assert_eq!(ask(&mut game, 101, 0x8000, 5, 0), -1);
    assert_eq!(ask(&mut game, 101, 0x8000, 0, 0), -1);
    assert_eq!(memory_at(&mut game, 0x8000, 16), vec![b'#'; 16]);
    // A blob of exactly the most a blob may be loads.
    std::fs::write(&path, vec![7u8; ends::BLOB]).unwrap();
    assert_eq!(
        ask(&mut game, 101, 0, ends::BLOB as i32, 0),
        ends::BLOB as i32
    );
    assert_eq!(ask(&mut game, 101, 0, ends::BLOB as i32 - 1, 0), -1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_blob_file_that_is_not_a_blob_is_nothing_saved() {
    let dir = scratch("files");
    let path = dir.join("a.data");
    let mut game = app(Some(&path), true);
    // One byte longer than a blob may be.
    std::fs::write(&path, vec![1u8; ends::BLOB + 1]).unwrap();
    assert_eq!(load(&mut game, i32::MAX).0, 0);
    // 3 GB by its size, sparse: not read at all.
    let f = std::fs::File::create(&path).unwrap();
    f.set_len(3 << 30).unwrap();
    drop(f);
    let started = Instant::now();
    assert_eq!(load(&mut game, i32::MAX).0, 0);
    assert!(started.elapsed() < Duration::from_secs(1));
    std::fs::remove_file(&path).unwrap();
    // A directory: nothing to load, and a save does not go into it or
    // remove it.
    std::fs::create_dir(&path).unwrap();
    assert_eq!(load(&mut game, 100).0, 0);
    assert_eq!(save(&mut game, b"x"), 0);
    assert_eq!(
        ask(&mut game, 100, 0, 0, 0),
        0,
        "a directory is not forgotten"
    );
    assert!(path.is_dir());
    assert!(game.dead().is_none());
    std::fs::remove_dir(&path).unwrap();
    // A link to another file is not followed; a save replaces the link,
    // and the file it named is as it was.
    #[cfg(unix)]
    {
        let other = dir.join("other");
        std::fs::write(&other, b"someone else's").unwrap();
        std::os::unix::fs::symlink(&other, &path).unwrap();
        let mut game = app(Some(&path), true);
        assert_eq!(load(&mut game, 100).0, 0);
        assert_eq!(save(&mut game, b"mine"), 1);
        assert_eq!(std::fs::read(&other).unwrap(), b"someone else's");
        assert!(!std::fs::symlink_metadata(&path).unwrap().is_symlink());
        assert_eq!(std::fs::read(&path).unwrap(), b"mine");
        // A pipe is not opened (it would wait for a writer).
        std::fs::remove_file(&path).unwrap();
        let made = std::process::Command::new("mkfifo").arg(&path).status();
        if made.is_ok_and(|s| s.success()) {
            let started = Instant::now();
            assert_eq!(load(&mut game, 100).0, 0);
            assert!(started.elapsed() < Duration::from_secs(1));
        }
    }
    assert!(game.dead().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_blob_file_replaced_while_the_app_runs_is_read_as_it_is_then() {
    let dir = scratch("replaced");
    let path = dir.join("a.data");
    let mut game = app(Some(&path), true);
    assert_eq!(save(&mut game, b"one"), 1);
    assert_eq!(load(&mut game, 100), (3, b"one".to_vec()));
    std::fs::write(dir.join("new"), b"two, longer").unwrap();
    std::fs::rename(dir.join("new"), &path).unwrap();
    assert_eq!(load(&mut game, 100), (11, b"two, longer".to_vec()));
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert_eq!(load(&mut game, 100), (0, vec![]));
    std::fs::remove_dir(&path).unwrap();
    std::fs::write(&path, vec![0u8; ends::BLOB + 10]).unwrap();
    assert_eq!(load(&mut game, 100), (0, vec![]));
    assert!(game.dead().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Whether a file can be made in `dir`: as root, a directory without
/// write permission still can.
#[cfg(unix)]
fn writable(dir: &Path) -> bool {
    let probe = dir.join("probe");
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

#[cfg(unix)]
#[test]
fn a_save_the_disk_refuses_is_0_and_the_app_goes_on() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("read-only");
    let path = dir.join("a.data");
    std::fs::write(&path, b"before").unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();
    if writable(&dir) {
        // Root writes anyway. Run this test as another user to see it,
        // e.g. `setpriv --reuid=65534 --regid=65534 --clear-groups` on
        // the test binary.
        eprintln!("skipped: this user writes in a read-only directory");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    let mut game = app(Some(&path), true);
    assert_eq!(save(&mut game, b"after"), 0);
    assert_eq!(ask(&mut game, 100, 0, 0, 0), 0, "nor forget");
    assert!(game.dead().is_none());
    assert_eq!(load(&mut game, 100), (6, b"before".to_vec()));
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let left: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, ["a.data"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// An app that, at its first frame, saves its seat (one byte), loads, and
/// logs three digits: what the save answered, the length loaded, and the
/// byte loaded.
fn seat_app() -> Vec<u8> {
    Wat {
        imports: r#"
          (import "schatter" "draw" (func $draw (param i32 i32)))
          (import "schatter" "log" (func $log (param i32 i32)))
          (import "schatter" "load" (func $load (param i32 i32) (result i32)))
          (import "schatter" "save" (func $save (param i32 i32) (result i32)))"#,
        start: "(i32.store8 (i32.const 200) (i32.add (i32.const 48) (local.get 1)))".into(),
        frame: r#"
          (if (i32.eqz (i32.load8_u (i32.const 400))) (then
            (i32.store8 (i32.const 400) (i32.const 1))
            (i32.store8 (i32.const 500) (i32.add (i32.const 48)
              (call $save (i32.const 200) (i32.const 1))))
            (i32.store8 (i32.const 501) (i32.add (i32.const 48)
              (call $load (i32.const 300) (i32.const 16))))
            (i32.store8 (i32.const 502) (i32.load8_u (i32.const 300)))
            (call $log (i32.const 500) (i32.const 3))))
          i32.const 0 i32.const 8 call $draw i32.const 0"#
            .into(),
        ..Wat::default()
    }
    .bytes()
}

fn seat_logs(setup: Setup, want: usize) -> Vec<(Option<u32>, String)> {
    let hub = Loopback::new();
    let handle = GameHandle::spawn(setup, |_| Box::new(hub.link()));
    hub.attach(handle.inlet());
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut logs = Vec::new();
    while logs.len() < want {
        for e in handle.events() {
            match e {
                Event::Log { seat, text } => logs.push((seat, text)),
                other => panic!("{other:?}"),
            }
        }
        assert!(Instant::now() < deadline, "{logs:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
    logs
}

#[test]
fn at_one_window_every_seat_loads_and_only_the_first_saves() {
    let dir = scratch("seats");
    let path = dir.join("a.data");
    std::fs::write(&path, b"x").unwrap();
    let ids: Vec<Identity> = (0..3)
        .map(|i| Identity::generate(&format!("p{i}")).unwrap())
        .collect();
    let setup = Setup {
        wasm: Arc::from(seat_app()),
        server: "hot-seat".into(),
        table: "t".into(),
        seats: ids.iter().map(|i| i.id().to_owned()).collect(),
        locals: ids
            .into_iter()
            .enumerate()
            .map(|(s, i)| (s as u32, i))
            .collect(),
        blob: Some(path.clone()),
    };
    let mut logs = seat_logs(setup, 3);
    logs.sort();
    // Seat 0 saved "0" and loaded it; the others were refused and loaded
    // what seat 0 had saved (seats go in order in one thread).
    assert_eq!(
        logs,
        [
            (Some(0), "110".to_owned()),
            (Some(1), "010".to_owned()),
            (Some(2), "010".to_owned()),
        ]
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"0");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn someone_who_watches_gets_no_blob() {
    let dir = scratch("watch");
    let path = dir.join("a.data");
    std::fs::write(&path, b"7").unwrap();
    let other = Identity::generate("other").unwrap();
    let setup = Setup {
        wasm: Arc::from(seat_app()),
        server: "srv".into(),
        table: "t".into(),
        seats: vec![other.id().to_owned()],
        locals: vec![],
        blob: Some(path.clone()),
    };
    let logs = seat_logs(setup, 1);
    // Saved nothing, loaded nothing (the third byte is 0, which a log line
    // leaves out).
    assert_eq!(logs, [(None, "00".to_owned())]);
    assert_eq!(std::fs::read(&path).unwrap(), b"7");
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- one seat (§4.4) ----

#[test]
fn an_app_for_one_runs_alone_over_the_loopback() {
    // Sends what it is given as a key, and logs what comes back.
    let wasm = Wat {
        input: "(i32.store (i32.const 100) (local.get 3)) \
                (drop (call $send (i32.const 100) (i32.const 1)))"
            .into(),
        inbox: "i32.const 4096".into(),
        message: "(call $log (i32.const 4096) (local.get 1))".into(),
        ..Wat::default()
    }
    .bytes();
    let handle = hot_seat(Arc::from(wasm), 1).unwrap();
    handle.input(schatter_game::Input {
        kind: input::KEY,
        x: 0,
        y: 0,
        key: i32::from(b'k'),
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let events = handle.events();
        if events.contains(&Event::Log {
            seat: Some(0),
            text: "k".into(),
        }) {
            break;
        }
        assert!(
            events.iter().all(|e| matches!(e, Event::Log { .. })),
            "{events:?}"
        );
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(handle.newest().is_some_and(|p| p.seat == Some(0)));
    // Asked for none, it is still one.
    assert!(hot_seat(Arc::from(POOL), 0).is_ok());
}

/// What a game does with one seat, though its line in `GAMES` says two at
/// least and it is never asked: it starts, draws and takes input, nothing
/// panics in the host, and whatever it does is held to the ends as ever.
#[test]
fn pool_and_schrottdrift_asked_for_one_seat() {
    for (name, wasm) in [("pool", POOL), ("schrottdrift", SCHROTTDRIFT)] {
        let mut game = match Game::start(wasm, 1, Some(0)) {
            Ok(game) => game,
            Err(why) => {
                eprintln!("{name} with one seat: refused at the start: {why}");
                continue;
            }
        };
        let mut drew = false;
        for t in 0..20 {
            let out = game.frame(t * 16);
            drew |= out.shapes.is_some();
            game.input(input::DOWN, 100, 100, 0);
            game.input(input::UP, 120, 120, 0);
            game.input(input::KEY, 0, 0, input::SPACE);
        }
        eprintln!(
            "{name} with one seat: drew {drew}, dead {:?}, most fuel {}",
            game.dead(),
            game.most_fuel
        );
        // As measured: both start with one seat, draw and stay alive; what
        // they draw then is their own affair.
        assert!(drew, "{name}");
        assert!(game.dead().is_none(), "{name}: {:?}", game.dead());
    }
}

// ---- typed text (§4.2) ----

#[test]
fn typed_text_is_held_to_characters_that_are_not_control_characters() {
    let wasm = Wat {
        input: "(if (i32.eq (local.get 0) (i32.const 8)) (then \
                  (i32.store (i32.const 100) (local.get 3)) \
                  (drop (call $send (i32.const 100) (i32.const 4)))))"
            .into(),
        ..Wat::default()
    }
    .bytes();
    let mut game = Game::start_with(&wasm, 1, Some(0), open_ends()).unwrap();
    let passed =
        |game: &mut Game, key: i32| !game.input(input::TEXT, 0, 0, key).messages.is_empty();
    for c in ['a', 'ü', ' ', '€', '😀', '\u{10ffff}', '\u{a0}'] {
        assert!(passed(&mut game, c as i32), "{c:?}");
    }
    for key in [
        0,
        7,
        8,
        9,
        10,
        13,
        27,
        0x1f,
        0x7f,
        0x80,
        0x9f,
        0xd800,
        0xdfff,
        0x11_0000,
        -1,
        i32::MIN,
        i32::MAX,
    ] {
        assert!(!passed(&mut game, key), "{key:#x}");
    }
    assert!(game.dead().is_none());
}

/// Two instances, one of them given text and the new keys: they draw the
/// same after as each other.
#[test]
fn pool_and_schrottdrift_leave_typed_text_and_the_new_keys_aside() {
    for (name, wasm) in [("pool", POOL), ("schrottdrift", SCHROTTDRIFT)] {
        let mut plain = Game::start(wasm, 2, Some(0)).unwrap();
        let mut typed = Game::start(wasm, 2, Some(0)).unwrap();
        for game in [&mut plain, &mut typed] {
            game.input(input::LANGUAGE, 0, 0, 0);
            game.frame(0);
        }
        for c in "Hallo, Welt! ü😀".chars() {
            let out = typed.input(input::TEXT, 0, 0, c as i32);
            assert!(out.messages.is_empty() && out.finished.is_none(), "{name}");
        }
        for key in [input::BACKSPACE, input::TAB, input::DELETE] {
            typed.input(input::KEY, 0, 0, key);
            typed.input(input::KEY_UP, 0, 0, key);
        }
        for t in 1..10 {
            let (a, b) = (plain.frame(t * 16), typed.frame(t * 16));
            assert_eq!(a.shapes, b.shapes, "{name} at frame {t}");
            assert_eq!(a.flags, b.flags, "{name}");
            assert!(b.messages.is_empty(), "{name}");
        }
        assert!(plain.dead().is_none() && typed.dead().is_none(), "{name}");
    }
}

// ---- what loading a blob costs ----

/// Loads a blob of 64 kB and parses it as an app might: for each byte a
/// load, a few comparisons, a count and a store elsewhere (some 20
/// instructions). Prints the fuel of loading alone, of loading and parsing,
/// and of the loop per byte, for the comment on `ends::FUEL`.
#[test]
fn what_loading_a_blob_costs() {
    let dir = scratch("cost");
    let path = dir.join("a.data");
    // Text with lines and characters of every length.
    let text = "Zeile mit ü, € und 😀\n".repeat(ends::BLOB / 26 + 1);
    std::fs::write(&path, &text.as_bytes()[..ends::BLOB]).unwrap();
    let wasm = Wat {
        imports: r#"
          (import "schatter" "draw" (func $draw (param i32 i32)))
          (import "schatter" "load" (func $load (param i32 i32) (result i32)))"#,
        memory: r#"(memory (export "memory") 3 3)"#,
        input:
            r#"(local $n i32) (local $i i32) (local $b i32) (local $lines i32) (local $chars i32)
          (local.set $n (call $load (i32.const 0) (i32.const 65536)))
          (if (i32.eq (local.get 0) (i32.const 2)) (then
            (block $out (loop $again
              (br_if $out (i32.ge_u (local.get $i) (local.get $n)))
              (local.set $b (i32.load8_u (local.get $i)))
              (if (i32.eq (local.get $b) (i32.const 10))
                (then (local.set $lines (i32.add (local.get $lines) (i32.const 1)))))
              (if (i32.ne (i32.and (local.get $b) (i32.const 0xc0)) (i32.const 0x80))
                (then (local.set $chars (i32.add (local.get $chars) (i32.const 1)))))
              (i32.store8 (i32.add (local.get $i) (i32.const 65536)) (local.get $b))
              (local.set $i (i32.add (local.get $i) (i32.const 1)))
              (br $again)))
            (i32.store (i32.const 131072) (local.get $lines))
            (i32.store (i32.const 131076) (local.get $chars))))"#
                .into(),
        ..Wat::default()
    }
    .bytes();
    let mut game = Game::start_kept(
        &wasm,
        1,
        Some(0),
        Ends::default(),
        Some(Blob {
            path: path.clone(),
            save: false,
        }),
    )
    .unwrap();
    let loaded = game.input(1, 0, 0, 0).fuel;
    let started = Instant::now();
    let parsed = game.input(2, 0, 0, 0).fuel;
    let took = started.elapsed();
    assert!(game.dead().is_none(), "{:?}", game.dead());
    let per_byte = (parsed - loaded) / ends::BLOB as u64;
    eprintln!(
        "load of 64 kB: {loaded} units; load and parse: {parsed} units in {took:?}; \
         the loop: {per_byte} a byte"
    );
    // `load` costs what the design says, an import and 4 a byte of room,
    // and a few instructions around it.
    let import = ends::IMPORT + ends::BLOB as u64 * ends::IMPORT_BYTE;
    assert!((import..import + 100).contains(&loaded), "{loaded}");
    assert!(parsed < ends::FUEL / 4);
    // The notepad, as built, starting with a page of 16 000 bytes and
    // with a blob of 64 kB (which it cuts to its page): `game_start`
    // loads, and is the dearest call.
    for (what, blob) in [
        ("16 000 bytes of a", vec![b'a'; 16_000]),
        ("16 000 bytes of text", text.as_bytes()[..16_000].to_vec()),
        ("64 kB of text", text.as_bytes()[..ends::BLOB].to_vec()),
    ] {
        std::fs::write(&path, &blob).unwrap();
        let started = Instant::now();
        let game = Game::start_kept(
            NOTEPAD,
            1,
            Some(0),
            Ends::default(),
            Some(Blob {
                path: path.clone(),
                save: false,
            }),
        );
        let took = started.elapsed();
        match game {
            Ok(game) => eprintln!(
                "the notepad starting with {what}: {} units in {took:?}",
                game.most_fuel
            ),
            Err(why) => eprintln!("the notepad starting with {what}: {why}"),
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

static NOTEPAD: &[u8] = include_bytes!("../modules/notepad.wasm");

#[test]
fn load_is_paid_for_by_what_it_reads_not_by_the_room_it_was_given() {
    // `load` reads the whole file, whatever room the module offers. Paid
    // for by the room, `load(0, 0)` cost an import alone (1 000 units),
    // and a loop of it read 64 kB from the disk some 20 000 times a call
    // outside its fuel; at full room it is 76 times.
    let dir = scratch("load-loop");
    let path = dir.join("a.data");
    std::fs::write(&path, vec![b'x'; ends::BLOB]).unwrap();
    let game = |frame: String| {
        Game::start_kept(
            &Wat {
                imports: r#"
                  (import "schatter" "draw" (func $draw (param i32 i32)))
                  (import "schatter" "load" (func $load (param i32 i32) (result i32)))"#,
                frame,
                ..Wat::default()
            }
            .bytes(),
            1,
            Some(0),
            Ends::default(),
            Some(Blob {
                path: path.clone(),
                save: false,
            }),
        )
        .unwrap()
    };
    let read = ends::IMPORT + ends::BLOB as u64 * ends::IMPORT_BYTE;
    for cap in [0, 1, 65536] {
        let mut ten = game(format!(
            "(local $n i32) (loop $l i32.const 0 i32.const {cap} call $load drop
               (local.set $n (i32.add (local.get $n) (i32.const 1)))
               (br_if $l (i32.lt_u (local.get $n) (i32.const 10)))) i32.const 0"
        ));
        let fuel = ten.frame(0).fuel;
        assert!(ten.dead().is_none(), "{cap}: {:?}", ten.dead());
        assert!(fuel >= 10 * read, "room {cap}: ten loads cost {fuel}");
        let mut ever = game(format!(
            "(loop $l i32.const 0 i32.const {cap} call $load drop br $l) i32.const 0"
        ));
        let started = Instant::now();
        ever.frame(0);
        let took = started.elapsed();
        assert!(ever.dead().unwrap().contains("worked too long"));
        println!("load with room {cap} for ever: stopped after {took:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[cfg(unix)]
fn a_blob_file_hard_linked_to_another_file_is_nothing_saved() {
    // `apps/notes.data` made a second name of `identity.json` (beside
    // `apps/`, on the same disk) is no link by its type, but loading it
    // would hand the app the key, and the app may send its blob to a
    // table. A file with another name somewhere is not the app's.
    let dir = scratch("hard");
    let path = dir.join("a.data");
    let other = dir.join("identity.json");
    std::fs::write(&other, b"the secret key").unwrap();
    std::fs::hard_link(&other, &path).unwrap();
    let mut game = app(Some(&path), true);
    assert_eq!(load(&mut game, 100), (0, vec![]));
    // A save makes a file of its own, and the other is as it was.
    assert_eq!(save(&mut game, b"mine"), 1);
    assert_eq!(std::fs::read(&other).unwrap(), b"the secret key");
    assert_eq!(load(&mut game, 100), (4, b"mine".to_vec()));
    assert!(game.dead().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
