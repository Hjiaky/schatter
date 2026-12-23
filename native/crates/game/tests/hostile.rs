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
    // (The game's thread empties the queue meanwhile, and on some systems
    // it keeps up for a whole round: one round in ten that overruns it
    // shows the end.)
    let mut refused = false;
    for _ in 0..10 {
        let started = Instant::now();
        let taken = (0..20_000)
            .filter(|_| inlet.deliver(t.other.id(), vec![7; 200]))
            .count();
        assert!(started.elapsed() < Duration::from_secs(5));
        if taken < 20_000 {
            refused = true;
            break;
        }
    }
    assert!(refused, "a queue without an end");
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
