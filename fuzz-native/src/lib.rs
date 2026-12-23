//! The native client's readers of files anyone can make, taken in by path
//! from `native/src` (a program, not a library), with the little of the
//! program they lean on.

// At the root, as siblings: they name each other as `super::`.
#[path = "../../native/src/film/flac.rs"]
pub mod flac;
#[path = "../../native/src/film/heads.rs"]
pub mod heads;
#[path = "../../native/src/film/index.rs"]
pub mod index;
#[path = "../../native/src/film/mkv.rs"]
pub mod mkv;
#[path = "../../native/src/film/mp4.rs"]
pub mod mp4;
#[path = "../../native/src/film/mpa.rs"]
pub mod mpa;
#[path = "../../native/src/film/ogg.rs"]
pub mod ogg;
#[path = "../../native/src/film/wav.rs"]
pub mod wav;

pub mod film {
    pub use crate::{flac, heads, index, mkv, mp4, mpa, ogg, wav};
}

// `index.rs` takes the name of a film's codec from the video crate, which
// would bring OpenH264 and the screens' capture with it: this crate stands
// in for it, with the same enum.
extern crate self as schatter_video;

/// `schatter_video::FilmCodec`, as `native/crates/video/src/film.rs` has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilmCodec {
    /// H.264, with its `avcC` record.
    H264(Vec<u8>),
    Vp8,
    Vp9,
    /// AV1, with its `av1C` record.
    Av1(Vec<u8>),
}

#[path = "../../native/src/leveldb.rs"]
pub mod leveldb;

#[path = "../../native/src/idb.rs"]
pub mod idb;

/// `store::read_up_to`, as `native/src/store.rs` has it.
pub mod store {
    use std::path::Path;

    pub fn read_up_to(path: &Path, limit: u64) -> std::io::Result<Option<Vec<u8>>> {
        use std::io::Read;
        if !std::fs::metadata(path)?.is_file() {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        let file = std::fs::File::open(path)?;
        let mut data = Vec::new();
        file.take(limit.saturating_add(1)).read_to_end(&mut data)?;
        Ok((data.len() as u64 <= limit).then_some(data))
    }
}

pub mod sounds {
    pub const MAX_BYTES: usize = 5 << 20;
}

pub mod names {
    pub fn clean(name: &str) -> String {
        name.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

/// The files of a LevelDB folder an input is cut into.
pub const FILES: [&str; 6] = [
    "CURRENT",
    "MANIFEST-000001",
    "000003.log",
    "000004.log",
    "000005.ldb",
    "000006.ldb",
];

/// Writes the input as files of `dir`: each a byte naming which (of
/// [`FILES`]), two bytes of its length (little-endian), then its bytes.
pub fn unpack(input: &[u8], dir: &std::path::Path) {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let mut rest = input;
    while rest.len() >= 3 {
        let name = FILES[usize::from(rest[0]) % FILES.len()];
        let n = usize::from(u16::from_le_bytes([rest[1], rest[2]])).min(rest.len() - 3);
        std::fs::write(dir.join(name), &rest[3..3 + n]).unwrap();
        rest = &rest[3 + n..];
    }
}

/// The opposite of [`unpack`], for seeds.
pub fn pack(dir: &std::path::Path) -> Vec<u8> {
    let mut out = Vec::new();
    for (i, name) in FILES.iter().enumerate() {
        if let Ok(data) = std::fs::read(dir.join(name)) {
            if data.len() > u16::MAX as usize {
                continue;
            }
            out.push(i as u8);
            out.extend((data.len() as u16).to_le_bytes());
            out.extend(data);
        }
    }
    out
}

/// A folder of this process's own, in memory where there is one.
pub fn scratch(name: &str) -> std::path::PathBuf {
    let base = if std::path::Path::new("/dev/shm").is_dir() {
        std::path::PathBuf::from("/dev/shm")
    } else {
        std::env::temp_dir()
    };
    base.join(format!("schatter-fuzz-{name}-{}", std::process::id()))
}
