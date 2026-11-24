//! The words of the window come from where the web client keeps them
//! (`client/src/locales/<language>/*.ts`), so that both say the same thing
//! in the same languages; words only this program needs are in
//! `locales/<language>.ts`, in the same form. Each file is one object of
//! `'key': 'text'` pairs; this reads that much TypeScript and no more, and
//! writes the tables into `words.rs`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const LANGUAGES: [&str; 2] = ["en", "de"];

fn main() {
    let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets this"));
    let client = here.join("../client/src/locales");
    let mut out = String::new();
    for language in LANGUAGES {
        let mut words = BTreeMap::new();
        let shared = client.join(language);
        println!("cargo:rerun-if-changed={}", shared.display());
        let mut files: Vec<PathBuf> = std::fs::read_dir(&shared)
            .unwrap_or_else(|e| panic!("{}: {e}", shared.display()))
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "ts"))
            .filter(|p| p.file_name().is_some_and(|n| n != "index.ts"))
            .collect();
        files.sort();
        let own = here.join("locales").join(format!("{language}.ts"));
        println!("cargo:rerun-if-changed={}", own.display());
        files.push(own);
        for file in files {
            read(&file, &mut words);
        }
        let name = language.to_uppercase();
        let _ = writeln!(out, "pub static {name}: &[(&str, &str)] = &[");
        for (key, text) in &words {
            let _ = writeln!(out, "    ({key:?}, {text:?}),");
        }
        let _ = writeln!(out, "];");
    }
    let dest = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets this")).join("words.rs");
    std::fs::write(dest, out).expect("words.rs written");
}

/// The string literals of a file, in order, and whether a `:` follows each.
fn read(file: &Path, words: &mut BTreeMap<String, String>) {
    let text = std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let mut literals: Vec<(String, bool)> = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
            }
            '\'' => {
                let mut s = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => match chars.next() {
                            Some('n') => s.push('\n'),
                            Some(other) => s.push(other),
                            None => break,
                        },
                        '\'' => break,
                        c => s.push(c),
                    }
                }
                while chars.peek().is_some_and(|c| c.is_whitespace()) {
                    chars.next();
                }
                let key = chars.peek() == Some(&':');
                literals.push((s, key));
            }
            _ => {}
        }
    }
    let mut it = literals.into_iter();
    while let Some((key, is_key)) = it.next() {
        if !is_key {
            continue;
        }
        match it.next() {
            Some((value, false)) => {
                words.insert(key, value);
            }
            _ => panic!("{}: {key} has no text", file.display()),
        }
    }
}
