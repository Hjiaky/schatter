//! A LevelDB directory read from outside, as Chromium leaves it: what the
//! desktop app kept in `localStorage` (`migrate.rs`). Only read, never
//! written, and nothing in it is believed: the manifest names the files
//! that count, every block and record is checked against its CRC-32C,
//! every length against what is there, and every read, file and value
//! has an end. What does not read is an error, never a panic.
//!
//! The format: `CURRENT` names the manifest, a log of version edits that
//! adds and removes tables (`.ldb`, `.sst`) and says from which number on
//! the write-ahead logs (`.log`) still count. Logs hold write batches,
//! tables sorted blocks (perhaps Snappy-compressed). Each entry carries a
//! sequence number; for each key the highest one wins, and a deletion
//! there means it is gone.

use std::collections::BTreeMap;
use std::path::Path;

/// Ends of what is read.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Bytes of one file.
    pub file: u64,
    /// Bytes of all files together.
    pub total: u64,
    /// Files the manifest may name.
    pub files: usize,
    /// Keys kept (only those under the prefix asked for are kept).
    pub keys: usize,
    /// Bytes of one value.
    pub value: usize,
    /// Bytes a block may say it decompresses to.
    pub block: usize,
    /// The name of the comparator the manifest has to name: what the
    /// database was ordered by. Keys are only read here, never looked up
    /// by order, so a database ordered another way reads the same;
    /// anything else than the one named is not Chromium's.
    pub comparator: &'static str,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            file: 64 << 20,
            total: 128 << 20,
            files: 256,
            keys: 10_000,
            value: 16 << 20,
            block: 32 << 20,
            comparator: "leveldb.BytewiseComparator",
        }
    }
}

/// Why a directory did not read.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// No `CURRENT`: no database here.
    Missing,
    /// Larger than [`Limits`] allows.
    TooLarge(&'static str),
    /// Not what LevelDB writes, or damaged.
    Damaged(&'static str),
    Io(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Missing => f.write_str("no database"),
            Error::TooLarge(what) => write!(f, "{what} is larger than it can be"),
            Error::Damaged(what) => write!(f, "damaged: {what}"),
            Error::Io(e) => f.write_str(e),
        }
    }
}

type Result<T> = std::result::Result<T, Error>;

fn damaged<T>(what: &'static str) -> Result<T> {
    Err(Error::Damaged(what))
}

/// What a key holds: the newest write wins, and a deletion is `None`.
struct Newest {
    seq: u64,
    value: Option<Vec<u8>>,
}

struct Reader<'a> {
    dir: &'a Path,
    limits: Limits,
    prefix: &'a [u8],
    read: u64,
    /// Bytes of the tables' blocks taken apart, unpacked: held to
    /// [`UNPACKED`] times what may be read.
    unpacked: u64,
    /// Bytes of the keys and values kept: held to what may be read.
    kept: u64,
    keys: BTreeMap<Vec<u8>, Newest>,
}

/// How many times what may be read the blocks of the tables may unpack
/// to, all told. Snappy makes up to some twenty times its size of a
/// block; text, as `localStorage` keeps, packs to about half.
const UNPACKED: u64 = 4;

/// The live entries of the database in `dir` whose keys start with
/// `prefix`, with their values.
pub fn read(dir: &Path, prefix: &[u8], limits: Limits) -> Result<BTreeMap<Vec<u8>, Vec<u8>>> {
    let mut reader = Reader {
        dir,
        limits,
        prefix,
        read: 0,
        unpacked: 0,
        kept: 0,
        keys: BTreeMap::new(),
    };
    let current = match reader.file("CURRENT") {
        Err(Error::Io(_)) if !dir.join("CURRENT").exists() => return Err(Error::Missing),
        other => other?,
    };
    let manifest = std::str::from_utf8(&current)
        .ok()
        .and_then(|s| s.strip_suffix('\n'))
        .filter(|name| {
            name.strip_prefix("MANIFEST-")
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
        .ok_or(Error::Damaged("CURRENT"))?
        .to_owned();
    let version = reader.manifest(&manifest)?;
    for number in &version.tables {
        // Tables are `.ldb` since LevelDB 1.14, `.sst` before.
        let ldb = format!("{number:06}.ldb");
        let name = if dir.join(&ldb).exists() {
            ldb
        } else {
            format!("{number:06}.sst")
        };
        reader.table(&name)?;
    }
    for number in reader.logs(version.log)? {
        reader.log_file(&format!("{number:06}.log"))?;
    }
    Ok(reader
        .keys
        .into_iter()
        .filter_map(|(k, n)| Some((k, n.value?)))
        .collect())
}

/// The files the manifest says make the database now.
struct Version {
    tables: Vec<u64>,
    /// Logs numbered from this on still count.
    log: u64,
}

impl Reader<'_> {
    fn file(&mut self, name: &str) -> Result<Vec<u8>> {
        let path = self.dir.join(name);
        let data = crate::store::read_up_to(&path, self.limits.file)
            .map_err(|e| Error::Io(format!("{name}: {e}")))?
            .ok_or(Error::TooLarge("a file"))?;
        self.read = self.read.saturating_add(data.len() as u64);
        if self.read > self.limits.total {
            return Err(Error::TooLarge("the database"));
        }
        Ok(data)
    }

    fn manifest(&mut self, name: &str) -> Result<Version> {
        let data = self.file(name)?;
        let mut tables: Vec<u64> = Vec::new();
        let mut log = 0;
        let mut comparator_ok = false;
        for record in log_records(&data, self.limits.block)? {
            let mut r = Bytes(&record);
            while !r.0.is_empty() {
                match r.varint32()? {
                    1 => {
                        comparator_ok = r.prefixed()? == self.limits.comparator.as_bytes();
                    }
                    2 => log = r.varint64()?,
                    // Next file number, last sequence, previous log: not needed.
                    3 | 4 | 9 => {
                        r.varint64()?;
                    }
                    5 => {
                        r.varint32()?;
                        r.prefixed()?;
                    }
                    6 => {
                        r.varint32()?;
                        let number = r.varint64()?;
                        tables.retain(|&t| t != number);
                    }
                    7 => {
                        r.varint32()?;
                        let number = r.varint64()?;
                        r.varint64()?;
                        r.prefixed()?;
                        r.prefixed()?;
                        if !tables.contains(&number) {
                            if tables.len() >= self.limits.files {
                                return Err(Error::TooLarge("the list of files"));
                            }
                            tables.push(number);
                        }
                    }
                    _ => return damaged("an unknown version edit"),
                }
            }
        }
        if !comparator_ok {
            return damaged("not ordered as Chromium orders");
        }
        Ok(Version { tables, log })
    }

    /// The logs that still count, oldest first.
    fn logs(&self, from: u64) -> Result<Vec<u64>> {
        let mut logs = Vec::new();
        let entries = std::fs::read_dir(self.dir).map_err(|e| Error::Io(e.to_string()))?;
        for entry in entries.take(4096) {
            let entry = entry.map_err(|e| Error::Io(e.to_string()))?;
            let name = entry.file_name();
            let Some(number) = name
                .to_str()
                .and_then(|n| n.strip_suffix(".log"))
                .filter(|n| !n.is_empty() && n.len() <= 20 && n.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|n| n.parse::<u64>().ok())
            else {
                continue;
            };
            if number >= from {
                if logs.len() >= self.limits.files {
                    return Err(Error::TooLarge("the list of files"));
                }
                logs.push(number);
            }
        }
        logs.sort_unstable();
        Ok(logs)
    }

    fn keep(&mut self, key: &[u8], seq: u64, value: Option<&[u8]>) -> Result<()> {
        if !key.starts_with(self.prefix) {
            return Ok(());
        }
        if value.is_some_and(|v| v.len() > self.limits.value) {
            return Err(Error::TooLarge("a value"));
        }
        let size = value.map_or(0, <[u8]>::len) as u64;
        if let Some(had) = self.keys.get_mut(key) {
            if seq > had.seq {
                let before = had.value.as_ref().map_or(0, Vec::len) as u64;
                self.kept = self.kept.saturating_sub(before).saturating_add(size);
                if self.kept > self.limits.total {
                    return Err(Error::TooLarge("what is kept"));
                }
                *had = Newest {
                    seq,
                    value: value.map(<[u8]>::to_vec),
                };
            }
            return Ok(());
        }
        if self.keys.len() >= self.limits.keys {
            return Err(Error::TooLarge("the number of keys"));
        }
        self.kept = self.kept.saturating_add(key.len() as u64 + size);
        if self.kept > self.limits.total {
            return Err(Error::TooLarge("what is kept"));
        }
        self.keys.insert(
            key.to_vec(),
            Newest {
                seq,
                value: value.map(<[u8]>::to_vec),
            },
        );
        Ok(())
    }

    fn log_file(&mut self, name: &str) -> Result<()> {
        let data = self.file(name)?;
        for batch in log_records(&data, self.limits.block)? {
            let mut r = Bytes(&batch);
            let seq = r.u64()?;
            let count = r.u32()?;
            for i in 0..u64::from(count) {
                let seq = seq.checked_add(i).ok_or(Error::Damaged("a sequence"))?;
                match r.byte()? {
                    1 => {
                        let key = r.prefixed()?;
                        let value = r.prefixed()?;
                        self.keep(key, seq, Some(value))?;
                    }
                    0 => {
                        let key = r.prefixed()?;
                        self.keep(key, seq, None)?;
                    }
                    _ => return damaged("a write that is none"),
                }
            }
            if !r.0.is_empty() {
                return damaged("a write batch longer than it says");
            }
        }
        Ok(())
    }

    fn table(&mut self, name: &str) -> Result<()> {
        let data = self.file(name)?;
        const FOOTER: usize = 48;
        const MAGIC: u64 = 0xdb47_7524_8b80_fb57;
        let Some(footer) = data.len().checked_sub(FOOTER).map(|at| &data[at..]) else {
            return damaged("a table without its end");
        };
        if footer[40..] != MAGIC.to_le_bytes() {
            return damaged("a table without its mark");
        }
        let mut f = Bytes(&footer[..40]);
        let _meta = f.handle()?;
        let index = f.handle()?;
        let index = block(&data, index, self.limits.block)?;
        // A table's blocks lie one after the other, each named once by
        // the index: one block named again and again would be unpacked
        // again and again.
        let mut after = 0u64;
        for (_, handle) in entries(&index, self.limits.block)? {
            let handle = Bytes(&handle).handle()?;
            if handle.0 < after {
                return damaged("a table whose blocks are out of order");
            }
            after = handle.0.saturating_add(handle.1).saturating_add(5);
            let contents = block(&data, handle, self.limits.block)?;
            self.unpacked = self.unpacked.saturating_add(contents.len() as u64);
            if self.unpacked > self.limits.total.saturating_mul(UNPACKED) {
                return Err(Error::TooLarge("the tables, unpacked"));
            }
            for (key, value) in entries(&contents, self.limits.block)? {
                // The user's key, then seven bytes of sequence and one of kind.
                let Some(at) = key.len().checked_sub(8) else {
                    return damaged("a key without its sequence");
                };
                let trailer = u64::from_le_bytes(key[at..].try_into().unwrap_or([0; 8]));
                let (seq, kind) = (trailer >> 8, trailer & 0xff);
                match kind {
                    1 => self.keep(&key[..at], seq, Some(&value))?,
                    0 => self.keep(&key[..at], seq, None)?,
                    _ => return damaged("an entry that is none"),
                }
            }
        }
        Ok(())
    }
}

/// The payloads of a file in LevelDB's log format: blocks of 32 kB, each
/// of records with a checksum, a length and a kind, which may continue
/// across blocks. A record cut short at the end (a write that was under
/// way) ends the log, as LevelDB itself reads it.
fn log_records(data: &[u8], max: usize) -> Result<Vec<Vec<u8>>> {
    const BLOCK: usize = 32 * 1024;
    const HEAD: usize = 7;
    let mut out = Vec::new();
    let mut pending: Option<Vec<u8>> = None;
    let mut at = 0;
    while at < data.len() {
        let left_in_block = BLOCK - at % BLOCK;
        if left_in_block < HEAD {
            at += left_in_block;
            continue;
        }
        let Some(head) = data.get(at..at + HEAD) else {
            break;
        };
        let crc = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
        let len = usize::from(u16::from_le_bytes([head[4], head[5]]));
        let kind = head[6];
        if kind == 0 && len == 0 {
            // Room that was set aside and never written: the end.
            break;
        }
        if HEAD + len > left_in_block {
            return damaged("a record across its block");
        }
        let Some(payload) = data.get(at + HEAD..at + HEAD + len) else {
            break;
        };
        if unmask(crc) != crc32c(crc32c(0, &[kind]), payload) {
            return damaged("a record whose checksum is wrong");
        }
        at += HEAD + len;
        let total = pending.as_ref().map_or(0, Vec::len) + len;
        if total > max {
            return Err(Error::TooLarge("a record"));
        }
        match kind {
            1 => {
                pending = None;
                out.push(payload.to_vec());
            }
            2 => pending = Some(payload.to_vec()),
            3 => match &mut pending {
                Some(p) => p.extend_from_slice(payload),
                None => return damaged("the middle of a record without its start"),
            },
            4 => match pending.take() {
                Some(mut p) => {
                    p.extend_from_slice(payload);
                    out.push(p);
                }
                None => return damaged("the end of a record without its start"),
            },
            _ => return damaged("a record of no kind"),
        }
    }
    Ok(out)
}

/// The contents of the block `handle` points at in a table, checked and
/// decompressed.
fn block(table: &[u8], (offset, size): (u64, u64), max: usize) -> Result<Vec<u8>> {
    let start = usize::try_from(offset).map_err(|_| Error::Damaged("a block's place"))?;
    let size = usize::try_from(size).map_err(|_| Error::Damaged("a block's size"))?;
    let end = start
        .checked_add(size)
        .and_then(|e| e.checked_add(5))
        .filter(|&e| e <= table.len())
        .ok_or(Error::Damaged("a block beyond its table"))?;
    let raw = &table[start..end];
    let (contents, trailer) = raw.split_at(size);
    let crc = u32::from_le_bytes([trailer[1], trailer[2], trailer[3], trailer[4]]);
    if unmask(crc) != crc32c(crc32c(0, contents), &trailer[..1]) {
        return damaged("a block whose checksum is wrong");
    }
    match trailer[0] {
        0 => {
            if size > max {
                return Err(Error::TooLarge("a block"));
            }
            Ok(contents.to_vec())
        }
        1 => snappy(contents, max),
        _ => damaged("a block compressed in a way not known here"),
    }
}

/// The entries of a block: keys stored as what they share with the one
/// before and what follows, then the restart points, which are not needed
/// to read it from the start.
fn entries(block: &[u8], max: usize) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
    let Some(count_at) = block.len().checked_sub(4) else {
        return damaged("a block without its end");
    };
    let restarts = u32::from_le_bytes(block[count_at..].try_into().unwrap_or([0; 4]));
    let restarts_len = usize::try_from(restarts)
        .ok()
        .and_then(|n| n.checked_mul(4))
        .filter(|&n| n <= count_at)
        .ok_or(Error::Damaged("a block's restarts"))?;
    let mut r = Bytes(&block[..count_at - restarts_len]);
    let mut out: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let mut key: Vec<u8> = Vec::new();
    // Each entry's key is made whole from the one before it, so a block
    // of a few bytes an entry can name keys that grow by one byte each:
    // what they make whole is held to `max` as the block is.
    let mut made = 0usize;
    while !r.0.is_empty() {
        let shared = r.varint32()? as usize;
        let own = r.varint32()? as usize;
        let value_len = r.varint32()? as usize;
        if shared > key.len() {
            return damaged("a key that shares more than there was");
        }
        key.truncate(shared);
        key.extend_from_slice(r.take(own)?);
        let value = r.take(value_len)?.to_vec();
        made = made.saturating_add(key.len() + value.len());
        if made > max {
            return Err(Error::TooLarge("a block's entries"));
        }
        out.push((key.clone(), value));
    }
    Ok(out)
}

/// Snappy's raw format, as LevelDB compresses a block: the length it
/// unpacks to, then literals and copies of what came before. Never more
/// than `max` bytes, and exactly the length it said.
pub fn snappy(data: &[u8], max: usize) -> Result<Vec<u8>> {
    let mut r = Bytes(data);
    let len = usize::try_from(r.varint32()?).map_err(|_| Error::TooLarge("a block"))?;
    if len > max {
        return Err(Error::TooLarge("a block"));
    }
    let mut out = Vec::with_capacity(len);
    while !r.0.is_empty() {
        let tag = r.byte()?;
        let (copy_len, offset) = match tag & 3 {
            0 => {
                let mut n = usize::from(tag >> 2);
                if n >= 60 {
                    let bytes = r.take(n - 59)?;
                    n = bytes
                        .iter()
                        .rev()
                        .fold(0usize, |acc, &b| (acc << 8) | usize::from(b));
                }
                let n = n.checked_add(1).ok_or(Error::Damaged("a literal"))?;
                if out.len() + n > len {
                    return damaged("a block longer than it said");
                }
                out.extend_from_slice(r.take(n)?);
                continue;
            }
            1 => {
                let low = r.byte()?;
                (
                    4 + usize::from((tag >> 2) & 7),
                    (usize::from(tag >> 5) << 8) | usize::from(low),
                )
            }
            2 => {
                let b = r.take(2)?;
                (
                    1 + usize::from(tag >> 2),
                    usize::from(u16::from_le_bytes([b[0], b[1]])),
                )
            }
            _ => {
                let b = r.take(4)?;
                (
                    1 + usize::from(tag >> 2),
                    usize::try_from(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                        .map_err(|_| Error::Damaged("a copy"))?,
                )
            }
        };
        if offset == 0 || offset > out.len() {
            return damaged("a copy from before the start");
        }
        if out.len() + copy_len > len {
            return damaged("a block longer than it said");
        }
        let from = out.len() - offset;
        // A copy may overlap what it writes: byte by byte.
        for i in 0..copy_len {
            let b = out[from + i];
            out.push(b);
        }
    }
    if out.len() != len {
        return damaged("a block shorter than it said");
    }
    Ok(out)
}

/// What is left of a record, read from the front.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if n > self.0.len() {
            return damaged("something longer than what holds it");
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn u64(&mut self) -> Result<u64> {
        let b = self.take(8)?;
        Ok(u64::from_le_bytes(b.try_into().unwrap_or([0; 8])))
    }

    fn varint64(&mut self) -> Result<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let b = self.byte()?;
            value |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Ok(value);
            }
        }
        damaged("a number that does not end")
    }

    fn varint32(&mut self) -> Result<u32> {
        u32::try_from(self.varint64()?).map_err(|_| Error::Damaged("a number too large"))
    }

    fn prefixed(&mut self) -> Result<&'a [u8]> {
        let n = self.varint32()? as usize;
        self.take(n)
    }

    fn handle(&mut self) -> Result<(u64, u64)> {
        Ok((self.varint64()?, self.varint64()?))
    }
}

/// LevelDB keeps CRCs masked, so that a CRC of data holding CRCs is not
/// itself one.
fn unmask(masked: u32) -> u32 {
    let rot = masked.wrapping_sub(0xa282_ead8);
    rot.rotate_left(15)
}

/// CRC-32C (Castagnoli) of `data`, continued from `crc` (an earlier
/// result, or 0 to start).
fn crc32c(crc: u32, data: &[u8]) -> u32 {
    crc32c_update(!crc, data) ^ !0
}

fn crc32c_update(mut crc: u32, data: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0u32; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 != 0 {
                    (c >> 1) ^ 0x82f6_3b78
                } else {
                    c >> 1
                };
                k += 1;
            }
            table[i] = c;
            i += 1;
        }
        table
    };
    for &b in data {
        crc = TABLE[((crc ^ u32::from(b)) & 0xff) as usize] ^ (crc >> 8);
    }
    crc
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn mask(crc: u32) -> u32 {
        crc.rotate_right(15).wrapping_add(0xa282_ead8)
    }

    fn varint(mut n: u64, out: &mut Vec<u8>) {
        while n >= 0x80 {
            out.push(n as u8 | 0x80);
            n >>= 7;
        }
        out.push(n as u8);
    }

    /// A block as a table holds it: its contents, how they are packed
    /// (0: not, 1: Snappy) and its checksum.
    fn sealed(contents: &[u8], kind: u8) -> Vec<u8> {
        let mut out = contents.to_vec();
        out.push(kind);
        out.extend(mask(crc32c(crc32c(0, contents), &[kind])).to_le_bytes());
        out
    }

    /// The entries of a block, each key whole, with no restarts.
    fn block_of(entries: &[(&[u8], &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        for (k, v) in entries {
            varint(0, &mut out);
            varint(k.len() as u64, &mut out);
            varint(v.len() as u64, &mut out);
            out.extend_from_slice(k);
            out.extend_from_slice(v);
        }
        out.extend(0u32.to_le_bytes());
        out
    }

    /// A key of a table: the user's key, its sequence and kind (a value).
    fn table_key(key: &[u8], seq: u64) -> Vec<u8> {
        let mut out = key.to_vec();
        out.extend(((seq << 8) | 1).to_le_bytes());
        out
    }

    fn handle(offset: usize, size: usize) -> Vec<u8> {
        let mut out = Vec::new();
        varint(offset as u64, &mut out);
        varint(size as u64, &mut out);
        out
    }

    /// A table of `data` (blocks already sealed) and an index of
    /// `handles`.
    fn table(data: &[u8], handles: &[Vec<u8>]) -> Vec<u8> {
        let mut out = data.to_vec();
        let named: Vec<(Vec<u8>, &[u8])> = handles
            .iter()
            .enumerate()
            .map(|(i, h)| (format!("{i:08}").into_bytes(), h.as_slice()))
            .collect();
        let named: Vec<(&[u8], &[u8])> = named.iter().map(|(k, h)| (k.as_slice(), *h)).collect();
        let index = block_of(&named);
        let index_at = out.len();
        out.extend(sealed(&index, 0));
        let mut footer = handle(0, 0);
        footer.extend(handle(index_at, index.len()));
        footer.resize(40, 0);
        footer.extend(0xdb47_7524_8b80_fb57u64.to_le_bytes());
        out.extend(footer);
        out
    }

    /// A folder with `table` as its one table, `000005.ldb`.
    fn database(name: &str, table: &[u8]) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("schatter-leveldb-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut edit = Vec::new();
        varint(1, &mut edit);
        let comparator = b"leveldb.BytewiseComparator";
        varint(comparator.len() as u64, &mut edit);
        edit.extend_from_slice(comparator);
        varint(2, &mut edit);
        varint(6, &mut edit);
        varint(7, &mut edit);
        varint(0, &mut edit);
        varint(5, &mut edit);
        varint(table.len() as u64, &mut edit);
        varint(1, &mut edit);
        edit.push(b'a');
        varint(1, &mut edit);
        edit.push(b'z');
        let mut manifest = mask(crc32c(crc32c(0, &[1]), &edit)).to_le_bytes().to_vec();
        manifest.extend((edit.len() as u16).to_le_bytes());
        manifest.push(1);
        manifest.extend(&edit);
        std::fs::write(dir.join("MANIFEST-000001"), manifest).unwrap();
        std::fs::write(dir.join("CURRENT"), "MANIFEST-000001\n").unwrap();
        std::fs::write(dir.join("000005.ldb"), table).unwrap();
        dir
    }

    /// A folder with a database of one entry.
    pub(crate) fn database_of(name: &str, key: &[u8], value: &[u8]) -> std::path::PathBuf {
        let data = sealed(&block_of(&[(&table_key(key, 1), value)]), 0);
        database(name, &table(&data, &[handle(0, data.len() - 5)]))
    }

    /// Snappy for `head`, then `zeros` zeros: copies of 64 bytes, three
    /// bytes each.
    fn packed_zeros(head: &[u8], zeros: usize) -> Vec<u8> {
        let mut literal = head.to_vec();
        literal.push(0);
        let mut out = Vec::new();
        varint((head.len() + 1 + zeros) as u64, &mut out);
        assert!(literal.len() <= 60);
        out.push(((literal.len() - 1) << 2) as u8);
        out.extend(&literal);
        let mut left = zeros;
        while left > 0 {
            let n = left.min(64);
            out.extend([(((n - 1) << 2) | 2) as u8, 1, 0]);
            left -= n;
        }
        out
    }

    /// One entry whose value is `size` zeros, packed small.
    fn packed_entry(size: usize) -> Vec<u8> {
        let mut head = Vec::new();
        varint(0, &mut head);
        varint(9, &mut head);
        varint(size as u64, &mut head);
        head.extend(table_key(b"k", 1));
        // The value and the count of restarts: zeros all.
        sealed(&packed_zeros(&head, size + 4 - 1), 1)
    }

    #[test]
    fn a_table_read_as_it_was_written() {
        let dir = database_of("plain", b"k", b"v");
        let read = read(&dir, &[], Limits::default()).unwrap();
        assert_eq!(read.get(&b"k"[..]).map(Vec::as_slice), Some(&b"v"[..]));
        let packed = packed_entry(1000);
        let dir = database("packed", &table(&packed, &[handle(0, packed.len() - 5)]));
        let read = super::read(&dir, &[], Limits::default()).unwrap();
        assert_eq!(read.get(&b"k"[..]).map(Vec::len), Some(1000));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Each key of a block is made from the one before it: forty thousand
    /// entries of six bytes, each a byte longer than the last, were 800 MB
    /// of keys made from a block of 240 KB.
    #[test]
    fn keys_made_from_keys_are_held_to_the_block() {
        let mut block = Vec::new();
        for shared in 0..40_000 {
            varint(shared, &mut block);
            varint(1, &mut block);
            varint(0, &mut block);
            block.push(b'x');
        }
        block.extend(0u32.to_le_bytes());
        assert!(block.len() < 300_000);
        assert_eq!(
            entries(&block, 32 << 20).err(),
            Some(Error::TooLarge("a block's entries"))
        );
        let data = sealed(&block, 0);
        let dir = database("grown", &table(&data, &[handle(0, data.len() - 5)]));
        assert_eq!(
            read(&dir, &[], Limits::default()).err(),
            Some(Error::TooLarge("a block's entries"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An index that names one block of 200 KB, which unpacks to 4 MB,
    /// ten thousand times: 40 GB to unpack.
    #[test]
    fn a_block_is_not_unpacked_twice() {
        let packed = packed_entry(4 << 20);
        assert!(packed.len() < 256 << 10);
        let one = handle(0, packed.len() - 5);
        let dir = database("again", &table(&packed, &vec![one; 10_000]));
        let started = std::time::Instant::now();
        assert_eq!(
            read(&dir, &[], Limits::default()).err(),
            Some(Error::Damaged("a table whose blocks are out of order"))
        );
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What is kept is held to what may be read, also where Snappy made
    /// it from much less.
    #[test]
    fn what_is_kept_is_held_to_what_may_be_read() {
        let packed = packed_entry(3 << 20);
        let dir = database("kept", &table(&packed, &[handle(0, packed.len() - 5)]));
        let limits = Limits {
            total: 1 << 20,
            ..Limits::default()
        };
        assert_eq!(
            read(&dir, &[], limits).err(),
            Some(Error::TooLarge("what is kept"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn crc32c_is_castagnolis() {
        // RFC 3720, B.4.
        assert_eq!(crc32c(0, &[0u8; 32]), 0x8a91_36aa);
        assert_eq!(crc32c(0, &[0xffu8; 32]), 0x62a8_ab43);
        assert_eq!(
            crc32c(crc32c(0, b"1234"), b"56789"),
            crc32c(0, b"123456789")
        );
        assert_eq!(crc32c(0, b"123456789"), 0xe306_9283);
    }

    #[test]
    fn snappy_unpacks_and_refuses_what_lies() {
        // "abcd" as a literal, then a copy of 8 from 4 back: overlapping.
        let packed = [12, 0x0c, b'a', b'b', b'c', b'd', 0x11, 4];
        assert_eq!(snappy(&packed, 100).unwrap(), b"abcdabcdabcd");
        // Says more than the limit.
        assert!(snappy(&[0xff, 0xff, 0xff, 0x7f], 100).is_err());
        // A copy from before the start.
        assert!(snappy(&[4, 0x01, 9], 100).is_err());
        // Longer and shorter than said.
        assert!(snappy(&[1, 0x04, b'a', b'b'], 100).is_err());
        assert!(snappy(&[3, 0x00, b'a'], 100).is_err());
        // A literal that runs past the end.
        assert!(snappy(&[10, 0x24, b'a'], 100).is_err());
        // A number that never ends.
        assert!(snappy(&[0x80; 12], 100).is_err());
    }
}
