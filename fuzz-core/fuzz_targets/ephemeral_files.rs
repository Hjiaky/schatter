//! The files of an ephemeral message as a server hands them on: the list in
//! `meta` (`ephemeral::files`), then pieces in any order, size and number
//! (`Incoming::take`), and `fresh` at any clock. Nothing panics; what is
//! held never passes the signed sizes; what is whole is what was signed.
#![no_main]

use arbitrary::Arbitrary;
use base64::Engine as _;
use libfuzzer_sys::fuzz_target;
use schatter_core::ephemeral::{self, Incoming, Piece, MAX_BYTES};
use schatter_core::wire::Ephemeral;
use schatter_fuzz_core::violated;

#[derive(Arbitrary, Debug)]
enum PieceOp {
    /// The next bytes of the true content of a file.
    Next { file: u8, len: u16 },
    /// Any piece at all.
    Any { file: u32, at: u64, data: String },
    /// Bytes, encoded, at a place.
    Bytes { file: u32, at: u64, data: Vec<u8> },
}

#[derive(Arbitrary, Debug)]
struct Input {
    /// Either a list made from contents (honest) or any text.
    raw_meta: Option<String>,
    contents: Vec<(Vec<u8>, bool)>,
    big: Option<u64>,
    ops: Vec<PieceOp>,
    ts: i64,
    ttl: u32,
    now: i64,
}

fuzz_target!(|input: Input| {
    let e = Ephemeral {
        id: "e".into(),
        channel: "c".into(),
        author: "a".into(),
        ts: input.ts,
        ttl: input.ttl,
        content: String::new(),
        meta: None,
        sig: String::new(),
        at: 0,
        seal: Default::default(),
        parts: None,
    };
    let _ = ephemeral::fresh(&e, input.now);

    let contents: Vec<Vec<u8>> = input.contents.iter().map(|(c, _)| c.clone()).collect();
    let meta = match &input.raw_meta {
        Some(raw) => raw.clone(),
        None => {
            let files: Vec<ephemeral::File> = input
                .contents
                .iter()
                .map(|(c, sp)| ephemeral::File {
                    name: ephemeral::file_name("a.bin"),
                    size: input.big.unwrap_or(c.len() as u64),
                    hash: ephemeral::hash(c),
                    mime: "x".into(),
                    spoiler: *sp,
                })
                .collect();
            ephemeral::meta(&files)
        }
    };
    let Some(files) = ephemeral::files(Some(&meta)) else {
        return;
    };
    let total: u64 = files.iter().map(|f| f.size).sum();
    if files.len() > ephemeral::MAX_FILES || total > MAX_BYTES {
        violated("eph_list_bound", || format!("{} files, {total} bytes", files.len()));
    }
    let mut incoming = Incoming::new(&files);
    let mut sent = vec![0usize; files.len()];
    for op in input.ops.iter().take(256) {
        let result = match op {
            PieceOp::Next { file, len } => {
                let index = usize::from(*file) % files.len().max(1);
                let Some(content) = contents.get(index) else { continue };
                let from = sent.get(index).copied().unwrap_or(0).min(content.len());
                let to = (from + usize::from(*len)).min(content.len());
                if let Some(s) = sent.get_mut(index) {
                    *s = to;
                }
                let data = base64::engine::general_purpose::STANDARD.encode(&content[from..to]);
                incoming.take(index as u32, from as u64, &data)
            }
            PieceOp::Any { file, at, data } => incoming.take(*file, *at, data),
            PieceOp::Bytes { file, at, data } => {
                let data = base64::engine::general_purpose::STANDARD.encode(data);
                incoming.take(*file, *at, &data)
            }
        };
        if let Ok(Piece::Whole { file, data }) = result {
            let Some(f) = files.get(file) else {
                violated("eph_whole_unknown", || format!("file {file} whole, of {}", files.len()));
                continue;
            };
            if ephemeral::hash(&data) != f.hash || data.len() as u64 != f.size {
                violated("eph_whole_unsigned", || "a whole file that is not what was signed".into());
            }
        }
        for (i, f) in files.iter().enumerate() {
            if incoming.got(i) > f.size {
                violated("eph_overflow", || format!("{} bytes of file {i} of {}", incoming.got(i), f.size));
            }
        }
    }
    let _ = incoming.over();
});
