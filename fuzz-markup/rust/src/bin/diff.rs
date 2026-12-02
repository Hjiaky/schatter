//! Reads JSON strings, one per line, and writes the native client's tree
//! of each, one per line: half of the differential with markup.ts.
use std::io::{BufRead, Write};

fn main() {
    let stdin = std::io::stdin();
    let mut out = std::io::BufWriter::new(std::io::stdout());
    for line in stdin.lock().lines() {
        let line = line.expect("stdin");
        let s: String = serde_json::from_str(&line).expect("a JSON string");
        let tree = markup_fuzz::to_json(&markup_fuzz::markup::parse(&s));
        writeln!(out, "{tree}").unwrap();
        out.flush().unwrap();
    }
}
