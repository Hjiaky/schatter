//! The notepad natively: the page and its caret at every edge, loading
//! anyone's bytes, saving by the clock, and the frames it draws read the
//! way the host reads them.

use crate::app::*;
use crate::text::*;

fn page_of(s: &str) -> Page {
    let mut p = Page::new();
    for c in s.chars() {
        if c == '\n' {
            p.insert('\n').unwrap();
        } else {
            p.insert(c).unwrap();
        }
    }
    p
}

fn text(p: &Page) -> &str {
    core::str::from_utf8(p.bytes()).expect("the page is always UTF-8")
}

/// What must hold of a page whatever was done to it.
fn sound(p: &Page) {
    let s = text(p);
    assert!(p.len() <= LIMIT);
    assert!(s.chars().all(|c| c == '\n' || !c.is_control()), "{s:?}");
    assert!(s.is_char_boundary(p.caret()), "caret inside a character");
    assert!(p.caret() <= p.len());
    // The rows tile the text: each starts where the last ended (or one
    // past a line break), and none is longer than COLS.
    let mut row = p.row_at(0);
    let mut n = 1;
    assert_eq!(row.start, 0);
    loop {
        assert!(s[row.start..row.end].chars().count() <= COLS);
        assert!(!s[row.start..row.end].contains('\n'));
        let Some(next) = row.next else {
            assert_eq!(row.end, p.len());
            break;
        };
        assert!(next == row.end || next == row.end + 1);
        row = p.row_at(next);
        n += 1;
    }
    assert_eq!(n, p.rows());
}

#[test]
fn typing_puts_characters_at_the_caret() {
    let mut p = page_of("helo");
    p.left();
    p.insert('l').unwrap();
    assert_eq!(text(&p), "hello");
    assert_eq!(p.caret(), 4);
    p.insert('\n').unwrap();
    assert_eq!(text(&p), "hell\no");
    sound(&p);
}

#[test]
fn control_characters_are_not_typed() {
    let mut p = Page::new();
    for c in ['\u{0}', '\u{7}', '\r', '\t', '\u{7f}', '\u{85}', '\u{9f}'] {
        assert_eq!(p.insert(c), Err(Refused::Char), "{c:?}");
    }
    assert!(p.is_empty());
    // Not control: allowed.
    p.insert('\u{a0}').unwrap();
    p.insert('\u{200b}').unwrap();
    sound(&p);
}

#[test]
fn rows_wrap_at_the_column() {
    let line = "x".repeat(COLS);
    // Exactly full: one row, the caret after its last column.
    let p = page_of(&line);
    assert_eq!(p.rows(), 1);
    assert_eq!(p.caret_row().0, 0);
    assert_eq!(p.caret_row().2, COLS);
    sound(&p);
    // One more: a second row, the caret one in.
    let p = page_of(&format!("{line}y"));
    assert_eq!(p.rows(), 2);
    let (r, row, col) = p.caret_row();
    assert_eq!((r, col), (1, 1));
    assert_eq!(row.start, COLS);
    sound(&p);
    // Full and a line break: the break ends the row, no empty one between.
    let p = page_of(&format!("{line}\n"));
    assert_eq!(p.rows(), 2);
    assert_eq!(p.caret_row().0, 1);
    assert_eq!(p.row(0).1.end, COLS);
    sound(&p);
    let p = page_of(&format!("{line}\nz"));
    assert_eq!(p.rows(), 2);
    // Two full rows.
    let p = page_of(&line.repeat(2));
    assert_eq!(p.rows(), 2);
    assert_eq!(p.caret_row().0, 1);
    assert_eq!(p.caret_row().2, COLS);
    sound(&p);
    // Empty lines are rows.
    let p = page_of("\n\n\n");
    assert_eq!(p.rows(), 4);
    assert_eq!(p.caret_row().0, 3);
    sound(&p);
    assert_eq!(Page::new().rows(), 1);
}

#[test]
fn the_caret_at_the_cut_stands_on_the_next_row() {
    let mut p = page_of(&"x".repeat(COLS + 5));
    // At the cut itself.
    p.set_caret(COLS);
    assert_eq!(p.caret_row().0, 1);
    assert_eq!(p.caret_row().2, 0);
    // One before it.
    p.set_caret(COLS - 1);
    assert_eq!((p.caret_row().0, p.caret_row().2), (0, COLS - 1));
    // Right from there crosses the cut.
    assert!(p.right());
    assert_eq!((p.caret_row().0, p.caret_row().2), (1, 0));
}

#[test]
fn the_caret_stops_at_both_ends() {
    let mut p = page_of("ab");
    assert!(p.left());
    assert!(p.left());
    assert!(!p.left(), "at the start");
    assert_eq!(p.caret(), 0);
    assert!(p.right());
    assert!(p.right());
    assert!(!p.right(), "at the end");
    assert_eq!(p.caret(), 2);
    let mut empty = Page::new();
    assert!(!empty.left() && !empty.right() && !empty.up(0) && !empty.down(0));
    assert!(!empty.backspace() && !empty.delete());
}

#[test]
fn backspace_at_the_start_and_delete_at_the_end_do_nothing() {
    let mut p = page_of("abc");
    p.set_caret(0);
    assert!(!p.backspace());
    assert_eq!(text(&p), "abc");
    assert!(p.delete());
    assert_eq!(text(&p), "bc");
    p.set_caret(p.len());
    assert!(!p.delete());
    assert!(p.backspace());
    assert_eq!(text(&p), "b");
    sound(&p);
}

#[test]
fn backspace_joins_lines() {
    let mut p = page_of("ab\ncd");
    p.set_caret(3);
    assert!(p.backspace());
    assert_eq!(text(&p), "abcd");
    assert_eq!(p.caret(), 2);
    let mut p = page_of("ab\ncd");
    p.set_caret(2);
    assert!(p.delete());
    assert_eq!(text(&p), "abcd");
}

#[test]
fn a_caret_never_lands_inside_a_character() {
    let s = "aé日😀z";
    let mut p = page_of(s);
    let mut stops = vec![p.caret()];
    while p.left() {
        assert!(s.is_char_boundary(p.caret()));
        stops.push(p.caret());
    }
    assert_eq!(stops, [11, 10, 6, 3, 1, 0]);
    // Set into the middle of each character: held to its start.
    for at in 0..=s.len() + 3 {
        p.set_caret(at);
        assert!(s.is_char_boundary(p.caret()), "{at}");
        assert!(p.caret() <= at);
    }
    // Backspace and Delete take whole characters.
    let mut p = page_of(s);
    assert!(p.backspace());
    assert_eq!(text(&p), "aé日😀");
    assert!(p.backspace());
    assert_eq!(text(&p), "aé日");
    p.set_caret(1);
    assert!(p.delete());
    assert_eq!(text(&p), "a日");
    assert!(p.delete());
    assert_eq!(text(&p), "a");
    sound(&p);
}

#[test]
fn up_and_down_keep_the_column() {
    let mut p = page_of("abcdef\nab\nabcdef");
    // From the end of the last line (column 6) up to the short line.
    assert_eq!(p.caret_row().2, 6);
    assert!(p.up(6));
    assert_eq!((p.caret_row().0, p.caret_row().2), (1, 2));
    // And on up with the column it started with.
    assert!(p.up(6));
    assert_eq!((p.caret_row().0, p.caret_row().2), (0, 6));
    // From the first row: to the start; from the last: to the end.
    assert!(p.up(6));
    assert_eq!(p.caret(), 0);
    assert!(!p.up(6));
    assert!(p.down(0));
    assert_eq!(p.caret_row().0, 1);
    p.set_caret(p.len());
    assert!(!p.down(0));
    p.set_caret(p.len() - 1);
    assert!(p.down(0));
    assert_eq!(p.caret(), p.len());
    sound(&p);
}

#[test]
fn up_and_down_do_not_land_on_a_cut() {
    // A row that was cut: a column past its end stays on it.
    let mut p = page_of(&"x".repeat(COLS + 3));
    p.set_caret(COLS + 1);
    assert!(p.up(COLS + 10));
    assert_eq!(p.caret_row().0, 0);
    assert_eq!(p.caret_row().2, COLS - 1);
    assert!(p.down(COLS + 10));
    assert_eq!(p.caret_row().0, 1);
}

#[test]
fn the_page_is_full_at_the_limit() {
    let mut p = Page::new();
    for _ in 0..LIMIT {
        p.insert('a').unwrap();
    }
    assert!(p.is_full());
    assert_eq!(p.insert('a'), Err(Refused::Full));
    assert_eq!(p.insert('\n'), Err(Refused::Full));
    assert_eq!(p.insert('日'), Err(Refused::Full));
    assert_eq!(p.len(), LIMIT);
    sound(&p);
    // Making room makes room, and a long character wants all of its bytes.
    assert!(p.backspace());
    assert_eq!(p.insert('é'), Err(Refused::Full));
    assert_eq!(p.insert('a'), Ok(()));
    assert!(p.backspace() && p.backspace());
    assert_eq!(p.insert('é'), Ok(()));
    assert_eq!(p.len(), LIMIT);
    // Editing in the middle at the limit.
    p.set_caret(0);
    assert_eq!(p.insert('b'), Err(Refused::Full));
    assert!(p.delete());
    assert_eq!(p.insert('b'), Ok(()));
    sound(&p);
}

fn loaded(raw: &[u8]) -> (Page, bool) {
    let mut p = Page::new();
    let changed = p.load(raw);
    sound(&p);
    assert_eq!(p.caret(), p.len());
    (p, changed)
}

#[test]
fn good_bytes_load_as_they_are() {
    let (p, changed) = loaded("Hallo,\nWelt ✓ 😀\n\nEnde".as_bytes());
    assert_eq!(text(&p), "Hallo,\nWelt ✓ 😀\n\nEnde");
    assert!(!changed);
    let (p, changed) = loaded(b"");
    assert!(p.is_empty() && !changed);
}

#[test]
fn bad_utf8_is_dropped() {
    let (p, changed) = loaded(b"ab\xffcd\xc3(e\xe2\x82f\xf0\x9f\x98");
    assert_eq!(text(&p), "abcd(ef");
    assert!(changed);
    // Overlong forms, surrogates, bytes that can never start.
    let (p, _) = loaded(b"a\xc0\x80b\xed\xa0\x80c\xf8\x88\x80\x80\x80d\xfe\xffe");
    assert!(text(&p).starts_with('a') && text(&p).ends_with('e'));
    assert!(text(&p).is_ascii());
    // A character cut off at the very end.
    let (p, _) = loaded(b"ok\xe6\x97");
    assert_eq!(text(&p), "ok");
}

#[test]
fn control_characters_are_dropped_when_loading() {
    let (p, changed) = loaded(b"a\x00b\x07c\x1bd\x7fe");
    assert_eq!(text(&p), "abcde");
    assert!(changed);
    let (p, _) = loaded("x\u{85}y\u{9f}z".as_bytes());
    assert_eq!(text(&p), "xyz");
    // Tabs become spaces, other line breaks the one there is.
    let (p, _) = loaded(b"a\tb\r\nc\rd\ne\n\rf");
    assert_eq!(text(&p), "a b\nc\nd\ne\n\nf");
}

#[test]
fn too_much_is_cut_at_a_character() {
    let (p, changed) = loaded(&vec![b'a'; BLOB_MAX]);
    assert_eq!(p.len(), LIMIT);
    assert!(changed);
    // 3-byte characters: 16000 is not a multiple of 3.
    let raw = "日".repeat(BLOB_MAX / 3);
    let (p, _) = loaded(raw.as_bytes());
    assert_eq!(p.len(), 15_999);
    assert!(text(&p).chars().all(|c| c == '日'));
    // Exactly the limit is kept whole.
    let (p, changed) = loaded(&vec![b'z'; LIMIT]);
    assert_eq!(p.len(), LIMIT);
    assert!(!changed);
    // Dropped bytes do not count against the limit.
    let mut raw = vec![0u8; 10];
    raw.extend(vec![b'q'; LIMIT]);
    let (p, _) = loaded(&raw);
    assert_eq!(p.len(), LIMIT);
}

const BLOB_MAX: usize = BLOB;

#[test]
fn every_kind_of_blob_leaves_a_sound_page() {
    // All bytes, in several orders and lengths, and a pseudo-random run.
    let all: Vec<u8> = (0..=255).collect();
    loaded(&all);
    let rev: Vec<u8> = (0..=255).rev().collect();
    loaded(&rev);
    let mut x = 12345u64;
    for n in [1usize, 2, 3, 7, 100, 4096, BLOB_MAX] {
        let raw: Vec<u8> = (0..n)
            .map(|_| {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
                (x >> 33) as u8
            })
            .collect();
        loaded(&raw);
    }
    loaded(&vec![0xff; BLOB_MAX]);
    loaded(&vec![0; BLOB_MAX]);
    loaded(&vec![b'\n'; BLOB_MAX]);
    loaded(&"😀".repeat(BLOB_MAX / 4).into_bytes());
    // And it can be edited afterwards, at any edge.
    let (mut p, _) = loaded(&all);
    p.set_caret(0);
    p.insert('x').ok();
    while p.backspace() {}
    while p.delete() {}
    sound(&p);
}

// ---- the app, against a host that is a fake ----

#[derive(Default)]
struct Fake {
    blob: Option<Vec<u8>>,
    /// What `load` answers instead of the blob's length, if set.
    load_says: Option<i32>,
    /// Saves refused, by the host's rate or disk.
    refuse: bool,
    /// No blob at all: load answers 0 and save refuses.
    none: bool,
    saves: Vec<Vec<u8>>,
    save_calls: usize,
    frames: Vec<Vec<u8>>,
}

impl Host for Fake {
    fn draw(&mut self, shapes: &[u8]) {
        self.frames.push(shapes.to_vec());
    }
    fn load(&mut self, into: &mut [u8]) -> i32 {
        if let Some(n) = self.load_says {
            return n;
        }
        match (&self.blob, self.none) {
            (Some(b), false) => {
                if b.len() > into.len() {
                    return -1;
                }
                into[..b.len()].copy_from_slice(b);
                b.len() as i32
            }
            _ => 0,
        }
    }
    fn save(&mut self, bytes: &[u8]) -> i32 {
        self.save_calls += 1;
        if self.none || self.refuse {
            return 0;
        }
        self.saves.push(bytes.to_vec());
        self.blob = Some(bytes.to_vec());
        1
    }
}

fn app(host: &mut Fake) -> Box<App> {
    let mut a = Box::new(App::new());
    a.start(host);
    a
}

fn type_str(a: &mut App, s: &str) {
    for c in s.chars() {
        if c == '\n' {
            a.input(4, 0, 0, 13);
        } else {
            a.input(8, 0, 0, c as i32);
        }
    }
}

/// A shape as the host's reader sees it; a list that does not read to its
/// last byte, or breaks an end, fails the test.
#[derive(Debug, PartialEq)]
enum S {
    Clear,
    Rect(i32, i32, i32, i32),
    Text(i32, i32, i32, String),
}

fn read(bytes: &[u8]) -> Vec<S> {
    let mut out = Vec::new();
    let mut at = 0;
    macro_rules! w {
        () => {{
            let w = bytes.get(at..at + 4).expect("a shape cut off");
            at += 4;
            i32::from_le_bytes([w[0], w[1], w[2], w[3]])
        }};
    }
    while at < bytes.len() {
        match w!() {
            1 => {
                let _ = w!();
                out.push(S::Clear);
            }
            2 => {
                let (x, y, wd, h) = (w!(), w!(), w!(), w!());
                let _ = w!();
                let _ = w!();
                let _ = w!();
                assert!(wd >= 0 && h >= 0);
                out.push(S::Rect(x, y, wd, h));
            }
            6 => {
                let (x, y, size) = (w!(), w!(), w!());
                let _ = w!();
                let n = w!() as usize;
                assert!(n <= 512);
                let raw = bytes.get(at..at + n).expect("a text cut off");
                let s = core::str::from_utf8(raw).expect("a text that is not UTF-8");
                assert!(s.chars().count() <= 128, "{s:?}");
                assert!(s.chars().all(|c| !c.is_control()), "{s:?}");
                at += n.div_ceil(4) * 4;
                assert!(at <= bytes.len());
                out.push(S::Text(x, y, size, s.to_owned()));
            }
            k => panic!("a shape of kind {k}"),
        }
    }
    out
}

fn texts(h: &Fake) -> Vec<String> {
    read(h.frames.last().expect("a frame was drawn"))
        .into_iter()
        .filter_map(|s| match s {
            S::Text(_, _, _, t) => Some(t),
            _ => None,
        })
        .collect()
}

fn carets(h: &Fake) -> Vec<(i32, i32)> {
    read(h.frames.last().unwrap())
        .into_iter()
        .filter_map(|s| match s {
            S::Rect(x, y, 2, _) => Some((x, y)),
            _ => None,
        })
        .collect()
}

#[test]
fn it_draws_what_was_typed() {
    let mut h = Fake::default();
    let mut a = app(&mut h);
    a.frame(0, &mut h);
    assert!(texts(&h).iter().any(|t| t == "Type to write."));
    type_str(&mut a, "Hello\nwörld 日本");
    a.frame(16, &mut h);
    let t = texts(&h);
    assert!(t.contains(&"Hello".to_owned()));
    assert!(t.contains(&"wörld 日本".to_owned()));
    assert!(!t.iter().any(|t| t == "Type to write."));
    assert!(t.contains(&"15 / 16000".to_owned()) || t.iter().any(|t| t.ends_with("/ 16000")));
    // The caret is at the end of the second row.
    assert_eq!(carets(&h), [(LEFT + 8 * ADVANCE, TOP + LINE_H + 1)]);
}

#[test]
fn every_shape_stays_in_the_view_and_the_ends() {
    let mut h = Fake::default();
    let mut a = app(&mut h);
    type_str(&mut a, &"Wm日 ".repeat(4000));
    for t in (0..3000).step_by(100) {
        a.frame(t, &mut h);
        for s in read(h.frames.last().unwrap()) {
            match s {
                S::Rect(x, y, w, hh) => {
                    assert!(
                        x >= 0 && y >= 0 && x + w <= VIEW_W && y + hh <= VIEW_H,
                        "{s:?}"
                    )
                }
                S::Text(x, y, size, t) if y < TOP => {
                    // The bar: starts inside the view.
                    assert!((0..VIEW_W).contains(&x) && y + size <= TOP, "{t:?}");
                }
                S::Text(x, y, size, t) => {
                    assert!(x >= 0 && y >= 0 && y + size <= VIEW_H, "{t:?}");
                    // The widest a row can be if every character is a
                    // whole em: it clips, it does not overlap.
                    assert!(x + size * t.chars().count() as i32 <= VIEW_W - 24);
                }
                S::Clear => {}
            }
        }
    }
}

#[test]
fn text_arrives_once_as_text_and_keys_only_move_and_edit() {
    let mut h = Fake::default();
    let mut a = app(&mut h);
    // The letter a as a key (kind 4) and as text (kind 8): once.
    a.input(4, 0, 0, 'a' as i32);
    a.input(4, 0, 0, 32);
    a.input(4, 0, 0, 27);
    a.input(5, 0, 0, 'a' as i32);
    assert!(a.page().is_empty());
    a.input(8, 0, 0, 'a' as i32);
    assert_eq!(text(a.page()), "a");
    // Not characters, or control characters, as text: nothing.
    for key in [
        -1,
        0,
        7,
        10,
        13,
        127,
        0x85,
        0xd800,
        0x110000,
        i32::MAX,
        i32::MIN,
    ] {
        a.input(8, 0, 0, key);
    }
    assert_eq!(text(a.page()), "a");
    // Unknown kinds: nothing, and no fault.
    for kind in [0, 1, 3, 9, 99, -1, i32::MAX] {
        a.input(kind, 5, 5, 65);
    }
    assert_eq!(text(a.page()), "a");
    a.input(4, 0, 0, 9);
    assert_eq!(text(a.page()), "a  ");
}

#[test]
fn the_edges_of_the_keys() {
    let mut h = Fake::default();
    let mut a = app(&mut h);
    // Backspace at the start, Delete at the end, arrows on nothing.
    for k in [8, 127, 37, 38, 39, 40] {
        a.input(4, 0, 0, k);
    }
    assert!(a.page().is_empty());
    assert!(!a.unsaved(), "nothing changed, nothing to keep");
    type_str(&mut a, "ab");
    a.input(4, 0, 0, 127);
    assert_eq!(text(a.page()), "ab");
    a.input(4, 0, 0, 8);
    a.input(4, 0, 0, 8);
    a.input(4, 0, 0, 8);
    assert!(a.page().is_empty());
}

#[test]
fn a_click_puts_the_caret_as_near_as_the_text_allows() {
    let mut h = Fake::default();
    let mut a = app(&mut h);
    type_str(&mut a, "abcdef\n\nxy");
    let at = |col: i32, row: i32| (LEFT + col * ADVANCE, TOP + row * LINE_H + LINE_H / 2);
    // Between the 2nd and 3rd letter of the first row, nearest the 2nd.
    let (x, y) = at(2, 0);
    a.input(2, x + 2, y, 0);
    assert_eq!(a.page().caret(), 2);
    // Nearest the 3rd.
    a.input(2, x + 6, y, 0);
    assert_eq!(a.page().caret(), 3);
    // Past the end of a row: its end. Left of the text: its start.
    a.input(2, 900, y, 0);
    assert_eq!(a.page().caret(), 6);
    a.input(2, -500, y, 0);
    assert_eq!(a.page().caret(), 0);
    // An empty row, and a row below the text: the last.
    a.input(2, 100, TOP + LINE_H + 3, 0);
    assert_eq!(a.page().caret(), 7);
    a.input(2, 100, VIEW_H - 1, 0);
    assert_eq!(a.page().caret(), 10);
    // Above the text (the bar), and far outside: no move, no fault.
    a.input(2, 100, 10, 0);
    assert_eq!(a.page().caret(), 10);
    for (x, y) in [
        (i32::MAX, i32::MAX),
        (i32::MIN, i32::MIN),
        (i32::MIN, i32::MAX),
    ] {
        a.input(2, x, y, 0);
        sound(a.page());
    }
    // Among multi-byte characters it never lands inside one.
    let mut h = Fake::default();
    let mut a = app(&mut h);
    type_str(&mut a, "é日😀é");
    for col in 0..8 {
        a.input(2, LEFT + col * ADVANCE, TOP + 3, 0);
        sound(a.page());
    }
}

#[test]
fn the_wheel_scrolls_only_when_there_is_more_than_the_view() {
    let mut h = Fake::default();
    let mut a = app(&mut h);
    type_str(&mut a, "short");
    a.frame(0, &mut h);
    a.input(6, 0, 0, -3);
    a.input(6, 0, 0, 3);
    a.frame(16, &mut h);
    assert_eq!(texts(&h).iter().filter(|t| *t == "short").count(), 1);
    // A long page: the caret at the end shows the end; the wheel goes up.
    let mut h = Fake::default();
    let mut a = app(&mut h);
    for i in 0..60 {
        type_str(&mut a, &format!("line {i}\n"));
    }
    a.frame(0, &mut h);
    assert!(texts(&h).contains(&"line 59".to_owned()));
    assert!(!texts(&h).contains(&"line 0".to_owned()));
    a.input(6, 0, 0, 10);
    a.input(6, 0, 0, 10);
    a.input(6, 0, 0, 10);
    a.input(6, 0, 0, 10);
    a.frame(16, &mut h);
    assert!(texts(&h).contains(&"line 0".to_owned()));
    assert!(!texts(&h).contains(&"line 59".to_owned()));
    // The caret is out of view and not drawn; a key brings it back.
    assert!(carets(&h).is_empty());
    a.input(4, 0, 0, 39);
    a.input(4, 0, 0, 37);
    a.frame(32, &mut h);
    assert!(texts(&h).contains(&"line 59".to_owned()));
    // Down past the end does not go on.
    for _ in 0..100 {
        a.input(6, 0, 0, -10);
    }
    a.frame(48, &mut h);
    assert!(texts(&h).contains(&"line 59".to_owned()));
    // Huge or odd steps.
    for k in [i32::MAX, i32::MIN, 0] {
        a.input(6, 0, 0, k);
    }
    a.frame(64, &mut h);
    read(h.frames.last().unwrap());
}

#[test]
fn the_caret_blinks_by_the_clock_and_stays_on_while_typing() {
    let mut h = Fake::default();
    let mut a = app(&mut h);
    assert_eq!(a.frame(1000, &mut h), 1);
    assert_eq!(carets(&h).len(), 1, "on at the start");
    h.frames.clear();
    // Nothing changes: no new frame until the phase does.
    a.frame(1100, &mut h);
    a.frame(1500, &mut h);
    assert!(h.frames.is_empty());
    a.frame(1600, &mut h);
    assert_eq!(h.frames.len(), 1);
    assert!(carets(&h).is_empty(), "off");
    a.frame(2200, &mut h);
    assert_eq!(carets(&h).len(), 1, "on again");
    // Typing makes it solid from then.
    a.frame(2700, &mut h);
    assert!(carets(&h).is_empty());
    type_str(&mut a, "x");
    a.frame(2800, &mut h);
    assert_eq!(carets(&h).len(), 1);
    a.frame(3100, &mut h);
    assert_eq!(carets(&h).len(), 1);
}

#[test]
fn it_says_when_it_is_full() {
    let mut h = Fake::default();
    let mut a = app(&mut h);
    type_str(&mut a, &"a".repeat(LIMIT - 1));
    a.frame(0, &mut h);
    assert!(!texts(&h).iter().any(|t| t.contains("full")));
    // A long character does not fit in the last byte: refused, said.
    a.input(8, 0, 0, '日' as i32);
    a.frame(16, &mut h);
    assert!(texts(&h).iter().any(|t| t == "The page is full"));
    assert_eq!(a.page().len(), LIMIT - 1);
    // A change takes the notice away; at the limit it stays.
    a.input(4, 0, 0, 8);
    a.frame(32, &mut h);
    assert!(!texts(&h).iter().any(|t| t.contains("full")));
    type_str(&mut a, "bb");
    assert!(a.page().is_full());
    a.frame(48, &mut h);
    assert!(texts(&h).iter().any(|t| t == "The page is full"));
    a.input(7, 0, 0, 1);
    a.frame(64, &mut h);
    assert!(texts(&h).iter().any(|t| t == "Die Seite ist voll"));
}

#[test]
fn it_speaks_german_when_told() {
    let mut h = Fake::default();
    let mut a = app(&mut h);
    a.input(7, 0, 0, 1);
    a.frame(0, &mut h);
    let t = texts(&h);
    assert!(t.contains(&"Notizblock".to_owned()));
    assert!(t.contains(&"Tippe, um zu schreiben.".to_owned()));
    type_str(&mut a, "x");
    a.frame(5000, &mut h);
    a.frame(6500, &mut h);
    assert!(texts(&h).contains(&"Gespeichert".to_owned()));
    a.input(7, 0, 0, 0);
    a.frame(5100, &mut h);
    assert!(texts(&h).contains(&"Saved".to_owned()));
}

#[test]
fn it_loads_what_was_kept_and_says_saved() {
    let mut h = Fake {
        blob: Some("kept\nthis".as_bytes().to_vec()),
        ..Fake::default()
    };
    let mut a = app(&mut h);
    a.frame(0, &mut h);
    let t = texts(&h);
    assert!(t.contains(&"kept".to_owned()) && t.contains(&"this".to_owned()));
    assert!(t.contains(&"Saved".to_owned()));
    // Loaded and untouched: nothing is saved again.
    a.frame(60_000, &mut h);
    assert_eq!(h.save_calls, 0);
    // Typing goes on at the end.
    type_str(&mut a, "!");
    assert_eq!(text(a.page()), "kept\nthis!");
}

#[test]
fn what_it_loads_is_cleaned_and_kept_again() {
    let mut h = Fake {
        blob: Some(b"ab\xffc\x00d".to_vec()),
        ..Fake::default()
    };
    let mut a = app(&mut h);
    assert_eq!(text(a.page()), "abcd");
    assert!(a.unsaved());
    a.frame(0, &mut h);
    a.frame(1499, &mut h);
    assert_eq!(h.save_calls, 0);
    a.frame(1500, &mut h);
    assert_eq!(h.saves, [b"abcd".to_vec()]);
    assert!(!a.unsaved());
}

#[test]
fn a_load_that_says_something_odd_is_nothing_or_held() {
    for says in [0, -1, -2, i32::MIN, i32::MAX, 1_000_000, 65_537] {
        let mut h = Fake {
            blob: Some(b"zzz".to_vec()),
            load_says: Some(says),
            ..Fake::default()
        };
        let a = app(&mut h);
        sound(a.page());
        // What it says it wrote is read from the scratch that was
        // handed, at most all of it; no panic, and a sound page.
        assert!(a.page().len() <= LIMIT);
    }
}

#[test]
fn it_saves_a_moment_after_the_last_change_not_on_every_key() {
    let mut h = Fake::default();
    let mut a = app(&mut h);
    a.frame(0, &mut h);
    for (i, c) in "hello".chars().enumerate() {
        a.input(8, 0, 0, c as i32);
        a.frame(100 + i as i64 * 100, &mut h);
    }
    assert_eq!(h.save_calls, 0, "not on every key");
    assert!(a.unsaved());
    // The last key at 500: quiet for 1500 ms at 2000.
    a.frame(1999, &mut h);
    assert_eq!(h.save_calls, 0);
    a.frame(2000, &mut h);
    assert_eq!(h.saves, [b"hello".to_vec()]);
    assert!(!a.unsaved());
    assert!(texts(&h).contains(&"Saved".to_owned()));
    // Nothing more to save: no more saves, ever.
    a.frame(100_000, &mut h);
    assert_eq!(h.save_calls, 1);
    // Emptying the page saves nothing (the empty blob forgets).
    for _ in 0..5 {
        a.input(4, 0, 0, 8);
    }
    a.frame(100_100, &mut h);
    a.frame(102_000, &mut h);
    assert_eq!(h.saves.last().unwrap(), &Vec::<u8>::new());
}

#[test]
fn a_page_typed_on_without_a_pause_is_saved_after_ten_seconds() {
    let mut h = Fake::default();
    let mut a = app(&mut h);
    a.frame(0, &mut h);
    for t in (0..=9_900).step_by(100) {
        type_str(&mut a, "x");
        a.frame(t, &mut h);
    }
    assert_eq!(h.save_calls, 0);
    type_str(&mut a, "x");
    a.frame(10_000, &mut h);
    assert_eq!(h.save_calls, 1);
    assert_eq!(h.saves[0].len(), 101);
}

#[test]
fn a_refused_save_is_tried_again_later_and_then_less_often() {
    let mut h = Fake {
        refuse: true,
        ..Fake::default()
    };
    let mut a = app(&mut h);
    a.frame(0, &mut h);
    type_str(&mut a, "x");
    a.frame(10, &mut h);
    a.frame(1510, &mut h);
    assert_eq!(h.save_calls, 1);
    assert!(a.unsaved());
    assert!(texts(&h).contains(&"Not saved".to_owned()));
    // Not again within 5 s; then again.
    for t in (1600..6500).step_by(100) {
        a.frame(t, &mut h);
    }
    assert_eq!(h.save_calls, 1);
    a.frame(6510, &mut h);
    assert_eq!(h.save_calls, 2);
    // And the host takes it: kept, and said.
    h.refuse = false;
    let mut t = 6510;
    while h.saves.is_empty() {
        t += 100;
        a.frame(t, &mut h);
        assert!(t < 100_000);
    }
    assert!(t < 6510 + 15_000);
    assert_eq!(h.saves[0], b"x");
    a.frame(t + 100, &mut h);
    assert!(texts(&h).contains(&"Saved".to_owned()));
    assert!(!a.unsaved());
    // The wait never grows past a minute.
    let mut h = Fake {
        refuse: true,
        ..Fake::default()
    };
    let mut a = app(&mut h);
    type_str(&mut a, "x");
    let mut last = 0;
    let mut gaps = Vec::new();
    let mut calls = 0;
    for t in (0..400_000).step_by(100) {
        a.frame(t, &mut h);
        if h.save_calls != calls {
            calls = h.save_calls;
            gaps.push(t - last);
            last = t;
        }
    }
    assert!(gaps.iter().skip(1).all(|g| *g <= 60_100), "{gaps:?}");
    assert!(gaps.len() < 14, "{gaps:?}");
}

#[test]
fn without_a_blob_it_works_and_says_not_saved() {
    let mut h = Fake {
        none: true,
        ..Fake::default()
    };
    let mut a = app(&mut h);
    a.frame(0, &mut h);
    assert!(
        !texts(&h).iter().any(|t| t.contains("saved")),
        "nothing to say yet"
    );
    type_str(&mut a, "still works");
    a.frame(10, &mut h);
    a.frame(5000, &mut h);
    assert!(texts(&h).contains(&"still works".to_owned()));
    assert!(texts(&h).contains(&"Not saved".to_owned()));
    assert!(!texts(&h).contains(&"Saved".to_owned()));
    a.input(4, 0, 0, 8);
    a.frame(5100, &mut h);
    assert!(texts(&h).contains(&"Not saved".to_owned()));
}

#[test]
fn it_asks_to_be_called_again_and_never_sends() {
    let mut h = Fake::default();
    let mut a = app(&mut h);
    for t in [0, 1, 1_000_000, i64::MAX / 4] {
        assert_eq!(a.frame(t, &mut h), 1);
    }
}

#[test]
fn a_long_session_of_anything_leaves_a_sound_page() {
    let mut h = Fake::default();
    let mut a = app(&mut h);
    let mut x = 99u64;
    let mut rnd = move || {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (x >> 33) as i32
    };
    let mut now = 0;
    for _ in 0..20_000 {
        let r = rnd();
        let (kind, key) = match r % 9 {
            0..=2 => (8, [0x61, 0xe9, 0x65e5, 0x1f600, 0x20][(rnd() % 5) as usize]),
            3 => (4, [8, 127, 13, 9, 37, 38, 39, 40][(rnd() % 8) as usize]),
            4 => (2, 0),
            5 => (6, rnd() % 21 - 10),
            6 => (rnd() % 12, rnd()),
            _ => (4, [8, 37, 39][(rnd() % 3) as usize]),
        };
        a.input(kind, rnd() % 1200 - 100, rnd() % 800 - 50, key);
        if rnd() % 7 == 0 {
            now += i64::from(rnd() % 3000);
            a.frame(now, &mut h);
        }
        if rnd() % 500 == 0 {
            sound(a.page());
        }
    }
    sound(a.page());
    read(h.frames.last().unwrap());
}

#[test]
fn the_section_is_what_the_design_says() {
    assert_eq!(
        core::str::from_utf8(&crate::ABOUT_JSON).unwrap(),
        r#"{"v":1,"name":"Notepad","seats":[1,1],"about":"A page of text, kept on this machine."}"#
    );
    assert!(crate::ABOUT_JSON.len() <= 1024);
}
