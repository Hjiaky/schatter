//! The notepad, the first app that is not a game (`games/notepad`), as the
//! committed module: that it is the one built, that it says what it is in
//! the section the design names, that the host's configuration compiles it
//! (no floats, no start function, one memory of at most 16 MB), and what it
//! does when it runs.
//!
//! Two ways to run the module are here:
//!
//! - `StandIn`, a few lines of wasmi that give the module its three
//!   imports (`draw`, `load`, `save`) and nothing else, and show what the
//!   module does with the interface as the design says it.
//! - the real host, `Game::start`.

use schatter_game::shapes::{self, Shape};
use schatter_game::{Game, input, manifest};
use sha2::Digest;
use wasmi::{
    Caller, CompilationMode, Config, EnforcedLimits, Engine, Extern, ExternType, Linker, Module,
    Store, TypedFunc, ValType,
};

static NOTEPAD: &[u8] = include_bytes!("../modules/notepad.wasm");
const NOTEPAD_SHA256: &str = include_str!("../modules/notepad.wasm.sha256");

/// What the design says the section holds, byte for byte.
const SECTION: &[u8] =
    br#"{"v":1,"name":"Notepad","seats":[1,1],"about":"A page of text, kept on this machine."}"#;

#[test]
fn the_shipped_module_is_the_one_built() {
    let hash = hex::encode(sha2::Sha256::digest(NOTEPAD));
    assert_eq!(hash, NOTEPAD_SHA256.trim(), "run games/notepad/build.sh");
}

/// The custom sections of a module, walked by hand (an id and a LEB128
/// length each), as the design has the host do it.
fn custom_sections(wasm: &[u8]) -> Vec<(String, Vec<u8>)> {
    fn leb(b: &[u8], at: &mut usize) -> usize {
        let (mut v, mut shift) = (0usize, 0);
        loop {
            let byte = b[*at];
            *at += 1;
            v |= usize::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return v;
            }
            shift += 7;
        }
    }
    assert_eq!(&wasm[..8], b"\0asm\x01\0\0\0");
    let mut at = 8;
    let mut out = Vec::new();
    while at < wasm.len() {
        let id = wasm[at];
        at += 1;
        let len = leb(wasm, &mut at);
        let end = at + len;
        if id == 0 {
            let mut p = at;
            let n = leb(wasm, &mut p);
            let name = String::from_utf8(wasm[p..p + n].to_vec()).unwrap();
            out.push((name, wasm[p + n..end].to_vec()));
        }
        at = end;
    }
    out
}

#[test]
fn it_carries_the_section_with_exactly_the_bytes() {
    let sections = custom_sections(NOTEPAD);
    let ours: Vec<_> = sections
        .iter()
        .filter(|(n, _)| n == "schatter-app")
        .collect();
    assert_eq!(
        ours.len(),
        1,
        "sections: {:?}",
        sections.iter().map(|s| &s.0).collect::<Vec<_>>()
    );
    assert_eq!(ours[0].1, SECTION);
    // The host's own reader, once it is built, reads the same.
    if let Some(about) = manifest::read(NOTEPAD) {
        assert_eq!(about.name, "Notepad");
        assert_eq!((about.min, about.max), (1, 1));
        assert_eq!(about.about, "A page of text, kept on this machine.");
    }
}

/// `runtime::config()` as it is at this commit; it is private, so it is
/// written out again here. If the host's changes, this follows it.
fn host_config() -> Config {
    let mut config = Config::default();
    config
        .consume_fuel(true)
        .compilation_mode(CompilationMode::Eager)
        .enforced_limits(EnforcedLimits::strict())
        .floats(false)
        .wasm_multi_memory(false)
        .wasm_tail_call(false)
        .wasm_custom_page_sizes(false)
        .wasm_wide_arithmetic(false)
        .allow_start_fn(false)
        .ignore_custom_sections(true)
        .set_max_recursion_depth(4096);
    config
}

#[test]
fn the_host_configuration_compiles_it() {
    assert!(NOTEPAD.len() <= schatter_game::ends::MODULE);
    let engine = Engine::new(&host_config());
    // Compiled, not instantiated: no imports are needed for that.
    let module = Module::new(&engine, NOTEPAD).expect("compiles with no floats, no start function");
    // One memory, at most 16 MB, of what it starts with and may grow to.
    let mut memories = Vec::new();
    for e in module.exports() {
        if let ExternType::Memory(m) = e.ty() {
            memories.push((e.name().to_owned(), m.minimum(), m.maximum()));
        }
    }
    assert_eq!(memories.len(), 1);
    assert_eq!(memories[0].0, "memory");
    let end = schatter_game::ends::MEMORY as u64;
    assert!(memories[0].1 * 65536 <= end, "{} pages", memories[0].1);
    if let Some(most) = memories[0].2 {
        assert!(most * 65536 <= end);
    }
    // The imports: module `schatter`, the three of a notepad, their types.
    let want: [(&str, &[ValType], &[ValType]); 3] = [
        ("draw", &[ValType::I32, ValType::I32], &[]),
        ("load", &[ValType::I32, ValType::I32], &[ValType::I32]),
        ("save", &[ValType::I32, ValType::I32], &[ValType::I32]),
    ];
    let mut got: Vec<String> = Vec::new();
    for import in module.imports() {
        let ExternType::Func(ty) = import.ty() else {
            panic!("an import that is not a function: {}", import.name());
        };
        assert_eq!(import.module(), "schatter");
        assert!(
            want.iter()
                .any(|(n, p, r)| *n == import.name() && ty.params() == *p && ty.results() == *r),
            "{}",
            import.name()
        );
        got.push(import.name().to_owned());
    }
    got.sort();
    assert_eq!(got, ["draw", "load", "save"]);
    // The exports of the interface, and no more than it needs.
    let mut names: Vec<_> = module.exports().map(|e| e.name().to_owned()).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "game_abi",
            "game_frame",
            "game_inbox",
            "game_input",
            "game_message",
            "game_start",
            "game_view",
            "memory"
        ]
    );
}

// ---- the module run by a stand-in for the host's two new imports ----

struct Env {
    /// What `load` gives; none is a host whose setup has no blob.
    blob: Option<Vec<u8>>,
    saves: Vec<Vec<u8>>,
    refuse: bool,
    shapes: Option<Vec<Shape>>,
    /// Calls of `draw` since last taken.
    draws: usize,
}

struct StandIn {
    store: Store<Env>,
    input: TypedFunc<(i32, i32, i32, i32), ()>,
    frame: TypedFunc<i64, i32>,
    message: TypedFunc<(i32, i32), ()>,
    view: i32,
    /// The most fuel any one call took, with the fuel a host gives a call.
    most_fuel: u64,
    /// The last frame that was drawn.
    last: Vec<Shape>,
}

fn memory(c: &Caller<'_, Env>) -> wasmi::Memory {
    c.get_export("memory")
        .and_then(Extern::into_memory)
        .unwrap()
}

impl StandIn {
    fn start(blob: Option<Vec<u8>>, refuse: bool) -> Self {
        let engine = Engine::new(&host_config());
        let module = Module::new(&engine, NOTEPAD).unwrap();
        let mut linker = Linker::<Env>::new(&engine);
        linker
            .func_wrap(
                "schatter",
                "draw",
                |mut c: Caller<'_, Env>, ptr: i32, len: i32| {
                    let m = memory(&c);
                    let bytes = m.data(&c)[ptr as usize..(ptr + len) as usize].to_vec();
                    let mut shapes = Vec::new();
                    shapes::read(&bytes, &mut shapes, 10_000).expect("a list the host reads");
                    c.data_mut().shapes = Some(shapes);
                    c.data_mut().draws += 1;
                },
            )
            .unwrap();
        linker
            .func_wrap(
                "schatter",
                "load",
                |mut c: Caller<'_, Env>, ptr: i32, cap: i32| -> i32 {
                    let Some(blob) = c.data().blob.clone() else {
                        return 0;
                    };
                    if blob.len() > cap as usize {
                        return -1;
                    }
                    memory(&c).write(&mut c, ptr as usize, &blob).unwrap();
                    blob.len() as i32
                },
            )
            .unwrap();
        linker
            .func_wrap(
                "schatter",
                "save",
                |mut c: Caller<'_, Env>, ptr: i32, len: i32| -> i32 {
                    assert!((0..=64 * 1024).contains(&len), "more than a blob");
                    let m = memory(&c);
                    let bytes = m.data(&c)[ptr as usize..(ptr + len) as usize].to_vec();
                    if c.data().refuse || c.data().blob.is_none() {
                        return 0;
                    }
                    c.data_mut().blob = Some(bytes.clone());
                    c.data_mut().saves.push(bytes);
                    1
                },
            )
            .unwrap();
        let mut store = Store::new(
            &engine,
            Env {
                blob,
                saves: Vec::new(),
                refuse,
                shapes: None,
                draws: 0,
            },
        );
        store.set_fuel(schatter_game::ends::FUEL).unwrap();
        let instance = linker.instantiate_and_start(&mut store, &module).unwrap();
        let abi = instance
            .get_typed_func::<(), i32>(&store, "game_abi")
            .unwrap();
        assert_eq!(abi.call(&mut store, ()).unwrap(), 1);
        let view = instance
            .get_typed_func::<(), i32>(&store, "game_view")
            .unwrap();
        let view = view.call(&mut store, ()).unwrap();
        let start = instance
            .get_typed_func::<(i32, i32), ()>(&store, "game_start")
            .unwrap();
        // The host gives `game_start` the fuel of any call, `load` in it.
        store.set_fuel(schatter_game::ends::FUEL).unwrap();
        start.call(&mut store, (1, 0)).unwrap();
        let most_fuel = schatter_game::ends::FUEL - store.get_fuel().unwrap();
        Self {
            most_fuel,
            last: Vec::new(),
            input: instance.get_typed_func(&store, "game_input").unwrap(),
            frame: instance.get_typed_func(&store, "game_frame").unwrap(),
            message: instance.get_typed_func(&store, "game_message").unwrap(),
            view,
            store,
        }
    }

    /// One input, with a fresh measure of fuel as the host gives it.
    fn send(&mut self, kind: i32, x: i32, y: i32, key: i32) {
        self.store.set_fuel(schatter_game::ends::FUEL).unwrap();
        self.input.call(&mut self.store, (kind, x, y, key)).unwrap();
        let used = schatter_game::ends::FUEL - self.store.get_fuel().unwrap();
        self.most_fuel = self.most_fuel.max(used);
    }

    fn type_str(&mut self, s: &str) {
        for c in s.chars() {
            if c == '\n' {
                self.send(input::KEY, 0, 0, input::ENTER);
            } else {
                self.send(input::TEXT, 0, 0, c as i32);
            }
        }
    }

    fn key(&mut self, key: i32) {
        self.send(input::KEY, 0, 0, key);
    }

    /// One frame at `now`: what it drew, if it did.
    fn frame(&mut self, now: i64) -> Option<Vec<String>> {
        self.store.set_fuel(schatter_game::ends::FUEL).unwrap();
        let flags = self.frame.call(&mut self.store, now).unwrap();
        assert_eq!(flags, 1, "it asks to be called again");
        let used = schatter_game::ends::FUEL - self.store.get_fuel().unwrap();
        self.most_fuel = self.most_fuel.max(used);
        self.store.data_mut().shapes.take().map(|s| {
            self.last = s.clone();
            s.into_iter()
                .filter_map(|s| match s {
                    Shape::Text { text, .. } => Some(text),
                    _ => None,
                })
                .collect()
        })
    }

    fn page(&mut self, now: i64) -> Vec<String> {
        // Whatever the last frame drew; asks for one that draws.
        self.key(input::RIGHT);
        self.key(input::LEFT);
        self.frame(now).expect("a frame")
    }
}

#[test]
fn stand_in_it_draws_what_is_typed_and_wraps() {
    let mut app = StandIn::start(Some(Vec::new()), false);
    assert_eq!(app.view, 960 << 16 | 640);
    let first = app.frame(0).expect("the first frame draws");
    assert!(first.iter().any(|t| t == "Type to write."));
    app.type_str("Hello, wörld!\nSecond line 日本語");
    let t = app.frame(16).unwrap();
    assert!(t.contains(&"Hello, wörld!".to_owned()), "{t:?}");
    assert!(t.contains(&"Second line 日本語".to_owned()), "{t:?}");
    // A line of 100 letters is cut at 44, 44 and 12.
    app.type_str(&format!("\n{}", "x".repeat(100)));
    let t = app.frame(32).unwrap();
    assert!(
        t.contains(&"x".repeat(44)) && t.contains(&"x".repeat(12)),
        "{t:?}"
    );
    assert!(
        t.iter()
            .all(|t| t.chars().count() <= 44 || !t.starts_with('x'))
    );
    // Backspace and Delete.
    app.key(input::LEFT);
    app.key(8);
    app.key(127);
    let t = app.frame(48).unwrap();
    assert!(t.contains(&"x".repeat(10)), "{t:?}");
    // A message from nowhere is nothing.
    app.message.call(&mut app.store, (0, 5)).unwrap();
    app.message.call(&mut app.store, (-1, i32::MAX)).unwrap();
    assert!(app.page(64).len() >= 3);
}

#[test]
fn stand_in_it_saves_a_moment_after_the_last_change_and_loads_it_again() {
    let mut app = StandIn::start(Some(Vec::new()), false);
    app.frame(0);
    app.type_str("remember me\nüber 日本");
    app.frame(100);
    app.frame(1599);
    assert!(
        app.store.data().saves.is_empty(),
        "not yet: it was typed at 100"
    );
    app.frame(1600);
    assert_eq!(app.store.data().saves.len(), 1);
    let kept = app.store.data().blob.clone().unwrap();
    assert_eq!(kept, "remember me\nüber 日本".as_bytes());
    let t = app.frame(1700);
    assert!(t.is_none() || t.unwrap().contains(&"Saved".to_owned()));
    // A second run is given what the first kept.
    let mut again = StandIn::start(Some(kept), false);
    let t = again.frame(0).unwrap();
    assert!(t.contains(&"remember me".to_owned()), "{t:?}");
    assert!(t.contains(&"über 日本".to_owned()), "{t:?}");
    assert!(t.contains(&"Saved".to_owned()));
    // Typing goes on at the end.
    again.type_str("!");
    assert!(again.frame(16).unwrap().contains(&"über 日本!".to_owned()));
}

#[test]
fn stand_in_every_kind_of_bad_blob_is_cut_or_dropped_never_a_trap() {
    let mut blobs: Vec<(&str, Vec<u8>)> = vec![
        ("invalid", b"ab\xffcd\xc3(e".to_vec()),
        ("control", b"a\x00b\x07c\x1bd".to_vec()),
        ("c1", "x\u{85}y".as_bytes().to_vec()),
        ("cut multibyte", b"ok\xe6\x97".to_vec()),
        ("too long", vec![b'a'; 64 * 1024]),
        ("too long, wide", "日".repeat(21_845).into_bytes()),
        ("just under", vec![b'a'; 16_000]),
        ("zeros", vec![0; 64 * 1024]),
        ("ff", vec![0xff; 64 * 1024]),
        ("newlines", vec![b'\n'; 64 * 1024]),
        ("everything", (0..=255u8).cycle().take(64 * 1024).collect()),
        ("empty", Vec::new()),
        // The costliest bytes a blob can be made of, for the fuel.
        ("lf", vec![b'\n'; 16_000]),
        ("bad leads", [0xe2u8, 0x41].repeat(8_000)),
        ("bad leads, 4", [0xf0u8, 0x9f, 0x98, 0x41].repeat(4_000)),
        ("wide", "日".repeat(5_333).into_bytes()),
        ("cr lf", b"\r\n".repeat(8_000)),
        ("c1", "\u{85}".repeat(8_000).into_bytes()),
    ];
    // Longer than the 64 kB a blob may be: the host says -1 and it is none.
    blobs.push(("past the blob", vec![b'q'; 64 * 1024 + 1]));
    for (what, blob) in blobs {
        let mut app = StandIn::start(Some(blob.clone()), false);
        let t = app.frame(0).unwrap_or_else(|| panic!("{what}: no frame"));
        assert!(!t.is_empty(), "{what}");
        // Edit at both ends and move about: no trap.
        for k in [37, 38, 39, 40, 8, 127, 13, 9] {
            app.key(k);
        }
        app.type_str("é日x");
        for now in [16, 40_000, 80_000] {
            app.frame(now);
        }
        println!("{what}: the most one call took was {} fuel", app.most_fuel);
        assert!(
            app.most_fuel < schatter_game::ends::FUEL / 2,
            "{what}: {} fuel",
            app.most_fuel
        );
        // What it kept again, if it did, is valid text without controls.
        for saved in &app.store.data().saves {
            let s = std::str::from_utf8(saved).unwrap_or_else(|_| panic!("{what}: not UTF-8"));
            assert!(s.chars().all(|c| c == '\n' || !c.is_control()), "{what}");
            assert!(saved.len() <= 16_000, "{what}: {}", saved.len());
        }
    }
}

#[test]
fn stand_in_a_full_page_says_so_and_refuses_more() {
    // 16 000 bytes of "a" arrive as the blob (typing them one by one in a
    // debug build of the interpreter takes minutes): the page is full.
    let mut app = StandIn::start(Some(vec![b'a'; 16_000]), false);
    app.frame(0);
    app.type_str("more");
    let t = app.frame(16).unwrap();
    assert!(t.contains(&"The page is full".to_owned()), "{t:?}");
    assert!(t.contains(&"16000 / 16000".to_owned()), "{t:?}");
    // Nothing was changed: nothing is saved. A change at the limit is.
    app.frame(1700);
    assert!(app.store.data().saves.is_empty());
    app.key(input::BACKSPACE);
    app.type_str("b");
    app.frame(2000);
    app.frame(3600);
    assert_eq!(app.store.data().saves.last().unwrap().len(), 16_000);
}

/// The pages that make it walk furthest, in the fuel a host gives a call.
#[test]
fn stand_in_the_worst_pages_cost_less_than_a_call_may() {
    let pages: [(&str, Vec<u8>); 4] = [
        ("16 000 letters", vec![b'a'; 16_000]),
        ("15 990 empty lines", vec![b'\n'; 15_990]),
        ("wide characters", "日".repeat(5_333).into_bytes()),
        ("lines of 45", "x".repeat(45).repeat(340).into_bytes()),
    ];
    for (what, blob) in pages {
        let mut app = StandIn::start(Some(blob), false);
        app.frame(0);
        // At the end, then the start, the middle, a click far down.
        for k in [
            input::BACKSPACE,
            input::UP_KEY,
            input::DOWN_KEY,
            input::LEFT,
            input::RIGHT,
        ] {
            app.key(k);
        }
        for _ in 0..5 {
            app.send(input::WHEEL, 0, 0, 10);
        }
        app.send(input::DOWN, 500, 600, 0);
        app.type_str("é");
        app.key(input::UP_KEY);
        app.key(input::DELETE);
        app.type_str("\n");
        app.frame(10);
        app.frame(5000);
        app.frame(5000 + 1500);
        println!("{what}: the most one call took was {} fuel", app.most_fuel);
        assert!(
            app.most_fuel < schatter_game::ends::FUEL / 2,
            "{what}: {} fuel",
            app.most_fuel
        );
    }
}

#[test]
fn stand_in_without_a_blob_it_works_and_says_not_saved() {
    let mut app = StandIn::start(None, false);
    app.frame(0);
    app.type_str("no disk");
    let t = app.frame(100).unwrap();
    assert!(t.contains(&"no disk".to_owned()));
    for now in (1600..20_000).step_by(500) {
        app.frame(now);
    }
    let t = app.page(20_000);
    assert!(t.contains(&"Not saved".to_owned()), "{t:?}");
    assert!(t.contains(&"no disk".to_owned()));
}

#[test]
fn stand_in_a_refused_save_is_tried_again() {
    let mut app = StandIn::start(Some(Vec::new()), true);
    app.frame(0);
    app.type_str("x");
    for now in (100..8000).step_by(100) {
        app.frame(now);
    }
    assert!(app.store.data().saves.is_empty());
    app.store.data_mut().refuse = false;
    for now in (8000..30_000).step_by(100) {
        app.frame(now);
    }
    assert_eq!(app.store.data().saves, [b"x".to_vec()]);
}

#[test]
fn stand_in_the_caret_blinks_and_clicks_and_wheel_work() {
    let mut app = StandIn::start(Some(Vec::new()), false);
    let carets = |app: &mut StandIn| -> usize {
        app.last
            .iter()
            .filter(|s| matches!(s, Shape::Rect { w: 2, .. }))
            .count()
    };
    app.frame(0);
    assert_eq!(carets(&mut app), 1);
    app.frame(600);
    assert_eq!(carets(&mut app), 0);
    // A click into the second line puts the caret there; a letter goes in.
    app.type_str("abc\ndef");
    app.send(input::DOWN, 24 + 11, 48 + 24 + 5, 0);
    app.type_str("X");
    let t = app.frame(700).unwrap();
    assert!(t.contains(&"dXef".to_owned()), "{t:?}");
    // Sixty lines, the wheel to the top and back.
    app.type_str(&"\nline".repeat(60));
    let t = app.frame(800).unwrap();
    assert!(!t.contains(&"abc".to_owned()));
    for _ in 0..30 {
        app.send(input::WHEEL, 0, 0, 10);
    }
    let t = app.frame(900).unwrap();
    assert!(t.contains(&"abc".to_owned()), "{t:?}");
}

// ---- the real host ----

/// Types into the module as a person would and checks that what it draws
/// is the text.
#[test]
fn in_the_real_host_it_draws_what_is_typed() {
    let mut game = Game::start(NOTEPAD, 1, Some(0)).expect("the host runs a notepad");
    assert_eq!(game.view(), (960, 640));
    let texts = |shapes: Vec<Shape>| -> Vec<String> {
        shapes
            .into_iter()
            .filter_map(|s| match s {
                Shape::Text { text, .. } => Some(text),
                _ => None,
            })
            .collect()
    };
    let out = game.input(input::LANGUAGE, 0, 0, 0);
    assert!(out.messages.is_empty());
    let first = texts(game.frame(0).shapes.expect("a first frame"));
    assert!(first.contains(&"Notepad".to_owned()));
    for c in "Hello, world".chars() {
        let out = game.input(input::TEXT, 0, 0, c as i32);
        assert!(out.messages.is_empty() && out.finished.is_none());
    }
    game.input(input::KEY, 0, 0, input::ENTER);
    for c in "Zweite Zeile ü".chars() {
        game.input(input::TEXT, 0, 0, c as i32);
    }
    let out = game.frame(16);
    assert!(out.flags & schatter_game::FRAME_AGAIN != 0);
    let t = texts(out.shapes.expect("typing draws"));
    assert!(t.contains(&"Hello, world".to_owned()), "{t:?}");
    assert!(t.contains(&"Zweite Zeile ü".to_owned()), "{t:?}");
    // Backspace takes the ü out; a click and a letter go in the first line.
    game.input(input::KEY, 0, 0, 8);
    game.input(input::DOWN, 24, 48 + 5, 0);
    game.input(input::TEXT, 0, 0, '>' as i32);
    let t = texts(game.frame(32).shapes.unwrap());
    assert!(t.contains(&">Hello, world".to_owned()), "{t:?}");
    assert!(t.contains(&"Zweite Zeile ".to_owned()), "{t:?}");
    // It saves a moment later (and the host takes it or says 0 and it
    // tries again); it is alive after it either way.
    game.frame(2000);
    assert!(game.dead().is_none(), "{:?}", game.dead());
    assert!(game.most_fuel < schatter_game::ends::FUEL / 4);
}

#[test]
fn in_the_real_host_it_starts_and_types_on_any_blob() {
    // Blobs made to cost the most to read, each 64 kB: every byte a
    // control, every byte a start that does not finish, broken
    // sequences of every length, line ends, the longest characters.
    let dir = std::env::temp_dir().join(format!("schatter-notepad-worst-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("notepad.data");
    let full = |unit: &[u8]| {
        unit.iter()
            .copied()
            .cycle()
            .take(64 * 1024)
            .collect::<Vec<u8>>()
    };
    let mut seed = 0x9e37_79b9_u32;
    let noise: Vec<u8> = (0..64 * 1024)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as u8
        })
        .collect();
    for (what, blob) in [
        ("controls", full(&[1])),
        ("DEL", full(&[0x7f])),
        ("lone continuations", full(&[0x80])),
        ("starts of 4", full(&[0xf4])),
        ("cut sequences", full(&[0xf0, 0x9f, 0x98])),
        ("overlong", full(&[0xe0, 0x80, 0x80])),
        ("surrogates", full(&[0xed, 0xa0, 0x80])),
        ("CR", full(b"\r")),
        ("CR LF", full(b"\r\n")),
        ("LF", full(b"\n")),
        ("emoji", full("😀".as_bytes())),
        ("C1 controls", full(&[0xc2, 0x85])),
        ("bidi controls", full("\u{202e}".as_bytes())),
        ("noise", noise),
    ] {
        std::fs::write(&path, &blob).unwrap();
        let game = schatter_game::Game::start_kept(
            NOTEPAD,
            1,
            Some(0),
            schatter_game::Ends::default(),
            Some(schatter_game::Blob {
                path: path.clone(),
                save: false,
            }),
        );
        let mut game = game.unwrap_or_else(|e| panic!("{what}: {e}"));
        let out = game.frame(0);
        assert!(game.dead().is_none(), "{what}: {:?}", game.dead());
        game.input(input::TEXT, 0, 0, 'x' as i32);
        game.input(input::KEY, 0, 0, input::ENTER);
        game.frame(1000);
        assert!(game.dead().is_none(), "{what}: {:?}", game.dead());
        eprintln!("{what}: started, a frame {} units", out.fuel);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
