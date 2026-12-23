//! Plain reproductions of review 23's findings on the native parser:
//! `cargo test --release -- --nocapture` in fuzz-markup/rust. They assert
//! what the parser does today, so a fix shows up here as a failing line.
use markup_fuzz::markup::{Block::*, Inline::*, parse};
use std::time::Instant;

fn time(s: &str) -> f64 {
    let t0 = Instant::now();
    let _ = parse(s);
    t0.elapsed().as_secs_f64() * 1000.0
}

/// R23-1: every `*` that opens looks for its close to the end of the
/// text; when none closes, that is quadratic, and up to 8 levels of
/// nesting reparse the inside again.
#[test]
fn r23_1_quadratic_marks() {
    for n in [1200, 4000, 10_000] {
        let flat = "*a ".repeat(n / 3);
        let nested = "*a".repeat(8) + &"*a ".repeat(n / 3 - 8);
        println!("R23-1 {n:>5} chars: `*a ` {:.1} ms, nested {:.1} ms", time(&flat), time(&nested));
    }
    // Twice the text, about four times the time: not linear.
    let (a, b) = (time(&"*a ".repeat(1500)), time(&"*a ".repeat(3000)));
    println!("R23-1 4500 -> 9000 chars: {a:.1} ms -> {b:.1} ms ({:.1}x)", b / a);
}

/// R23-4: every line that opens a fence looks for its close to the end.
#[test]
fn r23_4_quadratic_fences() {
    for n in [4000, 10_000] {
        println!("R23-4 {n:>5} chars of ```x\\n: {:.1} ms", time(&"```x\n".repeat(n / 5)));
    }
}

/// R23-3: a direction override before an address: a link whose letters
/// are drawn reversed, so it reads as another host. Same tree as the web.
#[test]
fn r23_3_override_before_a_link() {
    assert_eq!(
        parse("\u{202E}https://evil.example/moc.knab.www//:sptth"),
        vec![Paragraph(vec![
            Text("\u{202E}".into()),
            Link("https://evil.example/moc.knab.www//:sptth".into())
        ])]
    );
}

/// R23-5..8: where the two clients part (see the report for the web side).
#[test]
fn r23_5_to_8_differences() {
    // R23-5: an address the web's URL parser refuses was a link here; it
    // is text now (the repository's own fix, `parses` in `markup.rs`).
    assert_eq!(parse("http://["), vec![Paragraph(vec![Text("http://[".into())])]);
    assert_eq!(parse("http://\u{202E}x"), vec![Paragraph(vec![Text("http://\u{202E}x".into())])]);
    // R23-6: a letter outside ASCII before the scheme: no link here, one on the web.
    assert_eq!(parse("ßhttp://a.b"), vec![Paragraph(vec![Text("ßhttp://a.b".into())])]);
    // R23-7: U+FEFF was no space here (it is to JavaScript's \s) and is now
    // one (it ends the address); U+0085 is one (it is not there).
    assert_eq!(parse("http://x\u{FEFF}"), vec![Paragraph(vec![Link("http://x".into())])]);
    assert_eq!(parse("*a\u{0085}*"), vec![Paragraph(vec![Text("*a\u{0085}*".into())])]);
    // R23-8: an address of only punctuation is not taken whole, so marks inside it count.
    assert_eq!(
        parse("http://*****"),
        vec![Paragraph(vec![Text("http://".into()), Bold(vec![Text("*".into())])])]
    );
}

/// Found by `markup_parse` in December 2026: a link whose host is not ASCII
/// is shown as the browser goes to it (`xn--…`), which is longer than what
/// was written, and the target held the text shown to the length of the
/// input. The parser is as meant; the bound is now the growth a host can
/// have (`GROWTH`).
#[test]
fn an_idn_host_is_shown_longer_than_written_within_the_bound() {
    use markup_fuzz::{GROWTH, check};
    let input = std::fs::read_to_string("../inputs/idn-host-longer-than-written.txt").unwrap();
    assert_eq!(input, "https://ü");
    assert_eq!(parse(&input), vec![Paragraph(vec![Link("https://xn--tda".into())])]);
    check(&input);
    // The host that grows most of those that parse, three times in a row.
    let worst = "https://㍿.㍿.㍿";
    check(worst);
    for c in ['ü', '㍿', '\u{10FFFF}', 'é'] {
        let text = format!("https://{c}.{c}.{c}");
        let Some(Paragraph(inline)) = parse(&text).into_iter().next() else { continue };
        let shown: usize = inline
            .iter()
            .map(|n| if let Link(t) | Text(t) = n { t.len() } else { 0 })
            .sum();
        assert!(shown <= GROWTH * text.len(), "{text}: {shown}");
        check(&text);
    }
}

/// Found by `markup_parse` in December 2026: control characters in an
/// address are shown as `%xx` (`shown()`), which is not what was written,
/// and the target held a link to be written as it stands. As meant: a
/// control character is not visible, `%01` is.
#[test]
fn a_control_character_in_an_address_is_shown_as_percent_xx() {
    let input =
        std::fs::read_to_string("../inputs/control-in-address-shown-as-percent.txt").unwrap();
    let links: Vec<String> = parse(&input)
        .iter()
        .flat_map(|b| match b {
            Paragraph(c) => c.clone(),
            _ => vec![],
        })
        .filter_map(|n| if let Link(l) = n { Some(l) } else { None })
        .collect();
    assert_eq!(links.len(), 1);
    assert!(links[0].contains("%01%00") && !links[0].contains('\u{1}'), "{links:?}");
    markup_fuzz::check(&input);
    // Printable ASCII is still shown as written.
    for text in ["https://a.org/x", "see https://u@a.org:8080/p?q#f.", "https://a.org/%41"] {
        markup_fuzz::check(text);
    }
}
