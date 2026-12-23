//! Writes the seeds: the films of `native/tests/films` and the folders
//! Electron wrote in `native/tests/electron`.

use std::path::Path;

fn main() {
    let native = Path::new(env!("CARGO_MANIFEST_DIR")).join("../native/tests");
    for (target, ext) in [
        ("film_mp4", &["mp4", "mov"][..]),
        ("film_mkv", &["mkv", "webm"]),
        (
            "film_sound",
            &[
                "mp4", "m4a", "mkv", "webm", "ogg", "opus", "oga", "wav", "flac", "mp3", "aac",
            ],
        ),
    ] {
        let dir = Path::new("corpus").join(target);
        std::fs::create_dir_all(&dir).unwrap();
        // The films, and what the fuzzer found (`native/tests/findings`).
        let found = native.join("findings");
        let both = std::fs::read_dir(native.join("films"))
            .unwrap()
            .chain(std::fs::read_dir(found).unwrap());
        for f in both.flatten() {
            let path = f.path();
            if ext
                .iter()
                .any(|e| path.extension().is_some_and(|x| x == *e))
            {
                std::fs::copy(&path, dir.join(path.file_name().unwrap())).unwrap();
            }
        }
    }
    let electron = native.join("electron");
    for (target, folders) in [
        (
            "leveldb_dir",
            vec![
                electron.join("fresh/Local Storage/leveldb"),
                electron.join("compacted/Local Storage/leveldb"),
            ],
        ),
        (
            "idb_dir",
            vec![electron.join("idb/IndexedDB/app_schatter_0.indexeddb.leveldb")],
        ),
    ] {
        let dir = Path::new("corpus").join(target);
        std::fs::create_dir_all(&dir).unwrap();
        for (i, folder) in folders.iter().enumerate() {
            let mut packed = Vec::new();
            for (n, name) in schatter_fuzz_native::FILES.iter().enumerate() {
                // The fixtures' tables and logs have other numbers.
                let real = std::fs::read_dir(folder).unwrap().flatten().find(|e| {
                    let f = e.file_name().to_string_lossy().into_owned();
                    match *name {
                        "000003.log" => f.ends_with(".log"),
                        "000005.ldb" => f.ends_with(".ldb"),
                        other => f == other,
                    }
                });
                if let Some(e) = real {
                    let mut data = std::fs::read(e.path()).unwrap();
                    data.truncate(u16::MAX as usize);
                    packed.push(n as u8);
                    packed.extend((data.len() as u16).to_le_bytes());
                    packed.extend(data);
                }
            }
            std::fs::write(dir.join(format!("seed{i}")), packed).unwrap();
        }
    }
}
