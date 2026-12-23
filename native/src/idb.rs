//! The desktop app's own sounds of the soundboard, read from outside. The
//! web client keeps them in IndexedDB (`client/src/lib/sounds.svelte.ts`:
//! database `schatter`, object store `sounds`, records `{ id, name, color,
//! file }`), which Chromium writes beside `Local Storage`, under the
//! origin's name: `IndexedDB/app_schatter_0.indexeddb.leveldb` (the
//! records, in LevelDB, read by `leveldb.rs`) and `….indexeddb.blob` (the
//! files, one each).
//!
//! What Chromium writes there, as far as it is read here: keys are a
//! prefix of three numbers (database, object store, index; each as few
//! little-endian bytes as it takes, their lengths in the first byte) and
//! then what the key is. The database's number is under the global
//! prefix (0, 0, 0) at `0xC9`, origin and name; an object store's name at
//! (database, 0, 0), `0x32`, the store's number, `0`; the records at
//! (database, store, 1) and, for what a record holds of files, at
//! (database, store, 3). A record's value is its version, Blink's
//! envelope (`0xFF`, a version, a trailer's place) and V8's serialization
//! of the object, whose `file` is a host object: a reference (`File` or
//! `Blob`) to the files list of the record at (database, store, 3). The
//! file itself is `<database in hex>/<number >> 8, two hex digits>/<number
//! in hex>` in the blob folder.
//!
//! Nothing here is believed and nothing is written: the folders are only
//! read (and a file only if it is a plain file of the size the database
//! says, at most what this program keeps of a sound), every length is
//! checked against what is there, and what does not read is an error of
//! the whole database or, of one record, a sound that is left (counted).

use std::path::{Path, PathBuf};

use crate::leveldb;

/// Records looked at, at most; what is more is not looked at.
const MAX_RECORDS: usize = 1024;
/// The longest string (bytes) of a record that is read.
const MAX_STRING: usize = 1024;
/// Properties of a record that are read.
const MAX_PROPS: usize = 16;
/// Files one record lists.
const MAX_EXTERNAL: usize = 16;
/// Padding bytes V8 may put before a tag.
const MAX_PADDING: usize = 8;

/// One of the desktop app's sounds, as far as the database tells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sound {
    pub id: String,
    pub name: String,
    pub color: String,
    /// Where its file is, of the size the database says.
    pub file: PathBuf,
}

/// What the desktop app's IndexedDB holds of sounds.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// In the order the web client shows them: by their ids.
    pub sounds: Vec<Sound>,
    /// Records or files that could not be read.
    pub unreadable: usize,
}

/// What `userdata` (the desktop app's folder) keeps of sounds. No such
/// database is `Ok` and empty; one that does not read is an error.
pub fn read(userdata: &Path) -> Result<Found, String> {
    let folder = userdata.join("IndexedDB");
    let Some(name) = std::fs::read_dir(&folder).ok().and_then(|entries| {
        let mut names: Vec<String> = entries
            .take(1024)
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("app_schatter_") && n.ends_with(".indexeddb.leveldb"))
            .collect();
        names.sort();
        names.into_iter().next()
    }) else {
        return Ok(Found::default());
    };
    let blobs = folder.join(name.replace(".leveldb", ".blob"));
    let limits = leveldb::Limits {
        file: 32 << 20,
        total: 64 << 20,
        files: 64,
        keys: 8192,
        value: 1 << 20,
        block: 8 << 20,
        // IndexedDB orders its keys by its own comparator; what is read
        // here is never looked up by order.
        comparator: "idb_cmp1",
    };
    let entries = match leveldb::read(&folder.join(&name), &[], limits) {
        Ok(entries) => entries,
        Err(leveldb::Error::Missing) => return Ok(Found::default()),
        Err(e) => return Err(e.to_string()),
    };
    sounds(&entries, &blobs)
}

/// The sounds in the entries of a database.
fn sounds(
    entries: &std::collections::BTreeMap<Vec<u8>, Vec<u8>>,
    blobs: &Path,
) -> Result<Found, String> {
    let Some(db) = database(entries, "schatter") else {
        return Ok(Found::default());
    };
    let Some(store) = object_store(entries, db, "sounds") else {
        return Ok(Found::default());
    };
    let data = prefix(db, store, 1);
    let files = prefix(db, store, 3);
    let mut found = Found::default();
    let mut seen = 0usize;
    for (key, value) in entries.range(data.clone()..) {
        let Some(rest) = key.strip_prefix(data.as_slice()) else {
            break;
        };
        seen += 1;
        if seen > MAX_RECORDS {
            return Err("it keeps more sounds than can be read".into());
        }
        let mut listed = files.clone();
        listed.extend_from_slice(rest);
        let external = entries.get(&listed).map(Vec::as_slice).unwrap_or(&[]);
        match record(value, external, db, blobs) {
            Some(sound) => found.sounds.push(sound),
            None => found.unreadable += 1,
        }
    }
    found.sounds.sort_by(|a, b| a.id.cmp(&b.id));
    // The same id twice cannot be (the id is the key); one that came
    // from damage is one sound.
    found.sounds.dedup_by(|a, b| a.id == b.id);
    Ok(found)
}

/// The number of the database called `name`, from the global entries.
fn database(entries: &std::collections::BTreeMap<Vec<u8>, Vec<u8>>, name: &str) -> Option<u64> {
    const HEAD: [u8; 5] = [0, 0, 0, 0, 0xC9];
    for (key, value) in entries.range(HEAD.to_vec()..) {
        let Some(rest) = key.strip_prefix(HEAD.as_slice()) else {
            break;
        };
        let mut at = Bytes(rest);
        let (Some(_origin), Some(called)) = (at.string16(), at.string16()) else {
            continue;
        };
        if called == name
            && at.0.is_empty()
            && let Some(id) = Bytes(value).varint()
            && (1..=u64::from(u32::MAX)).contains(&id)
        {
            return Some(id);
        }
    }
    None
}

/// The number of the object store called `name` of database `db`.
fn object_store(
    entries: &std::collections::BTreeMap<Vec<u8>, Vec<u8>>,
    db: u64,
    name: &str,
) -> Option<u64> {
    let mut head = prefix(db, 0, 0);
    head.push(0x32);
    for (key, value) in entries.range(head.clone()..) {
        let Some(rest) = key.strip_prefix(head.as_slice()) else {
            break;
        };
        let mut at = Bytes(rest);
        let Some(id) = at.varint() else {
            continue;
        };
        // `0`: the store's name; the other fields are not asked.
        if at.0 != [0] || !(1..=u64::from(u32::MAX)).contains(&id) {
            continue;
        }
        if utf16_be(value).as_deref() == Some(name) {
            return Some(id);
        }
    }
    None
}

/// A key's prefix: database, object store and index, each as few bytes
/// as it takes, their lengths in the first.
fn prefix(db: u64, store: u64, index: u64) -> Vec<u8> {
    let size = |n: u64| (8 - (n.leading_zeros() / 8) as usize).max(1);
    let (d, s, i) = (size(db), size(store), size(index));
    let mut out = vec![(((d - 1) << 5) | ((s - 1) << 2) | (i - 1)) as u8];
    for (n, len) in [(db, d), (store, s), (index, i)] {
        out.extend_from_slice(&n.to_le_bytes()[..len]);
    }
    out
}

/// One record: its value, what the database lists of its files, the
/// database's number (for where the files are) and the blob folder.
fn record(value: &[u8], external: &[u8], db: u64, blobs: &Path) -> Option<Sound> {
    let (fields, reference) = object(value)?;
    let list = externals(external)?;
    let file = list.get(reference)?;
    let path = blobs
        .join(format!("{db:x}"))
        .join(format!("{:02x}", (file.number >> 8) & 0xff))
        .join(format!("{:x}", file.number));
    // A plain file of the size the database says, no larger than a sound
    // here may be: not a link, not a pipe.
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() != file.size || meta.len() > crate::sounds::MAX_BYTES as u64 {
        return None;
    }
    let id = fields.id.filter(|id| !id.is_empty() && id.len() <= 64)?;
    Some(Sound {
        id,
        name: crate::names::clean(&fields.name.unwrap_or_default()),
        color: fields.color.unwrap_or_default(),
        file: path,
    })
}

struct Fields {
    id: Option<String>,
    name: Option<String>,
    color: Option<String>,
}

/// A record's value: Chromium's version of the record, Blink's envelope
/// and V8's object; the fields and which of the record's files `file`
/// is.
fn object(value: &[u8]) -> Option<(Fields, usize)> {
    let mut at = Bytes(value);
    let _record_version = at.varint()?;
    // Blink: 0xFF, its version, and from version 21 the place of a trailer.
    (at.byte()? == 0xFF).then_some(())?;
    let blink = at.varint()?;
    if blink > 1 << 16 {
        return None;
    }
    if at.0.first() == Some(&0xFE) {
        at.take(1 + 8 + 4)?;
    }
    // V8: 0xFF, its version, the value.
    (at.byte()? == 0xFF).then_some(())?;
    let v8 = at.varint()?;
    if !(13..=1 << 8).contains(&v8) {
        return None;
    }
    (at.tag()? == b'o').then_some(())?;
    let mut fields = Fields {
        id: None,
        name: None,
        color: None,
    };
    let mut file = None;
    let mut props = 0usize;
    loop {
        let tag = at.tag()?;
        if tag == b'{' {
            // The end: as many properties as it says.
            return if at.varint()? == props as u64 {
                Some((fields, file?))
            } else {
                None
            };
        }
        props += 1;
        if props > MAX_PROPS {
            return None;
        }
        let key = at.string(tag)?;
        let tag = at.tag()?;
        match (key.as_str(), tag) {
            ("file", b'\\') => {
                // Blink's host objects: a file (`e`) or a blob (`i`) of
                // the record's list.
                matches!(at.byte()?, b'e' | b'i').then_some(())?;
                file = Some(usize::try_from(at.varint()?).ok()?);
            }
            (_, b'\\') => return None,
            _ => {
                let kept = at.scalar(tag)?;
                match (key.as_str(), kept) {
                    ("id", Some(s)) => fields.id = Some(s),
                    ("name", Some(s)) => fields.name = Some(s),
                    ("color", Some(s)) => fields.color = Some(s),
                    _ => {}
                }
            }
        }
    }
}

/// What the database lists of a record's files.
struct External {
    number: u64,
    size: u64,
}

/// The files of a record, in the order its value refers to them. A
/// record without files has no entry.
fn externals(list: &[u8]) -> Option<Vec<External>> {
    let mut at = Bytes(list);
    let mut out = Vec::new();
    while !at.0.is_empty() {
        if out.len() >= MAX_EXTERNAL {
            return None;
        }
        let kind = at.byte()?;
        let number = at.varint()?;
        let _mime = at.string16()?;
        let size = at.varint()?;
        match kind {
            0 => {}
            // A `File`: its name and when it was changed, too.
            1 => {
                let _name = at.string16()?;
                let _changed = at.varint()?;
            }
            _ => return None,
        }
        out.push(External { number, size });
    }
    Some(out)
}

/// UTF-16, big-endian, with no length of its own (what a store's name is).
fn utf16_be(raw: &[u8]) -> Option<String> {
    if !raw.len().is_multiple_of(2) || raw.len() > 2 * MAX_STRING {
        return None;
    }
    let units: Vec<u16> = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_be_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16(&units).ok()
}

/// A reader of what is left of some bytes; every read has an end.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    /// A base-128 number, least significant group first, of at most 64
    /// bits.
    fn varint(&mut self) -> Option<u64> {
        let mut n = 0u64;
        for shift in (0..64).step_by(7) {
            let b = self.byte()?;
            n |= u64::from(b & 0x7f).checked_shl(shift)?;
            if b & 0x80 == 0 {
                return Some(n);
            }
        }
        None
    }

    /// A string as Chromium's keys write it: its length in characters,
    /// then UTF-16, big-endian.
    fn string16(&mut self) -> Option<String> {
        let len = usize::try_from(self.varint()?).ok()?;
        if len > MAX_STRING {
            return None;
        }
        utf16_be(self.take(len.checked_mul(2)?)?)
    }

    /// V8's next tag: the padding it puts before what must be aligned is
    /// not one.
    fn tag(&mut self) -> Option<u8> {
        for _ in 0..=MAX_PADDING {
            match self.byte()? {
                0 => {}
                tag => return Some(tag),
            }
        }
        None
    }

    /// A string of V8's, whose tag was read: one-byte (Latin-1),
    /// two-byte (UTF-16, little-endian) or UTF-8.
    fn string(&mut self, tag: u8) -> Option<String> {
        let len = usize::try_from(self.varint()?).ok()?;
        if len > MAX_STRING {
            return None;
        }
        let raw = self.take(len)?;
        match tag {
            b'"' => Some(raw.iter().map(|&b| char::from(b)).collect()),
            b'S' => String::from_utf8(raw.to_vec()).ok(),
            b'c' if len.is_multiple_of(2) => {
                let units: Vec<u16> = raw
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                String::from_utf16(&units).ok()
            }
            _ => None,
        }
    }

    /// A value of a record that is not an object: a string (`Some`) or
    /// something plain that is skipped (`None`). Anything else is not
    /// read.
    fn scalar(&mut self, tag: u8) -> Option<Option<String>> {
        match tag {
            b'"' | b'c' | b'S' => self.string(tag).map(Some),
            b'_' | b'0' | b'T' | b'F' => Some(None),
            b'I' | b'U' => self.varint().map(|_| None),
            b'N' => self.take(8).map(|_| None),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// The folder Chromium wrote for the page's store (`tests/electron/idb`):
    /// four sounds put, the fourth deleted again, the third a file that is
    /// no sound.
    fn fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/electron/idb")
    }

    fn entries() -> BTreeMap<Vec<u8>, Vec<u8>> {
        let db = fixture().join("IndexedDB/app_schatter_0.indexeddb.leveldb");
        leveldb::read(
            &db,
            &[],
            leveldb::Limits {
                comparator: "idb_cmp1",
                ..leveldb::Limits::default()
            },
        )
        .unwrap()
    }

    fn blobs() -> PathBuf {
        fixture().join("IndexedDB/app_schatter_0.indexeddb.blob")
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("schatter-idb-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn what_chromium_wrote_is_read() {
        let found = read(&fixture()).unwrap();
        assert_eq!(found.unreadable, 0);
        let names: Vec<(&str, &str, &str)> = found
            .sounds
            .iter()
            .map(|s| (s.id.as_str(), s.name.as_str(), s.color.as_str()))
            .collect();
        // By id, as the web client lists them; the deleted one is not there.
        assert_eq!(
            names,
            [
                ("01KAAAAAAAAAAAAAAAAAAAAAAA", "Ping", "#e5484d"),
                ("01KBBBBBBBBBBBBBBBBBBBBBBB", "Dönk ✓", "#30a46c"),
                ("01KCCCCCCCCCCCCCCCCCCCCCCC", "Not a sound", "red"),
            ]
        );
        assert_eq!(found.sounds[0].file, blobs().join("1").join("00").join("2"));
        assert!(std::fs::metadata(&found.sounds[1].file).unwrap().len() > 1000);
    }

    #[test]
    fn a_database_is_read_only_as_the_ordering_it_names() {
        // IndexedDB is not ordered as localStorage is: read as that, it is
        // not what it says it is.
        let db = fixture().join("IndexedDB/app_schatter_0.indexeddb.leveldb");
        assert!(matches!(
            leveldb::read(&db, &[], leveldb::Limits::default()),
            Err(leveldb::Error::Damaged(_))
        ));
    }

    #[test]
    fn no_database_or_no_store_is_no_sounds() {
        let empty = scratch("empty");
        assert_eq!(read(&empty).unwrap(), Found::default());
        std::fs::create_dir_all(empty.join("IndexedDB")).unwrap();
        assert_eq!(read(&empty).unwrap(), Found::default());
        // A database of another name, a store of another name.
        let mut e = entries();
        let name: Vec<u8> = "sounds"
            .encode_utf16()
            .flat_map(|u| u.to_be_bytes())
            .collect();
        let other: Vec<u8> = "soundz"
            .encode_utf16()
            .flat_map(|u| u.to_be_bytes())
            .collect();
        for v in e.values_mut() {
            if *v == name {
                v.clone_from(&other);
            }
        }
        assert_eq!(sounds(&e, &blobs()).unwrap(), Found::default());
        let _ = std::fs::remove_dir_all(&empty);
    }

    /// The record of the first sound, the key of its record, and of what
    /// lists its files.
    fn first(e: &BTreeMap<Vec<u8>, Vec<u8>>) -> (Vec<u8>, Vec<u8>) {
        let data = prefix(1, 1, 1);
        let key = e
            .keys()
            .find(|k| k.starts_with(&data))
            .cloned()
            .expect("a record");
        let mut listed = prefix(1, 1, 3);
        listed.extend_from_slice(&key[data.len()..]);
        (key, listed)
    }

    #[test]
    fn a_record_that_does_not_read_is_one_sound_left_not_the_others() {
        let (key, listed) = first(&entries());
        type Damage = Box<dyn Fn(&mut BTreeMap<Vec<u8>, Vec<u8>>)>;
        let damage: Vec<(&str, Damage)> = vec![
            ("the value cut", {
                let key = key.clone();
                Box::new(move |e| e.get_mut(&key).unwrap().truncate(20))
            }),
            ("not Blink's envelope", {
                let key = key.clone();
                Box::new(move |e| e.get_mut(&key).unwrap()[1] = 0)
            }),
            ("a number of properties that is not so", {
                let key = key.clone();
                Box::new(move |e| {
                    let v = e.get_mut(&key).unwrap();
                    let at = v.iter().position(|&b| b == b'{').unwrap();
                    v[at + 1] += 1;
                })
            }),
            ("no list of files", {
                let listed = listed.clone();
                Box::new(move |e| {
                    e.remove(&listed);
                })
            }),
            ("a list of files cut", {
                let listed = listed.clone();
                Box::new(move |e| e.get_mut(&listed).unwrap().truncate(5))
            }),
            ("a file of another size", {
                let listed = listed.clone();
                Box::new(move |e| {
                    let v = e.get_mut(&listed).unwrap();
                    // Kind, number, the mime's length and characters, then the size.
                    let at = 2 + 1 + 18;
                    v[at] = v[at].wrapping_add(1);
                })
            }),
            ("a file that is not there", {
                let listed = listed.clone();
                Box::new(move |e| e.get_mut(&listed).unwrap()[1] = 99)
            }),
            ("a kind of file nobody knows", {
                let listed = listed.clone();
                Box::new(move |e| e.get_mut(&listed).unwrap()[0] = 9)
            }),
        ];
        for (what, change) in damage {
            let mut e = entries();
            change(&mut e);
            let found = sounds(&e, &blobs()).unwrap();
            assert_eq!(found.unreadable, 1, "{what}");
            assert_eq!(found.sounds.len(), 2, "{what}");
        }
    }

    #[test]
    fn a_file_that_is_no_plain_file_or_too_large_is_not_read() {
        let dir = scratch("blobs");
        let (big, folder) = (dir.join("big"), dir.join("folder"));
        // Copies of the blob folder with each of the three put in place of
        // the first sound's file.
        let e = entries();
        for what in ["big", "link", "folder"] {
            let copy = dir.join(format!("copy-{what}"));
            let place = copy.join("1/00");
            std::fs::create_dir_all(&place).unwrap();
            for n in ["2", "3", "4"] {
                std::fs::copy(blobs().join("1/00").join(n), place.join(n)).unwrap();
            }
            std::fs::remove_file(place.join("2")).unwrap();
            match what {
                "big" => {
                    // The size says what it is, and it is more than a sound may be.
                    let size = crate::sounds::MAX_BYTES + 1;
                    std::fs::write(&big, vec![0u8; size]).unwrap();
                    std::fs::copy(&big, place.join("2")).unwrap();
                }
                "link" => {
                    #[cfg(unix)]
                    std::os::unix::fs::symlink(place.join("3"), place.join("2")).unwrap();
                    #[cfg(not(unix))]
                    continue;
                }
                _ => std::fs::create_dir_all(&folder)
                    .and_then(|_| std::fs::create_dir(place.join("2")))
                    .unwrap(),
            }
            let found = sounds(&e, &copy).unwrap();
            assert_eq!(found.sounds.len(), 2, "{what}");
            assert_eq!(found.unreadable, 1, "{what}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_is_not_the_stores_shape_is_never_a_panic() {
        // Every byte of every value changed in turn, and every value cut at
        // every place: an error or fewer sounds, never more than there were
        // and never a panic.
        let base = entries();
        for key in base.keys().cloned().collect::<Vec<_>>() {
            let value = &base[&key];
            for at in 0..value.len() {
                for to in [0x00u8, 0xff, 0x7f] {
                    let mut e = base.clone();
                    e.get_mut(&key).unwrap()[at] = to;
                    if let Ok(found) = sounds(&e, &blobs()) {
                        assert!(found.sounds.len() + found.unreadable <= 3);
                    }
                }
                let mut e = base.clone();
                e.get_mut(&key).unwrap().truncate(at);
                let _ = sounds(&e, &blobs());
            }
        }
    }

    #[test]
    fn what_is_asked_for_has_an_end() {
        // More records than are read are an error, not a long wait.
        let mut e = BTreeMap::new();
        let (data, listed) = {
            let (k, l) = first(&entries());
            (k, l)
        };
        for (k, v) in entries() {
            if !k.starts_with(&prefix(1, 1, 1)) && !k.starts_with(&prefix(1, 1, 3)) {
                e.insert(k, v);
            }
        }
        for n in 0..MAX_RECORDS + 1 {
            let mut k = prefix(1, 1, 1);
            k.extend_from_slice(&[1, 4]);
            k.extend(
                format!("{n:04}")
                    .encode_utf16()
                    .flat_map(|u| u.to_be_bytes()),
            );
            e.insert(k, entries()[&data].clone());
        }
        let _ = listed;
        assert!(sounds(&e, &blobs()).is_err());
        // Strings, properties and files of a record have their ends.
        let mut at = Bytes(&[0x22, 0xff, 0x7f]);
        assert_eq!(at.tag(), Some(b'"'));
        assert_eq!(at.string(b'"'), None);
        assert_eq!(Bytes(&[0x80; 12]).varint(), None);
        assert_eq!(Bytes(&[0; 20]).tag(), None);
        assert!(externals(&[0, 1, 0, 1].repeat(MAX_EXTERNAL + 1)).is_none());
    }

    #[test]
    fn a_key_is_prefixed_as_chromium_does() {
        assert_eq!(prefix(1, 1, 1), [0x00, 1, 1, 1]);
        assert_eq!(prefix(1, 0, 0), [0x00, 1, 0, 0]);
        // Wider numbers take as many bytes as they need.
        assert_eq!(prefix(300, 1, 3), [0x20, 0x2c, 0x01, 1, 3]);
    }
}
