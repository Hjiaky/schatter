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
    // R23-5: an address the web's URL parser refuses is a link here.
    assert_eq!(parse("http://["), vec![Paragraph(vec![Link("http://[".into())])]);
    assert_eq!(parse("http://\u{202E}x"), vec![Paragraph(vec![Link("http://\u{202E}x".into())])]);
    // R23-6: a letter outside ASCII before the scheme: no link here, one on the web.
    assert_eq!(parse("ßhttp://a.b"), vec![Paragraph(vec![Text("ßhttp://a.b".into())])]);
    // R23-7: U+FEFF is no space here (it is to JavaScript's \s), U+0085 is (it is not there).
    assert_eq!(parse("http://x\u{FEFF}"), vec![Paragraph(vec![Link("http://x\u{FEFF}".into())])]);
    assert_eq!(parse("*a\u{0085}*"), vec![Paragraph(vec![Text("*a\u{0085}*".into())])]);
    // R23-8: an address of only punctuation is not taken whole, so marks inside it count.
    assert_eq!(
        parse("http://*****"),
        vec![Paragraph(vec![Text("http://".into()), Bold(vec![Text("*".into())])])]
    );
}
