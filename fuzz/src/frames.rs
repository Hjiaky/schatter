//! Structure-aware client frames: the shape of every `ClientMsg` and
//! `Action`, filled with hostile values (huge strings, edge-case unicode,
//! i64::MIN, NaN and out-of-range numbers, deep nesting, duplicate and
//! unknown keys), and signed correctly unless the input says otherwise, so
//! that the fuzzer gets past the signature checks into the handlers.

use arbitrary::Arbitrary;
use base64::Engine as _;
use ed25519_dalek::{Signer, SigningKey};
use schatter_proto as p;

pub const FIXTURE_OFFER: &str = include_str!("../../server/tests/fixtures/chrome_offer.sdp");

/// What a frame is rendered against: who sends it and what exists.
pub struct Ctx<'a> {
    pub server_id: &'a str,
    pub key: &'a SigningKey,
    pub me: &'a str,
    /// Owner, member, and someone who is not a member.
    pub users: &'a [String],
    pub channels: &'a [String],
    /// The voice channels among `channels`.
    pub voice: &'a [String],
    pub msgs: &'a [String],
    /// The last SDP the server sent this connection, if any.
    pub server_sdp: Option<&'a str>,
}

const EDGE: &[&str] = &[
    "",
    " ",
    "\n",
    "\r\n",
    "\t",
    "\0",
    "\u{202E}",
    "a\u{200D}b",
    "\u{FEFF}",
    "\u{200B}",
    "\u{2028}",
    "\u{10FFFF}",
    "e\u{301}\u{301}\u{301}\u{301}",
    "😀",
    "👍🏽",
    "🏳️‍🌈",
    "1\u{FE0F}\u{20E3}",
    "\u{20E3}",
    "\u{FE0F}",
    "\u{200D}",
    "İ",
    "ﷺ",
    "../../etc/passwd",
    "/",
    "//",
    "/a/",
    "/a//b",
    "a/../b",
    "\\",
    "%00",
    "null",
    "{}",
    "[]",
    "admin",
    "owner",
    "mod",
    "member",
    "text",
    "voice",
    "dm",
    "all",
    "mentions",
    "none",
    "everyone",
    "nobody",
    "members",
    "view",
    "send",
    "screen-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
    "#ff0000",
    "#FFF",
    "#gggggg",
    "red",
    "server",
    "AAAAAAAAAAAAAAAA",
    "0000000000000000000000000000000000000000",
    "00000000000000000000000000000000000000000",
    "aaaaaaaaaaaaaaa",
];

#[derive(Arbitrary, Debug, Clone)]
pub enum Str {
    /// A valid value for the field it fills (first, so that the fuzzer's
    /// default when it runs out of bytes is a frame that gets far).
    Auto,
    Lit(String),
    /// `ch` repeated `n` times: up to 256 kB.
    Big {
        ch: char,
        n: u16,
    },
    /// A well-formed id (16 to 40 alphanumerics).
    Id(u8),
    Channel(u8),
    User(u8),
    Msg(u8),
    Hex64(u8),
    Edge(u8),
    Concat(Box<Str>, Box<Str>),
}

impl Str {
    pub fn render(&self, c: &Ctx) -> String {
        match self {
            Str::Auto => String::new(),
            Str::Lit(s) => s.clone(),
            Str::Big { ch, n } => ch.to_string().repeat(usize::from(*n)),
            Str::Id(b) => {
                let len = 16 + usize::from(*b % 25);
                format!("{:0>len$}", format!("id{b}"))
            }
            Str::Channel(i) => pick(c.channels, *i).unwrap_or_default(),
            Str::User(i) => pick(c.users, *i).unwrap_or_default(),
            Str::Msg(i) => pick(c.msgs, *i).unwrap_or_else(|| "msg0000000000000000".into()),
            Str::Hex64(b) => format!("{b:02x}").repeat(32),
            Str::Edge(i) => EDGE[usize::from(*i) % EDGE.len()].to_owned(),
            Str::Concat(a, b) => {
                let mut s = a.render(c);
                s.push_str(&b.render(c));
                s
            }
        }
    }
}

static FRESH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A valid value for field `k`: what an honest client would send.
pub fn auto_str(k: &str, c: &Ctx) -> String {
    let first = |l: &[String]| l.first().cloned().unwrap_or_default();
    match k {
        "channel" | "from" | "scope" => first(c.channels),
        "id" | "re" | "around" => {
            let n = FRESH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            format!("fz{n:016}")
        }
        "ids" => first(c.msgs),
        "user" | "to" | "at" | "subjects" | "view" => c
            .users
            .iter()
            .find(|u| u.as_str() != c.me)
            .cloned()
            .unwrap_or_default(),
        "emoji" => "👍".into(),
        "name" | "n" => "a b.png".into(),
        "sha256" | "h" | "file" | "t" => "ab".repeat(32),
        "content" | "text" | "reason" | "topic" => "hi".into(),
        "role" => "member".into(),
        "kind" => "text".into(),
        "color" => "#ff0000".into(),
        "allow" => "everyone".into(),
        "level" => "mentions".into(),
        "perm" => "view".into(),
        "invites_by" => "member".into(),
        "folder" | "dir" => "/a/".into(),
        "m" => "image/png".into(),
        "nonce" => "00".repeat(32),
        _ => "x".into(),
    }
}

/// A valid number for field `k`.
pub fn auto_num(k: &str) -> i64 {
    match k {
        "ts" => now_ms(),
        "until" => now_ms() + 3_600_000,
        "ttl" | "expires_in" => 60,
        "size" | "s" => 10,
        "limit" => 10,
        "w" | "ht" => 16,
        "purge" => 3_600_000,
        "at" | "file" | "position" => 0,
        _ => 1,
    }
}

fn pick(list: &[String], i: u8) -> Option<String> {
    if list.is_empty() {
        None
    } else {
        Some(list[usize::from(i) % list.len()].clone())
    }
}

/// A number as JSON text, or something in its place.
#[derive(Arbitrary, Debug, Clone, Copy)]
pub enum Num {
    /// A valid value for the field (see `Str::Auto`).
    Auto,
    Small(i8),
    Any(i64),
    Min,
    Max,
    Zero,
    NegOne,
    /// The server's clock, give or take.
    Now(i32),
    U32Max,
    U64Max,
    /// u64::MAX + 1.
    Over,
    Float(f64),
    Huge,
    NaN,
    Text,
    Null,
}

impl Num {
    /// The integer a well-behaved client would have signed.
    pub fn signed(self) -> i64 {
        match self {
            Num::Small(n) => n.into(),
            Num::Any(n) => n,
            Num::Min => i64::MIN,
            Num::Max => i64::MAX,
            Num::NegOne => -1,
            Num::Now(d) => now_ms().saturating_add(i64::from(d) * 1000),
            Num::U32Max => u32::MAX.into(),
            _ => 0,
        }
    }

    pub fn json(self) -> String {
        match self {
            Num::Auto
            | Num::Small(_)
            | Num::Any(_)
            | Num::Min
            | Num::Max
            | Num::NegOne
            | Num::Now(_) => self.signed().to_string(),
            Num::Zero => "0".into(),
            Num::U32Max => u32::MAX.to_string(),
            Num::U64Max => u64::MAX.to_string(),
            Num::Over => "18446744073709551616".into(),
            Num::Float(f) if f.is_finite() => format!("{f:?}"),
            Num::Float(_) => "1e309".into(),
            Num::Huge => "1e400".into(),
            Num::NaN => "NaN".into(),
            Num::Text => "\"1\"".into(),
            Num::Null => "null".into(),
        }
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Any JSON value, for fields of the wrong type and for nesting.
#[derive(Arbitrary, Debug, Clone)]
pub enum Any {
    Null,
    Bool(bool),
    Num(Num),
    Str(Str),
    /// `[[[[...]]]]`, `n` deep.
    Deep(u16),
    /// `{"a":{"a":...}}`, `n` deep.
    DeepObj(u16),
    Arr(Vec<Any>),
    Obj(Vec<(Str, Any)>),
}

impl Any {
    pub fn json(&self, c: &Ctx) -> String {
        match self {
            Any::Null => "null".into(),
            Any::Bool(b) => b.to_string(),
            Any::Num(n) => n.json(),
            Any::Str(s) => js(&s.render(c)),
            Any::Deep(n) => {
                let n = usize::from(*n);
                format!("{}{}", "[".repeat(n), "]".repeat(n))
            }
            Any::DeepObj(n) => {
                let n = usize::from(*n);
                format!("{}1{}", "{\"a\":".repeat(n), "}".repeat(n))
            }
            Any::Arr(v) => format!(
                "[{}]",
                v.iter().map(|a| a.json(c)).collect::<Vec<_>>().join(",")
            ),
            Any::Obj(v) => format!(
                "{{{}}}",
                v.iter()
                    .map(|(k, a)| format!("{}:{}", js(&k.render(c)), a.json(c)))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
        }
    }
}

/// A field's value: usually of the right type, sometimes not.
#[derive(Arbitrary, Debug, Clone)]
pub enum V<T> {
    Ok(T),
    Wrong(Any),
    Missing,
}

pub fn js(s: &str) -> String {
    serde_json::to_string(s).unwrap()
}

/// JSON object text, built by hand so that keys may repeat.
pub struct Obj {
    fields: Vec<(String, Option<String>)>,
}

impl Obj {
    pub fn new(t: &str) -> Self {
        Obj {
            fields: vec![("t".into(), Some(js(t)))],
        }
    }
    pub fn act(k: &str) -> Self {
        Obj {
            fields: vec![("k".into(), Some(js(k)))],
        }
    }
    pub fn raw(&mut self, k: &str, v: String) -> &mut Self {
        self.fields.push((k.into(), Some(v)));
        self
    }
    pub fn s(&mut self, k: &str, v: &V<Str>, c: &Ctx) -> String {
        match v {
            V::Ok(s) => {
                let s = match s {
                    Str::Auto => auto_str(k, c),
                    s => s.render(c),
                };
                self.fields.push((k.into(), Some(js(&s))));
                s
            }
            V::Wrong(a) => {
                self.fields.push((k.into(), Some(a.json(c))));
                String::new()
            }
            V::Missing => String::new(),
        }
    }
    /// An id that names something already sent (a message, a transfer)
    /// when the fuzzer leaves it to `Auto`.
    pub fn r(&mut self, k: &str, v: &V<Str>, c: &Ctx) -> String {
        match v {
            V::Ok(Str::Auto) => {
                let id = c.msgs.last().cloned().unwrap_or_default();
                self.fields.push((k.into(), Some(js(&id))));
                id
            }
            v => self.s(k, v, c),
        }
    }
    pub fn n(&mut self, k: &str, v: &V<Num>, c: &Ctx) -> i64 {
        match v {
            V::Ok(Num::Auto) => {
                let n = auto_num(k);
                self.fields.push((k.into(), Some(n.to_string())));
                n
            }
            V::Ok(n) => {
                self.fields.push((k.into(), Some(n.json())));
                n.signed()
            }
            V::Wrong(a) => {
                self.fields.push((k.into(), Some(a.json(c))));
                0
            }
            V::Missing => 0,
        }
    }
    pub fn b(&mut self, k: &str, v: &V<bool>, c: &Ctx) -> bool {
        match v {
            V::Ok(b) => {
                self.fields.push((k.into(), Some(b.to_string())));
                *b
            }
            V::Wrong(a) => {
                self.fields.push((k.into(), Some(a.json(c))));
                false
            }
            V::Missing => false,
        }
    }
    pub fn list(&mut self, k: &str, v: &V<Vec<Str>>, c: &Ctx) {
        match v {
            V::Ok(l) => {
                let items: Vec<String> = l
                    .iter()
                    .map(|s| match s {
                        Str::Auto => js(&auto_str(k, c)),
                        s => js(&s.render(c)),
                    })
                    .collect();
                self.fields
                    .push((k.into(), Some(format!("[{}]", items.join(",")))));
            }
            V::Wrong(a) => self.fields.push((k.into(), Some(a.json(c)))),
            V::Missing => {}
        }
    }
    pub fn tweak(&mut self, t: &Option<Tweak>, c: &Ctx) {
        let Some(t) = t else { return };
        match t {
            Tweak::Extra(k, v) => self.fields.push((k.render(c), Some(v.json(c)))),
            Tweak::Dup(i, v) => {
                if !self.fields.is_empty() {
                    let k = self.fields[usize::from(*i) % self.fields.len()].0.clone();
                    self.fields.push((k, Some(v.json(c))));
                }
            }
            Tweak::DupT(t) => self.fields.push(("t".into(), Some(js(&t.render(c))))),
            Tweak::Drop(i) => {
                if !self.fields.is_empty() {
                    let at = usize::from(*i) % self.fields.len();
                    self.fields[at].1 = None;
                }
            }
            Tweak::Wrap => {
                let inner = self.text();
                self.fields = vec![("t".into(), Some(format!("[{inner}]")))];
            }
        }
    }
    pub fn text(&self) -> String {
        let parts: Vec<String> = self
            .fields
            .iter()
            .filter_map(|(k, v)| v.as_ref().map(|v| format!("{}:{v}", js(k))))
            .collect();
        format!("{{{}}}", parts.join(","))
    }
}

/// Something done to a frame after it was put together.
#[derive(Arbitrary, Debug, Clone)]
pub enum Tweak {
    Extra(Str, Any),
    Dup(u8, Any),
    DupT(Str),
    Drop(u8),
    Wrap,
}

/// How a signature is made.
#[derive(Arbitrary, Debug, Clone)]
pub enum Sig {
    Good,
    Bad(Str),
    /// Over a different `ts` than the frame carries.
    OtherTs,
}

impl Sig {
    fn make(&self, c: &Ctx, payload: impl Fn(i64) -> String, ts: i64) -> String {
        match self {
            Sig::Good => hex::encode(c.key.sign(payload(ts).as_bytes()).to_bytes()),
            Sig::OtherTs => hex::encode(
                c.key
                    .sign(payload(ts.wrapping_add(1)).as_bytes())
                    .to_bytes(),
            ),
            Sig::Bad(s) => s.render(c),
        }
    }
}

/// A message's `meta`.
#[derive(Arbitrary, Debug, Clone)]
pub enum Meta {
    Raw(Str),
    Obj {
        re: Option<V<Str>>,
        at: Option<V<Vec<Str>>>,
        all: Option<Any>,
        here: Option<Any>,
        files: Option<Vec<MetaFile>>,
        dir: Option<V<Str>>,
        ui: Option<Ui>,
        extra: Option<(Str, Any)>,
    },
}

/// A panel (`meta.ui`): one of a few written out (the last has an id
/// twice, which the server refuses), one with a key put in at its top, or
/// any value at all.
#[derive(Arbitrary, Debug, Clone)]
pub enum Ui {
    Valid(u8),
    Spoiled(u8, Str, Any),
    Raw(Any),
}

const PANELS: [&str; 4] = [
    r#"{"v":1,"blocks":[{"k":"status","state":"busy","text":"Building"}]}"#,
    r#"{"v":1,"blocks":[{"k":"status","state":"busy","text":"Playing"},{"k":"progress","at":30,"of":200,"since":1700000000000}]}"#,
    r#"{"v":1,"blocks":[{"k":"fields","rows":[["Branch","main"]]},{"k":"buttons","items":[{"id":"stop","label":"Stop","tone":"danger"}]},{"k":"choice","id":"t","label":"T","options":[{"id":"a","label":"A"},{"id":"b","label":"B"}]}]}"#,
    r#"{"v":1,"blocks":[{"k":"buttons","items":[{"id":"a","label":"A"}]},{"k":"buttons","items":[{"id":"a","label":"A"}]}]}"#,
];

impl Ui {
    fn render(&self, c: &Ctx) -> String {
        let panel = |n: &u8| PANELS[usize::from(*n) % PANELS.len()];
        match self {
            Ui::Valid(n) => panel(n).to_owned(),
            Ui::Spoiled(n, k, v) => panel(n).replacen(
                r#""v":1"#,
                &format!(r#""v":1,{}:{}"#, js(&k.render(c)), v.json(c)),
                1,
            ),
            Ui::Raw(v) => v.json(c),
        }
    }
}

#[derive(Arbitrary, Debug, Clone)]
pub struct MetaFile {
    h: V<Str>,
    n: V<Str>,
    s: V<Num>,
    t: Option<V<Str>>,
    m: V<Str>,
    w: Option<V<Num>>,
    ht: Option<V<Num>>,
    sp: Option<Any>,
    extra: Option<(Str, Any)>,
}

impl Meta {
    pub fn render(&self, c: &Ctx) -> String {
        match self {
            Meta::Raw(s) => s.render(c),
            Meta::Obj {
                re,
                at,
                all,
                here,
                files,
                dir,
                ui,
                extra,
            } => {
                let mut o = Obj { fields: Vec::new() };
                if let Some(re) = re {
                    o.s("re", re, c);
                }
                if let Some(at) = at {
                    o.list("at", at, c);
                }
                if let Some(a) = all {
                    o.raw("all", a.json(c));
                }
                if let Some(a) = here {
                    o.raw("here", a.json(c));
                }
                if let Some(files) = files {
                    let list: Vec<String> = files.iter().map(|f| f.render(c)).collect();
                    o.raw("files", format!("[{}]", list.join(",")));
                }
                if let Some(d) = dir {
                    o.s("dir", d, c);
                }
                if let Some(ui) = ui {
                    o.raw("ui", ui.render(c));
                }
                if let Some((k, v)) = extra {
                    o.raw(&k.render(c), v.json(c));
                }
                o.text()
            }
        }
    }
}

impl MetaFile {
    fn render(&self, c: &Ctx) -> String {
        let mut o = Obj { fields: Vec::new() };
        o.s("h", &self.h, c);
        o.s("n", &self.n, c);
        o.n("s", &self.s, c);
        if let Some(t) = &self.t {
            o.s("t", t, c);
        }
        o.s("m", &self.m, c);
        if let Some(w) = &self.w {
            o.n("w", w, c);
        }
        if let Some(h) = &self.ht {
            o.n("ht", h, c);
        }
        if let Some(sp) = &self.sp {
            o.raw("sp", sp.json(c));
        }
        if let Some((k, v)) = &self.extra {
            o.raw(&k.render(c), v.json(c));
        }
        o.text()
    }
}

/// Bytes sent as base64: pictures and sounds with real headers and hostile
/// sizes, or anything.
#[derive(Arbitrary, Debug, Clone)]
pub enum B64 {
    Bytes(Vec<u8>),
    Png {
        w: u32,
        h: u32,
        tail: Vec<u8>,
    },
    Gif {
        w: u16,
        h: u16,
        tail: Vec<u8>,
    },
    Jpeg {
        segs: Vec<(u8, u16)>,
        w: u16,
        h: u16,
    },
    Sound {
        kind: u8,
        tail: Vec<u8>,
    },
    /// Not base64, or base64 of another spelling.
    Raw(Str),
    /// Valid base64 of `n` zero bytes (up to 64 kB times 4).
    Big {
        n: u16,
        mul: u8,
    },
}

impl B64 {
    pub fn render(&self, c: &Ctx) -> String {
        let enc = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
        match self {
            B64::Bytes(b) => enc(b),
            B64::Png { w, h, tail } => {
                let mut d = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
                d.extend(w.to_be_bytes());
                d.extend(h.to_be_bytes());
                d.extend(tail);
                enc(&d)
            }
            B64::Gif { w, h, tail } => {
                let mut d = b"GIF89a".to_vec();
                d.extend(w.to_le_bytes());
                d.extend(h.to_le_bytes());
                d.extend(tail);
                enc(&d)
            }
            B64::Jpeg { segs, w, h } => {
                let mut d = vec![0xff, 0xd8];
                for (m, len) in segs.iter().take(64) {
                    d.extend([0xff, *m]);
                    d.extend(len.to_be_bytes());
                    d.extend(std::iter::repeat_n(0u8, usize::from(*len).min(512)));
                }
                d.extend([0xff, 0xc0, 0, 17, 8]);
                d.extend(h.to_be_bytes());
                d.extend(w.to_be_bytes());
                enc(&d)
            }
            B64::Sound { kind, tail } => {
                let head: &[u8] = match kind % 6 {
                    0 => b"OggS",
                    1 => b"RIFF\0\0\0\0WAVE",
                    2 => b"fLaC",
                    3 => &[0x1a, 0x45, 0xdf, 0xa3],
                    4 => b"\0\0\0\x20ftypM4A ",
                    _ => b"ID3",
                };
                let mut d = head.to_vec();
                d.extend(tail);
                enc(&d)
            }
            B64::Raw(s) => s.render(c),
            B64::Big { n, mul } => {
                let len = usize::from(*n) * usize::from(*mul % 5 + 1);
                enc(&vec![0u8; len])
            }
        }
    }
}

/// A line edit on an SDP text.
#[derive(Arbitrary, Debug, Clone)]
pub struct SdpEdit {
    pub line: u16,
    pub op: SdpOp,
}

#[derive(Arbitrary, Debug, Clone)]
pub enum SdpOp {
    Delete,
    Dup(u8),
    Replace(String),
    Insert(String),
    /// Keep only this many bytes of the line (at a char boundary).
    Cut(u8),
    /// Replace one space- or colon-separated token.
    Token(u8, String),
    /// A number in the line swapped for an extreme one.
    Number(u8),
}

pub fn edit_sdp(base: &str, edits: &[SdpEdit]) -> String {
    let mut lines: Vec<String> = base.lines().map(str::to_owned).collect();
    for e in edits.iter().take(32) {
        if lines.is_empty() {
            lines.push(String::new());
        }
        let at = usize::from(e.line) % lines.len();
        match &e.op {
            SdpOp::Delete => {
                lines.remove(at);
            }
            SdpOp::Dup(n) => {
                let l = lines[at].clone();
                for _ in 0..(n % 50) {
                    lines.insert(at, l.clone());
                }
            }
            SdpOp::Replace(s) => lines[at] = s.clone(),
            SdpOp::Insert(s) => lines.insert(at, s.clone()),
            SdpOp::Cut(n) => {
                let l = &mut lines[at];
                let mut cut = usize::from(*n).min(l.len());
                while !l.is_char_boundary(cut) {
                    cut -= 1;
                }
                l.truncate(cut);
            }
            SdpOp::Token(i, s) => {
                let parts: Vec<&str> = lines[at].split([' ', ':', '/', '=']).collect();
                if !parts.is_empty() {
                    let t = parts[usize::from(*i) % parts.len()].to_owned();
                    if !t.is_empty() {
                        lines[at] = lines[at].replacen(&t, s, 1);
                    }
                }
            }
            SdpOp::Number(i) => {
                const N: &[&str] = &[
                    "0",
                    "-1",
                    "4294967295",
                    "4294967296",
                    "18446744073709551615",
                    "18446744073709551616",
                    "65535",
                    "65536",
                    "127",
                    "128",
                    "255",
                    "256",
                    "-9223372036854775808",
                    "99999999999999999999999",
                ];
                let l = &lines[at];
                if let Some(start) = l.find(|c: char| c.is_ascii_digit()) {
                    let end = l[start..]
                        .find(|c: char| !c.is_ascii_digit())
                        .map_or(l.len(), |e| start + e);
                    let n = N[usize::from(*i) % N.len()];
                    lines[at] = format!("{}{n}{}", &l[..start], &l[end..]);
                }
            }
        }
    }
    let mut s = lines.join("\r\n");
    s.push_str("\r\n");
    s
}

#[derive(Arbitrary, Debug, Clone)]
pub enum Sdp {
    Fixture,
    Edited(Vec<SdpEdit>),
    /// The last SDP the server sent this connection, edited: an answer to
    /// a real offer.
    Echo(Vec<SdpEdit>),
    Raw(Str),
}

impl Sdp {
    fn render(&self, c: &Ctx) -> String {
        match self {
            Sdp::Fixture => FIXTURE_OFFER.to_owned(),
            Sdp::Edited(e) => edit_sdp(FIXTURE_OFFER, e),
            Sdp::Echo(e) => {
                let base = c.server_sdp.unwrap_or(FIXTURE_OFFER);
                // An answer to the server's offer: the roles turned round.
                let base = base
                    .replace("a=setup:actpass", "a=setup:active")
                    .replace("a=sendonly", "a=recvonly");
                edit_sdp(&base, e)
            }
            Sdp::Raw(s) => s.render(c),
        }
    }
}

/// An action, signed into an `act` frame.
#[derive(Arbitrary, Debug, Clone)]
pub enum Act {
    Leave,
    Role(V<Str>, V<Str>),
    Timeout(V<Str>, V<Num>, Option<V<Str>>),
    Kick(V<Str>, Option<V<Str>>),
    Ban {
        user: V<Str>,
        until: Option<V<Num>>,
        reason: Option<V<Str>>,
        purge: Option<V<Num>>,
        block_addr: Option<V<bool>>,
    },
    Unban(V<Str>),
    VoiceMute(V<Str>, V<bool>),
    VoiceKick(V<Str>),
    InviteRevoke(V<Str>),
    InviteCreate(Option<V<Num>>, Option<V<Num>>),
    ChannelCreate(V<Str>, V<Str>, Option<V<Vec<Str>>>),
    ChannelDelete(V<Str>),
    FileMove(V<Str>, V<Str>, V<Str>, V<Str>),
    FileDelete(V<Str>, V<Str>),
    ChannelUpdate(V<Str>, Option<V<Str>>, Option<V<Str>>, Option<V<Num>>),
    AclSet(V<Str>, V<Str>, Option<V<Vec<Str>>>),
    GroupCreate(V<Str>, Option<V<Str>>),
    GroupUpdate(V<Str>, Option<V<Str>>, Option<V<Str>>),
    GroupDelete(V<Str>),
    GroupMember(V<Str>, V<Str>, V<bool>),
    ServerUpdate(Option<V<Str>>, Option<V<Str>>),
    Tables(V<bool>),
    Cases(Option<V<bool>>, Option<V<Str>>),
    CaseGift(V<Str>, V<Num>),
    Keep(V<Str>, V<Str>, V<bool>),
    Unknown(Str),
    Raw(Str),
}

impl Act {
    fn render(&self, c: &Ctx, tweak: &Option<Tweak>) -> String {
        use Act::*;
        let (k, f): (&str, Box<dyn Fn(&mut Obj)>) = match self {
            Leave => ("leave", Box::new(|_| {})),
            Role(u, r) => (
                "role",
                Box::new(move |o| {
                    o.s("user", u, c);
                    o.s("role", r, c);
                }),
            ),
            Timeout(u, until, reason) => (
                "timeout",
                Box::new(move |o| {
                    o.s("user", u, c);
                    o.n("until", until, c);
                    if let Some(r) = reason {
                        o.s("reason", r, c);
                    }
                }),
            ),
            Kick(u, reason) => (
                "kick",
                Box::new(move |o| {
                    o.s("user", u, c);
                    if let Some(r) = reason {
                        o.s("reason", r, c);
                    }
                }),
            ),
            Ban {
                user,
                until,
                reason,
                purge,
                block_addr,
            } => (
                "ban",
                Box::new(move |o| {
                    o.s("user", user, c);
                    if let Some(v) = until {
                        o.n("until", v, c);
                    }
                    if let Some(v) = reason {
                        o.s("reason", v, c);
                    }
                    if let Some(v) = purge {
                        o.n("purge", v, c);
                    }
                    if let Some(v) = block_addr {
                        o.b("block_addr", v, c);
                    }
                }),
            ),
            Unban(u) => ("unban", Box::new(move |o| drop(o.s("user", u, c)))),
            VoiceMute(u, on) => (
                "voice_mute",
                Box::new(move |o| {
                    o.s("user", u, c);
                    o.b("on", on, c);
                }),
            ),
            VoiceKick(u) => ("voice_kick", Box::new(move |o| drop(o.s("user", u, c)))),
            InviteRevoke(code) => (
                "invite_revoke",
                Box::new(move |o| drop(o.s("code", code, c))),
            ),
            InviteCreate(m, e) => (
                "invite_create",
                Box::new(move |o| {
                    if let Some(v) = m {
                        o.n("max_uses", v, c);
                    }
                    if let Some(v) = e {
                        o.n("expires_in", v, c);
                    }
                }),
            ),
            ChannelCreate(name, kind, view) => (
                "channel_create",
                Box::new(move |o| {
                    o.s("name", name, c);
                    o.s("kind", kind, c);
                    if let Some(v) = view {
                        o.list("view", v, c);
                    }
                }),
            ),
            ChannelDelete(id) => ("channel_delete", Box::new(move |o| drop(o.s("id", id, c)))),
            FileMove(file, from, folder, name) => (
                "file_move",
                Box::new(move |o| {
                    o.s("file", file, c);
                    o.s("from", from, c);
                    o.s("folder", folder, c);
                    o.s("name", name, c);
                }),
            ),
            FileDelete(file, name) => (
                "file_delete",
                Box::new(move |o| {
                    o.s("file", file, c);
                    o.s("name", name, c);
                }),
            ),
            ChannelUpdate(id, name, topic, position) => (
                "channel_update",
                Box::new(move |o| {
                    o.s("id", id, c);
                    if let Some(v) = name {
                        o.s("name", v, c);
                    }
                    if let Some(v) = topic {
                        o.s("topic", v, c);
                    }
                    if let Some(v) = position {
                        o.n("position", v, c);
                    }
                }),
            ),
            AclSet(ch, perm, subjects) => (
                "acl_set",
                Box::new(move |o| {
                    o.s("channel", ch, c);
                    o.s("perm", perm, c);
                    match subjects {
                        Some(v) => o.list("subjects", v, c),
                        None => drop(o.raw("subjects", "null".into())),
                    }
                }),
            ),
            GroupCreate(name, color) => (
                "group_create",
                Box::new(move |o| {
                    o.s("name", name, c);
                    if let Some(v) = color {
                        o.s("color", v, c);
                    }
                }),
            ),
            GroupUpdate(id, name, color) => (
                "group_update",
                Box::new(move |o| {
                    o.s("id", id, c);
                    if let Some(v) = name {
                        o.s("name", v, c);
                    }
                    if let Some(v) = color {
                        o.s("color", v, c);
                    }
                }),
            ),
            GroupDelete(id) => ("group_delete", Box::new(move |o| drop(o.s("id", id, c)))),
            GroupMember(g, u, on) => (
                "group_member",
                Box::new(move |o| {
                    o.s("group", g, c);
                    o.s("user", u, c);
                    o.b("on", on, c);
                }),
            ),
            ServerUpdate(name, by) => (
                "server_update",
                Box::new(move |o| {
                    if let Some(v) = name {
                        o.s("name", v, c);
                    }
                    if let Some(v) = by {
                        o.s("invites_by", v, c);
                    }
                }),
            ),
            Tables(on) => (
                "tables",
                Box::new(move |o| {
                    o.b("on", on, c);
                }),
            ),
            Cases(on, group) => (
                "cases",
                Box::new(move |o| {
                    if let Some(v) = on {
                        o.b("on", v, c);
                    }
                    if let Some(v) = group {
                        o.s("group", v, c);
                    }
                }),
            ),
            CaseGift(u, n) => (
                "case_gift",
                Box::new(move |o| {
                    o.s("user", u, c);
                    o.n("n", n, c);
                }),
            ),
            Keep(ch, msg, on) => (
                "keep",
                Box::new(move |o| {
                    o.s("channel", ch, c);
                    o.s("msg", msg, c);
                    o.b("on", on, c);
                }),
            ),
            Unknown(k) => {
                let k = k.render(c);
                let mut o = Obj::act(&k);
                o.tweak(tweak, c);
                return o.text();
            }
            Raw(s) => return s.render(c),
        };
        let mut o = Obj::act(k);
        f(&mut o);
        o.tweak(tweak, c);
        o.text()
    }
}

/// One client frame.
#[derive(Arbitrary, Debug, Clone)]
pub enum Frame {
    Send {
        channel: V<Str>,
        id: V<Str>,
        ts: V<Num>,
        content: V<Str>,
        meta: Option<Meta>,
        sig: Sig,
    },
    Edit {
        channel: V<Str>,
        id: V<Str>,
        ts: V<Num>,
        content: V<Str>,
        meta: Option<Meta>,
        sig: Sig,
    },
    Delete {
        channel: V<Str>,
        id: V<Str>,
        ts: V<Num>,
        sig: Sig,
    },
    React {
        channel: V<Str>,
        id: V<Str>,
        emoji: V<Str>,
        on: V<bool>,
        ts: V<Num>,
        sig: Sig,
    },
    Poke {
        to: V<Str>,
        id: V<Str>,
        ts: V<Num>,
        text: V<Str>,
        sig: Sig,
    },
    Press {
        channel: V<Str>,
        msg: V<Str>,
        button: V<Str>,
        id: V<Str>,
        ts: V<Num>,
        sig: Sig,
    },
    /// A bot's list of commands (feature `commands`).
    CommandsSet {
        ts: V<Num>,
        commands: V<Str>,
        sig: Sig,
    },
    BotCommands(V<Str>),
    Eph {
        channel: V<Str>,
        id: V<Str>,
        ts: V<Num>,
        ttl: V<Num>,
        content: V<Str>,
        meta: Option<Meta>,
        sig: Sig,
    },
    EphPiece(V<Str>, V<Num>, V<Num>, B64),
    EphCancel(V<Str>),
    Act {
        id: V<Str>,
        ts: V<Num>,
        act: Act,
        act_tweak: Option<Tweak>,
        sig: Sig,
    },
    InviteList,
    BansGet,
    AuditGet(Option<V<Num>>, Option<V<Num>>),
    MemberInfo(V<Str>),
    PresenceGet(V<Str>),
    Active,
    SetAvatar(Option<B64>),
    SetCard(Option<B64>),
    SetIcon(Option<B64>),
    CaseOpen,
    CaseWear(Option<V<Str>>),
    CaseDrop(V<Str>),
    SoundAdd(V<Str>, Option<V<Str>>, V<Str>, B64),
    SoundUpdate(V<Str>, V<Str>, Option<V<Str>>, V<Str>),
    SoundDelete(V<Str>),
    SoundSlots(V<Num>, V<Num>, V<Num>),
    MembersGet(V<Vec<Str>>),
    History {
        channel: V<Str>,
        before: Option<V<Num>>,
        after: Option<V<Num>>,
        around: Option<V<Str>>,
        limit: Option<V<Num>>,
    },
    MessagesGet(V<Str>, V<Vec<Str>>),
    KeptGet(V<Str>),
    DmOpen(V<Str>),
    Block(V<Str>, V<bool>),
    DmPolicy(V<Str>),
    DmArchive(V<Str>, V<bool>, Option<V<Num>>),
    AclGet(V<Str>),
    Read(V<Str>, V<Num>),
    NotifySet(V<Str>, Option<V<Str>>),
    FileBegin(V<Str>, V<Str>, V<Num>, V<Str>),
    FileCancel(V<Str>),
    FilesList(V<Str>),
    ReactionsGet(V<Str>),
    SetName(V<Str>),
    /// The frames from before `act`, which are refused.
    Legacy(u8),
    VoiceJoin(V<Str>, Sdp),
    VoiceSdp(Sdp),
    VoiceLeave,
    VoiceState(V<bool>, V<bool>),
    ScreenStart(Option<V<bool>>),
    ScreenStop,
    ScreenWatch(V<Str>, V<bool>),
    TableJoin(V<Str>, V<Str>),
    TableLeave(V<Str>),
    TableSend(V<Str>, B64),
    Unknown(Str),
    Raw(String),
    RawStr(Str),
    Hello(V<Str>),
    Auth(V<Str>, V<Str>, V<Str>, V<Str>, Option<V<Str>>),
}

impl Frame {
    pub fn render(&self, c: &Ctx, tweak: &Option<Tweak>) -> String {
        use Frame::*;
        let sid = c.server_id;
        let mut o;
        match self {
            Raw(s) => return s.clone(),
            RawStr(s) => return s.render(c),
            Hello(n) => {
                o = Obj::new("hello");
                o.s("nonce", n, c);
            }
            Auth(user, sig, name, host, invite) => {
                o = Obj::new("auth");
                o.s("user", user, c);
                o.s("sig", sig, c);
                o.s("name", name, c);
                o.s("host", host, c);
                if let Some(v) = invite {
                    o.s("invite", v, c);
                }
            }
            Send {
                channel,
                id,
                ts,
                content,
                meta,
                sig,
            } => {
                o = Obj::new("send");
                let ch = o.s("channel", channel, c);
                let id = o.s("id", id, c);
                let ts = o.n("ts", ts, c);
                let content = o.s("content", content, c);
                let meta = meta.as_ref().map(|m| m.render(c));
                if let Some(m) = &meta {
                    o.raw("meta", js(m));
                }
                let s = sig.make(
                    c,
                    |ts| match &meta {
                        Some(m) => p::message_payload_v2(sid, &ch, &id, ts, m, &content),
                        None => p::message_payload(sid, &ch, &id, ts, &content),
                    },
                    ts,
                );
                o.raw("sig", js(&s));
            }
            Edit {
                channel,
                id,
                ts,
                content,
                meta,
                sig,
            } => {
                o = Obj::new("edit");
                let ch = o.s("channel", channel, c);
                let id = o.r("id", id, c);
                let ts = o.n("ts", ts, c);
                let content = o.s("content", content, c);
                let meta = meta.as_ref().map(|m| m.render(c));
                if let Some(m) = &meta {
                    o.raw("meta", js(m));
                }
                let m = meta.unwrap_or_default();
                let s = sig.make(c, |ts| p::edit_payload(sid, &ch, &id, ts, &m, &content), ts);
                o.raw("sig", js(&s));
            }
            Delete {
                channel,
                id,
                ts,
                sig,
            } => {
                o = Obj::new("delete");
                let ch = o.s("channel", channel, c);
                let id = o.r("id", id, c);
                let ts = o.n("ts", ts, c);
                let s = sig.make(c, |ts| p::delete_payload(sid, &ch, &id, ts), ts);
                o.raw("sig", js(&s));
            }
            React {
                channel,
                id,
                emoji,
                on,
                ts,
                sig,
            } => {
                o = Obj::new("react");
                let ch = o.s("channel", channel, c);
                let id = o.r("id", id, c);
                let e = o.s("emoji", emoji, c);
                let on = o.b("on", on, c);
                let ts = o.n("ts", ts, c);
                let s = sig.make(c, |ts| p::react_payload(sid, &ch, &id, ts, on, &e), ts);
                o.raw("sig", js(&s));
            }
            Poke {
                to,
                id,
                ts,
                text,
                sig,
            } => {
                o = Obj::new("poke");
                let to = o.s("to", to, c);
                let id = o.s("id", id, c);
                let ts = o.n("ts", ts, c);
                let text = o.s("text", text, c);
                let s = sig.make(c, |ts| p::poke_payload(sid, &to, &id, ts, &text), ts);
                o.raw("sig", js(&s));
            }
            Press {
                channel,
                msg,
                button,
                id,
                ts,
                sig,
            } => {
                o = Obj::new("press");
                let ch = o.s("channel", channel, c);
                let msg = o.r("msg", msg, c);
                let button = o.s("button", button, c);
                let id = o.s("id", id, c);
                let ts = o.n("ts", ts, c);
                let s = sig.make(c, |ts| p::press_payload(sid, &ch, &msg, &button, &id, ts), ts);
                o.raw("sig", js(&s));
            }
            CommandsSet { ts, commands, sig } => {
                o = Obj::new("commands_set");
                let ts = o.n("ts", ts, c);
                let commands = o.s("commands", commands, c);
                let s = sig.make(c, |ts| p::commands_payload(sid, ts, &commands), ts);
                o.raw("sig", js(&s));
            }
            BotCommands(ch) => {
                o = Obj::new("bot_commands");
                o.s("channel", ch, c);
            }
            Eph {
                channel,
                id,
                ts,
                ttl,
                content,
                meta,
                sig,
            } => {
                o = Obj::new("eph");
                let ch = o.s("channel", channel, c);
                let id = o.s("id", id, c);
                let ts = o.n("ts", ts, c);
                let ttl = u32::try_from(o.n("ttl", ttl, c)).unwrap_or(0);
                let content = o.s("content", content, c);
                let meta = meta.as_ref().map(|m| m.render(c));
                if let Some(m) = &meta {
                    o.raw("meta", js(m));
                }
                let m = meta.unwrap_or_default();
                let s = sig.make(
                    c,
                    |ts| p::ephemeral_payload(sid, &ch, &id, ts, ttl, &m, &content),
                    ts,
                );
                o.raw("sig", js(&s));
            }
            EphPiece(id, file, at, data) => {
                o = Obj::new("eph_piece");
                o.r("id", id, c);
                o.n("file", file, c);
                o.n("at", at, c);
                o.raw("data", js(&data.render(c)));
            }
            EphCancel(id) => {
                o = Obj::new("eph_cancel");
                o.r("id", id, c);
            }
            Act {
                id,
                ts,
                act,
                act_tweak,
                sig,
            } => {
                o = Obj::new("act");
                let id = o.s("id", id, c);
                let ts = o.n("ts", ts, c);
                let act = act.render(c, act_tweak);
                o.raw("act", js(&act));
                let s = sig.make(c, |ts| p::act_payload(sid, &id, ts, &act), ts);
                o.raw("sig", js(&s));
            }
            InviteList => o = Obj::new("invite_list"),
            BansGet => o = Obj::new("bans_get"),
            AuditGet(before, limit) => {
                o = Obj::new("audit_get");
                if let Some(v) = before {
                    o.n("before", v, c);
                }
                if let Some(v) = limit {
                    o.n("limit", v, c);
                }
            }
            MemberInfo(u) => {
                o = Obj::new("member_info");
                o.s("user", u, c);
            }
            PresenceGet(u) => {
                o = Obj::new("presence_get");
                o.s("user", u, c);
            }
            Active => o = Obj::new("active"),
            SetAvatar(d) | SetCard(d) | SetIcon(d) => {
                o = Obj::new(match self {
                    SetAvatar(_) => "set_avatar",
                    SetCard(_) => "set_card",
                    _ => "set_icon",
                });
                match d {
                    Some(d) => o.raw("data", js(&d.render(c))),
                    None => o.raw("data", "null".into()),
                };
            }
            CaseOpen => o = Obj::new("case_open"),
            CaseWear(id) => {
                o = Obj::new("case_wear");
                if let Some(v) = id {
                    o.s("id", v, c);
                }
            }
            CaseDrop(id) => {
                o = Obj::new("case_drop");
                o.s("id", id, c);
            }
            SoundAdd(name, color, role, data) => {
                o = Obj::new("sound_add");
                o.s("name", name, c);
                if let Some(v) = color {
                    o.s("color", v, c);
                }
                o.s("role", role, c);
                o.raw("data", js(&data.render(c)));
            }
            SoundUpdate(id, name, color, role) => {
                o = Obj::new("sound_update");
                o.s("id", id, c);
                o.s("name", name, c);
                if let Some(v) = color {
                    o.s("color", v, c);
                }
                o.s("role", role, c);
            }
            SoundDelete(id) => {
                o = Obj::new("sound_delete");
                o.s("id", id, c);
            }
            SoundSlots(a, b, d) => {
                o = Obj::new("sound_slots");
                o.n("member", a, c);
                o.n("mod", b, c);
                o.n("admin", d, c);
            }
            MembersGet(ids) => {
                o = Obj::new("members_get");
                o.list("ids", ids, c);
            }
            History {
                channel,
                before,
                after,
                around,
                limit,
            } => {
                o = Obj::new("history");
                o.s("channel", channel, c);
                if let Some(v) = before {
                    o.n("before", v, c);
                }
                if let Some(v) = after {
                    o.n("after", v, c);
                }
                if let Some(v) = around {
                    o.s("around", v, c);
                }
                if let Some(v) = limit {
                    o.n("limit", v, c);
                }
            }
            MessagesGet(ch, ids) => {
                o = Obj::new("messages_get");
                o.s("channel", ch, c);
                o.list("ids", ids, c);
            }
            KeptGet(ch) => {
                o = Obj::new("kept_get");
                o.s("channel", ch, c);
            }
            DmOpen(u) => {
                o = Obj::new("dm_open");
                o.s("user", u, c);
            }
            Block(u, on) => {
                o = Obj::new("block");
                o.s("user", u, c);
                o.b("on", on, c);
            }
            DmPolicy(a) => {
                o = Obj::new("dm_policy");
                o.s("allow", a, c);
            }
            DmArchive(ch, on, seq) => {
                o = Obj::new("dm_archive");
                o.s("channel", ch, c);
                o.b("on", on, c);
                if let Some(v) = seq {
                    o.n("seq", v, c);
                }
            }
            AclGet(ch) => {
                o = Obj::new("acl_get");
                o.s("channel", ch, c);
            }
            Read(ch, seq) => {
                o = Obj::new("read");
                o.s("channel", ch, c);
                o.n("seq", seq, c);
            }
            NotifySet(scope, level) => {
                o = Obj::new("notify_set");
                o.s("scope", scope, c);
                if let Some(v) = level {
                    o.s("level", v, c);
                }
            }
            FileBegin(id, ch, size, sha) => {
                o = Obj::new("file_begin");
                o.s("id", id, c);
                o.s("channel", ch, c);
                o.n("size", size, c);
                o.s("sha256", sha, c);
            }
            FileCancel(id) => {
                o = Obj::new("file_cancel");
                o.s("id", id, c);
            }
            FilesList(ch) => {
                o = Obj::new("files_list");
                o.s("channel", ch, c);
            }
            ReactionsGet(id) => {
                o = Obj::new("reactions_get");
                o.r("id", id, c);
            }
            SetName(n) => {
                o = Obj::new("set_name");
                o.s("name", n, c);
            }
            Legacy(i) => {
                const L: &[&str] = &[
                    "channel_create",
                    "channel_delete",
                    "server_rename",
                    "invite_create",
                    "set_role",
                ];
                o = Obj::new(L[usize::from(*i) % L.len()]);
            }
            VoiceJoin(ch, sdp) => {
                o = Obj::new("voice_join");
                match ch {
                    V::Ok(Str::Auto) => {
                        let v = c.voice.first().cloned().unwrap_or_default();
                        o.raw("channel", js(&v));
                    }
                    ch => drop(o.s("channel", ch, c)),
                }
                o.raw("sdp", js(&sdp.render(c)));
            }
            VoiceSdp(sdp) => {
                o = Obj::new("voice_sdp");
                o.raw("sdp", js(&sdp.render(c)));
            }
            VoiceLeave => o = Obj::new("voice_leave"),
            VoiceState(m, d) => {
                o = Obj::new("voice_state");
                o.b("muted", m, c);
                o.b("deafened", d, c);
            }
            ScreenStart(a) => {
                o = Obj::new("screen_start");
                if let Some(v) = a {
                    o.b("audio", v, c);
                }
            }
            ScreenStop => o = Obj::new("screen_stop"),
            ScreenWatch(u, w) => {
                o = Obj::new("screen_watch");
                o.s("user", u, c);
                o.b("watch", w, c);
            }
            TableJoin(id, ch) => {
                o = Obj::new("table_join");
                o.s("id", id, c);
                o.s("channel", ch, c);
            }
            TableLeave(id) => {
                o = Obj::new("table_leave");
                o.s("id", id, c);
            }
            TableSend(id, data) => {
                o = Obj::new("table_send");
                o.s("id", id, c);
                o.raw("data", js(&data.render(c)));
            }
            Unknown(t) => {
                o = Obj::new(&t.render(c));
            }
        }
        o.tweak(tweak, c);
        o.text()
    }

    /// The message id this frame would create, to aim later frames at.
    pub fn created_id(&self, c: &Ctx) -> Option<String> {
        match self {
            Frame::Send { id: V::Ok(id), .. } | Frame::Eph { id: V::Ok(id), .. } => {
                Some(id.render(c))
            }
            _ => None,
        }
    }
}
