//! The operator's configuration: which model answers, what is read to
//! answer, and what one person and everyone together may ask for. Read
//! from a TOML file; every number has an end, and what lies outside it is
//! refused when the bot starts, not quietly moved. The model's key is
//! never in this file: it comes from a file of its own or from the
//! environment, and is never written anywhere.

use std::path::Path;
use std::time::Duration;

use serde::Deserialize;

use crate::http::Url;

/// Which kind of endpoint the model is behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// `POST {url}/chat/completions`, as OpenAI and most local model
    /// servers speak it (llama.cpp, Ollama, vLLM, LM Studio, …).
    Openai,
    /// `POST {url}/v1/messages`, the Anthropic Messages API.
    Anthropic,
}

/// The model's key. Its `Debug` says nothing of it.
#[derive(Clone, PartialEq, Eq)]
pub struct Key(String);

impl Key {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(…)")
    }
}

#[derive(Debug, Clone)]
pub struct Model {
    pub kind: Kind,
    pub url: Url,
    pub model: String,
    pub key: Option<Key>,
    pub max_tokens: u32,
    /// Anthropic only: `output_config.effort`, if the operator set it.
    pub effort: Option<String>,
    /// Anthropic only: the `anthropic-version` header.
    pub anthropic_version: String,
    pub connect: Duration,
    pub first_word: Duration,
    pub idle: Duration,
    pub total: Duration,
    /// Bytes of the model's stream read at most for one answer.
    pub max_stream_bytes: usize,
    /// Where answers are made, in words for the people who ask.
    pub place: String,
}

#[derive(Debug, Clone)]
pub struct Read {
    /// Messages read before the question, at most.
    pub messages: usize,
    /// Characters of their text read at most, the question's included.
    pub chars: usize,
    /// How far back, at most.
    pub hours: u32,
}

#[derive(Debug, Clone)]
pub struct Answer {
    pub max_chars: usize,
    pub edit_every: Duration,
    pub per_person_per_hour: usize,
    pub per_hour: usize,
    pub queue_per_place: usize,
    pub queue_total: usize,
    pub at_once: usize,
    pub daily_text_bytes: u64,
    pub utc_offset_minutes: i32,
}

#[derive(Debug, Clone)]
pub struct Config {
    /// `None`: no model is set up, and every answer says so.
    pub model: Option<Model>,
    pub read: Read,
    pub answer: Answer,
    /// The operator's note, shown in the first line of a conversation and
    /// in `help`.
    pub note: Option<String>,
    /// Added to the system prompt.
    pub system: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    model: Option<ModelFile>,
    #[serde(default)]
    read: ReadFile,
    #[serde(default)]
    answer: AnswerFile,
    note: Option<String>,
    system: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelFile {
    kind: Kind,
    url: Option<String>,
    model: String,
    key_file: Option<String>,
    key_env: Option<String>,
    max_tokens: Option<u64>,
    effort: Option<String>,
    anthropic_version: Option<String>,
    connect_secs: Option<u64>,
    first_word_secs: Option<u64>,
    idle_secs: Option<u64>,
    total_secs: Option<u64>,
    max_stream_kb: Option<u64>,
    allow_plain_http: Option<bool>,
    place: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadFile {
    messages: Option<u64>,
    chars: Option<u64>,
    hours: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerFile {
    max_chars: Option<u64>,
    edit_every_ms: Option<u64>,
    per_person_per_hour: Option<u64>,
    per_hour: Option<u64>,
    queue_per_place: Option<u64>,
    queue_total: Option<u64>,
    at_once: Option<u64>,
    daily_text_kb: Option<u64>,
    utc_offset_minutes: Option<i64>,
}

/// The largest configuration file read.
const MAX_FILE: u64 = 64 * 1024;

/// `value`, or `default` when it is not given; refused outside `lo..=hi`.
fn within(value: Option<u64>, default: u64, lo: u64, hi: u64, what: &str) -> Result<u64, String> {
    let v = value.unwrap_or(default);
    if (lo..=hi).contains(&v) {
        Ok(v)
    } else {
        Err(format!("{what} is {lo} to {hi}, not {v}"))
    }
}

fn size(v: u64) -> usize {
    usize::try_from(v).unwrap_or(usize::MAX)
}

/// One line of plain text of at most `max` characters: no control
/// character, nothing that turns the text around.
fn plain_line(text: &str, max: usize, what: &str) -> Result<String, String> {
    let text = text.trim();
    let bad = text.chars().any(|c| {
        c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{2028}' | '\u{2029}')
    });
    if text.is_empty() || text.chars().count() > max || bad {
        return Err(format!("{what} is one line of 1 to {max} characters"));
    }
    Ok(text.to_owned())
}

impl Config {
    /// What holds without a file: no model, the defaults for the rest.
    pub fn none() -> Config {
        // The defaults are within their bounds, so this cannot fail; were
        // it to, the bot would still start with no model.
        Config::from_text("").unwrap_or(Config {
            model: None,
            read: Read {
                messages: 60,
                chars: 24_000,
                hours: 72,
            },
            answer: Answer {
                max_chars: 3500,
                edit_every: Duration::from_millis(1500),
                per_person_per_hour: 20,
                per_hour: 200,
                queue_per_place: 3,
                queue_total: 16,
                at_once: 2,
                daily_text_bytes: 4_000_000,
                utc_offset_minutes: 0,
            },
            note: None,
            system: None,
        })
    }

    pub fn load(path: &Path) -> Result<Config, String> {
        let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
        if meta.len() > MAX_FILE {
            return Err(format!("larger than {MAX_FILE} bytes"));
        }
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        Config::from_text(&text)
    }

    pub fn from_text(text: &str) -> Result<Config, String> {
        let file: File = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        let read = &file.read;
        let read = Read {
            messages: size(within(read.messages, 60, 0, 1000, "read.messages")?),
            chars: size(within(read.chars, 24_000, 4000, 400_000, "read.chars")?),
            hours: u32::try_from(within(read.hours, 72, 1, 24 * 90, "read.hours")?).unwrap_or(72),
        };
        let a = &file.answer;
        let answer = Answer {
            max_chars: size(within(a.max_chars, 3500, 200, 100_000, "answer.max_chars")?),
            edit_every: Duration::from_millis(within(
                a.edit_every_ms,
                1500,
                1000,
                60_000,
                "answer.edit_every_ms",
            )?),
            per_person_per_hour: size(within(
                a.per_person_per_hour,
                20,
                1,
                1000,
                "answer.per_person_per_hour",
            )?),
            per_hour: size(within(a.per_hour, 200, 1, 10_000, "answer.per_hour")?),
            queue_per_place: size(within(
                a.queue_per_place,
                3,
                0,
                20,
                "answer.queue_per_place",
            )?),
            queue_total: size(within(a.queue_total, 16, 1, 200, "answer.queue_total")?),
            at_once: size(within(a.at_once, 2, 1, 8, "answer.at_once")?),
            daily_text_bytes: within(
                a.daily_text_kb,
                4000,
                100,
                1_000_000,
                "answer.daily_text_kb",
            )?
            .saturating_mul(1000),
            utc_offset_minutes: match a.utc_offset_minutes.unwrap_or(0) {
                m @ -840..=840 => i32::try_from(m).unwrap_or(0),
                m => return Err(format!("answer.utc_offset_minutes is -840 to 840, not {m}")),
            },
        };
        let note = file
            .note
            .as_deref()
            .map(|n| plain_line(n, 200, "note"))
            .transpose()?;
        let system = match file.system.as_deref().map(str::trim) {
            Some(s) if s.chars().count() > 4000 => {
                return Err("system is at most 4000 characters".to_owned());
            }
            Some("") | None => None,
            Some(s) => Some(s.to_owned()),
        };
        let model = file.model.map(model).transpose()?;
        Ok(Config {
            model,
            read,
            answer,
            note,
            system,
        })
    }
}

fn model(m: ModelFile) -> Result<Model, String> {
    let url = match (m.kind, m.url.as_deref()) {
        (_, Some(u)) => u,
        (Kind::Anthropic, None) => "https://api.anthropic.com",
        (Kind::Openai, None) => return Err("model.url is needed for kind \"openai\"".to_owned()),
    };
    let url = Url::parse(url).map_err(|e| format!("model.url: {e}"))?;
    if !url.tls && !url.is_private() && m.allow_plain_http != Some(true) {
        return Err(format!(
            "model.url sends to {} without TLS: use https://, or set \
             model.allow_plain_http = true if that network is yours",
            url.host
        ));
    }
    let name_ok = !m.model.is_empty()
        && m.model.len() <= 200
        && m.model.chars().all(|c| c.is_ascii_graphic());
    if !name_ok {
        return Err("model.model is 1 to 200 plain characters without spaces".to_owned());
    }
    let key = match (m.key_file.as_deref(), m.key_env.as_deref()) {
        (Some(_), Some(_)) => return Err("model.key_file or model.key_env, not both".to_owned()),
        (Some(path), None) => {
            let len = std::fs::metadata(path)
                .map_err(|e| format!("model.key_file: {e}"))?
                .len();
            if len > 8192 {
                return Err("model.key_file is larger than a key".to_owned());
            }
            let text = std::fs::read_to_string(path).map_err(|e| format!("model.key_file: {e}"))?;
            Some(key(&text).ok_or("model.key_file holds no key of one line")?)
        }
        (None, Some(var)) => {
            let text =
                std::env::var(var).map_err(|_| format!("model.key_env: {var} is not set"))?;
            Some(key(&text).ok_or("model.key_env holds no key of one line")?)
        }
        (None, None) => None,
    };
    if m.kind == Kind::Anthropic && key.is_none() {
        return Err("kind \"anthropic\" needs model.key_file or model.key_env".to_owned());
    }
    let effort = match m.effort.as_deref() {
        None => None,
        Some(_) if m.kind != Kind::Anthropic => {
            return Err("model.effort is for kind \"anthropic\"".to_owned());
        }
        Some(e @ ("low" | "medium" | "high" | "xhigh" | "max")) => Some(e.to_owned()),
        Some(_) => return Err("model.effort is low, medium, high, xhigh or max".to_owned()),
    };
    let anthropic_version = m
        .anthropic_version
        .unwrap_or_else(|| "2026-10-21".to_owned());
    let version_ok = anthropic_version.len() == 10
        && anthropic_version
            .bytes()
            .all(|b| b.is_ascii_digit() || b == b'-');
    if !version_ok {
        return Err("model.anthropic_version is a date, YYYY-MM-DD".to_owned());
    }
    let secs = |v, d, lo, hi, what| within(v, d, lo, hi, what).map(Duration::from_secs);
    let place = match m.place.as_deref() {
        Some(p) => plain_line(p, 80, "model.place")?,
        None if url.is_loopback() => "a model on the machine this bot runs on".to_owned(),
        None if url.is_private() => format!("a model at {} on a private network", url.host),
        None => url.host.clone(),
    };
    Ok(Model {
        kind: m.kind,
        url,
        model: m.model,
        key,
        max_tokens: u32::try_from(within(m.max_tokens, 1500, 16, 64_000, "model.max_tokens")?)
            .unwrap_or(1500),
        effort,
        anthropic_version,
        connect: secs(m.connect_secs, 10, 1, 120, "model.connect_secs")?,
        first_word: secs(m.first_word_secs, 120, 1, 1800, "model.first_word_secs")?,
        idle: secs(m.idle_secs, 60, 1, 600, "model.idle_secs")?,
        total: secs(m.total_secs, 300, 5, 3600, "model.total_secs")?,
        max_stream_bytes: size(within(
            m.max_stream_kb,
            4096,
            64,
            65_536,
            "model.max_stream_kb",
        )?)
        .saturating_mul(1024),
        place,
    })
}

/// A key as it may go into a header: one line of visible characters.
fn key(text: &str) -> Option<Key> {
    let text = text.trim();
    (!text.is_empty() && text.len() <= 4096 && text.bytes().all(|b| b.is_ascii_graphic()))
        .then(|| Key(text.to_owned()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn without_a_model_there_is_none_and_the_rest_has_its_defaults() {
        let c = Config::none();
        assert!(c.model.is_none());
        assert_eq!(c.read.messages, 60);
        assert_eq!(c.answer.at_once, 2);
    }

    #[test]
    fn a_local_server_needs_no_key_and_is_said_to_be_here() {
        let c = Config::from_text(
            "[model]\nkind = \"openai\"\nurl = \"http://127.0.0.1:8080/v1\"\nmodel = \"local\"\n",
        )
        .unwrap();
        let m = c.model.unwrap();
        assert_eq!(m.kind, Kind::Openai);
        assert!(m.key.is_none());
        assert_eq!(m.place, "a model on the machine this bot runs on");
        assert_eq!(m.url.path, "/v1");
    }

    #[test]
    fn what_lies_outside_its_bounds_is_refused() {
        for bad in [
            "[read]\nmessages = 100000\n",
            "[read]\nchars = 1\n",
            "[answer]\nat_once = 0\n",
            "[answer]\nedit_every_ms = 10\n",
            "[answer]\nutc_offset_minutes = 5000\n",
            "[answer]\nsurprise = 1\n",
            "[model]\nkind = \"openai\"\nmodel = \"m\"\n",
            "[model]\nkind = \"openai\"\nurl = \"http://model.example.org/v1\"\nmodel = \"m\"\n",
            "[model]\nkind = \"openai\"\nurl = \"http://127.0.0.1/v1\"\nmodel = \"has space\"\n",
            "[model]\nkind = \"anthropic\"\nmodel = \"m\"\n",
            "[model]\nkind = \"openai\"\nurl = \"http://127.0.0.1/v1\"\nmodel = \"m\"\neffort = \"low\"\n",
            "[model]\nkind = \"other\"\nmodel = \"m\"\n",
            "note = \"two\\nlines\"\n",
        ] {
            assert!(Config::from_text(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_key_comes_from_its_file_and_is_never_shown() {
        let dir =
            std::env::temp_dir().join(format!("schatter-assistant-key-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("key");
        std::fs::write(&path, "sk-secret-123\n").unwrap();
        let text = format!(
            "[model]\nkind = \"anthropic\"\nmodel = \"m\"\nkey_file = {:?}\n",
            path.display().to_string()
        );
        let c = Config::from_text(&text).unwrap();
        let m = c.model.unwrap();
        assert_eq!(m.key.as_ref().unwrap().expose(), "sk-secret-123");
        assert_eq!(m.place, "api.anthropic.com");
        assert!(!format!("{m:?}").contains("secret"));
        std::fs::write(&path, "two\nlines").unwrap();
        assert!(Config::from_text(&text).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
