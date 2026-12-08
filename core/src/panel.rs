//! Panels: what a bot shows beyond text, drawn by the client in its own
//! design (`meta.ui`, feature `panel`; `docs/design/bots-proposal.md` §12).
//!
//! A panel is a short list of [`Block`]s: lines of label and value
//! ([`Block::Fields`]), one line of how something stands
//! ([`Block::Status`]), buttons ([`Block::Buttons`]) and a choice of one
//! among options ([`Block::Choice`]), and how far along something is
//! ([`Block::Progress`], feature `progress`, §14.1). Every text in it is plain text: it is
//! never to be read as markup or as a link. Buttons and options are
//! pressed by a client with [`crate::Handle::press`] where the server lists
//! `press`, and a bot is told of it: see [`crate::press`].
//!
//! Reading: [`crate::State::panel`] gives the panel of a message only when
//! the message's signature held and its author is marked a bot now; the
//! text of the message stands alone otherwise, and is what a client shows
//! that draws no panel. [`Panel::read`] reads the shape alone, for whoever
//! keeps messages elsewhere. A panel that breaks any bound of
//! [`schatter_proto::panel`], or holds a block of a known kind in a wrong
//! form, is no panel at all; a block of a kind not known here is left out
//! and the rest kept; a panel with nothing left is none.
//!
//! Writing: build a [`Panel`] and send it with [`crate::Handle::say_panel`]
//! or [`crate::Handle::edit_panel`], which refuse one that the server would
//! ([`Panel::check`]). Only a member an admin marked a bot may send one.
//! A [`Block::Progress`] goes only to a server that lists `progress`
//! ([`crate::wire::ServerInfo::has`]); one that does not refuses the panel.
//!
//! Kept panels (feature `kept`, §14.2): [`crate::State::kept`] gives the
//! messages kept at the top of a channel with their panels, from the
//! `kept` frame asked for by [`crate::Handle::ask_kept`]; a person who may
//! manage messages there keeps one or lets it go with
//! [`crate::Handle::keep`].

use schatter_proto::panel::{
    KEY, MAX_BLOCKS, MAX_BUTTON_BLOCKS, MAX_BUTTONS, MAX_CHOICE_BLOCKS, MAX_LABEL, MAX_OPTIONS,
    MAX_PROGRESS_BLOCKS, MAX_ROWS, MAX_VALUE, MIN_OPTIONS, TONE_DANGER, VERSION, progress_at,
    valid_id, valid_progress, valid_text,
};
use serde_json::{Map, Value, json};

use crate::wire::{MAX_META_BYTES, Message};
use crate::{Error, Result};

/// What a bot shows beyond the text of its message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Panel {
    /// In the order the bot gave them; 1 to 6 in a panel that was read.
    pub blocks: Vec<Block>,
}

/// One part of a panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    /// Lines of label and value, drawn as a well: 1 to 8.
    Fields(Vec<Field>),
    /// How something stands, in one line.
    Status { state: Status, text: String },
    /// A row of buttons: 1 to 5.
    Buttons(Vec<Button>),
    /// One among 2 to 12 options, drawn as a menu.
    Choice(Choice),
    /// How far along something is: at most one in a panel.
    Progress(Progress),
}

/// How far along something is, in whole seconds (§14.1): `at` of `of`,
/// `of` from 1 to a day ([`schatter_proto::panel::MAX_PROGRESS`]), `at`
/// from 0 to `of`. With `since` (unix ms, as the server writes a time) it
/// runs: a client counts on from `at` by its own clock, and the bot sends
/// no edit per second. Without it, it stands. Draw it with
/// [`Progress::at_time`], in the tone of secondary text, never the accent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub at: u32,
    pub of: u32,
    pub since: Option<i64>,
}

impl Progress {
    /// Standing at `at` of `of`.
    pub fn new(at: u32, of: u32) -> Self {
        Progress {
            at,
            of,
            since: None,
        }
    }

    /// Running from `at`, counted from `since` (unix ms).
    pub fn running(at: u32, of: u32, since: i64) -> Self {
        Progress {
            since: Some(since),
            ..Progress::new(at, of)
        }
    }

    /// Where it stands at `now` (unix ms), in whole seconds: never less than
    /// `at`, never more than `of`, whatever `since` and `now` are.
    pub fn at_time(&self, now: i64) -> u32 {
        let at = progress_at(self.at.into(), self.of.into(), self.since, now);
        u32::try_from(at).unwrap_or(self.of)
    }

    /// Whether it still moves at `now`, and so wants a clock: running, not
    /// at its end, and counted from no later than [`Progress::AHEAD_MS`]
    /// ahead. A client ticks only while some progress it shows does; one
    /// that starts further ahead stands until something else draws it.
    pub fn moving(&self, now: i64) -> bool {
        self.since
            .is_some_and(|since| since.saturating_sub(now) <= Self::AHEAD_MS)
            && self.at_time(now) < self.of
    }

    /// How far ahead `since` may lie and still be waited for: a minute of
    /// clocks that disagree.
    pub const AHEAD_MS: i64 = 60_000;

    fn valid(&self) -> bool {
        valid_progress(self.at.into(), self.of.into(), self.since)
    }
}

/// A line of a [`Block::Fields`]: a label of at most 40 characters and a
/// value of at most 120.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub label: String,
    pub value: String,
}

/// What a [`Block::Status`] says of what it is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Idle,
    Busy,
    Done,
    Failed,
}

/// A button: an id the bot knows it by, and a label of at most 40
/// characters. `danger` is the one tone a bot may ask for; a bot's button
/// is never drawn in the accent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Button {
    pub id: String,
    pub label: String,
    pub danger: bool,
}

/// A choice of one among options, under a label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub options: Vec<Choosable>,
}

/// One option of a [`Choice`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choosable {
    pub id: String,
    pub label: String,
}

impl Status {
    /// As it is written on the wire.
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Idle => "idle",
            Status::Busy => "busy",
            Status::Done => "done",
            Status::Failed => "failed",
        }
    }

    fn parse(text: &str) -> Option<Status> {
        Some(match text {
            "idle" => Status::Idle,
            "busy" => Status::Busy,
            "done" => Status::Done,
            "failed" => Status::Failed,
            _ => return None,
        })
    }
}

impl Panel {
    /// An empty panel, to be built up block by block.
    pub fn new() -> Self {
        Panel::default()
    }

    /// Adds a block of lines of label and value.
    pub fn fields<L: Into<String>, V: Into<String>>(
        mut self,
        rows: impl IntoIterator<Item = (L, V)>,
    ) -> Self {
        let rows = rows
            .into_iter()
            .map(|(label, value)| Field {
                label: label.into(),
                value: value.into(),
            })
            .collect();
        self.blocks.push(Block::Fields(rows));
        self
    }

    /// Adds a line of how something stands.
    pub fn status(mut self, state: Status, text: impl Into<String>) -> Self {
        self.blocks.push(Block::Status {
            state,
            text: text.into(),
        });
        self
    }

    /// Adds a row of buttons.
    pub fn buttons(mut self, buttons: impl IntoIterator<Item = Button>) -> Self {
        self.blocks
            .push(Block::Buttons(buttons.into_iter().collect()));
        self
    }

    /// Adds a choice of one among `options` (id and label each).
    pub fn choice<I: Into<String>, L: Into<String>>(
        mut self,
        id: impl Into<String>,
        label: impl Into<String>,
        options: impl IntoIterator<Item = (I, L)>,
    ) -> Self {
        let options = options
            .into_iter()
            .map(|(id, label)| Choosable {
                id: id.into(),
                label: label.into(),
            })
            .collect();
        self.blocks.push(Block::Choice(Choice {
            id: id.into(),
            label: label.into(),
            options,
        }));
        self
    }

    /// Adds how far along something is (see [`Progress`]).
    pub fn progress(mut self, progress: Progress) -> Self {
        self.blocks.push(Block::Progress(progress));
        self
    }

    /// The progress of this panel, if it has one.
    pub fn progress_block(&self) -> Option<&Progress> {
        self.blocks.iter().find_map(|block| match block {
            Block::Progress(progress) => Some(progress),
            _ => None,
        })
    }

    /// The panel `meta` carries, read by the rules of §12; `None` if it
    /// carries none or a broken one. Whether its author may show one is
    /// not known here: see [`crate::State::panel`].
    pub fn read(meta: &str) -> Option<Panel> {
        if meta.len() > MAX_META_BYTES {
            return None;
        }
        let meta: Map<String, Value> = serde_json::from_str(meta).ok()?;
        Panel::from_value(meta.get(KEY)?)
    }

    /// The panel `ui` describes, read by the rules of §12.
    pub fn from_value(ui: &Value) -> Option<Panel> {
        let ui = ui.as_object()?;
        if !only(ui, &["v", "blocks"]) || ui.get("v").and_then(Value::as_u64) != Some(VERSION) {
            return None;
        }
        let listed = list(ui.get("blocks"), 1, MAX_BLOCKS)?;
        let mut blocks = Vec::with_capacity(listed.len());
        for block in listed {
            let block = block.as_object()?;
            let read = match block.get("k")?.as_str()? {
                "fields" => fields(block)?,
                "status" => status(block)?,
                "buttons" => buttons(block)?,
                "choice" => choice(block)?,
                "progress" => progress(block)?,
                // A kind that came after this core: left out, the rest
                // drawn.
                _ => continue,
            };
            blocks.push(read);
        }
        let panel = Panel { blocks };
        (!panel.blocks.is_empty() && panel.check().is_ok()).then_some(panel)
    }

    /// Whether this is a panel the server takes: every bound of
    /// [`schatter_proto::panel`] kept, every id different.
    pub fn check(&self) -> Result<()> {
        let invalid = Error::Invalid;
        if !(1..=MAX_BLOCKS).contains(&self.blocks.len()) {
            return Err(invalid("a panel has 1 to 6 blocks"));
        }
        let mut ids: Vec<&str> = Vec::new();
        let (mut buttons, mut choices, mut progress) = (0usize, 0usize, 0usize);
        for block in &self.blocks {
            match block {
                Block::Fields(rows) => {
                    if !(1..=MAX_ROWS).contains(&rows.len()) {
                        return Err(invalid("a block of fields has 1 to 8 rows"));
                    }
                    for row in rows {
                        if !valid_text(&row.label, MAX_LABEL) || !valid_text(&row.value, MAX_VALUE)
                        {
                            return Err(invalid("a label or value of a panel"));
                        }
                    }
                }
                Block::Status { text, .. } => {
                    if !valid_text(text, MAX_VALUE) {
                        return Err(invalid("the text of a status"));
                    }
                }
                Block::Buttons(items) => {
                    buttons = buttons.saturating_add(1);
                    if buttons > MAX_BUTTON_BLOCKS || !(1..=MAX_BUTTONS).contains(&items.len()) {
                        return Err(invalid("at most 2 rows of 1 to 5 buttons"));
                    }
                    for item in items {
                        if !valid_id(&item.id) || !valid_text(&item.label, MAX_LABEL) {
                            return Err(invalid("the id or label of a button"));
                        }
                        ids.push(&item.id);
                    }
                }
                Block::Choice(choice) => {
                    choices = choices.saturating_add(1);
                    if choices > MAX_CHOICE_BLOCKS
                        || !(MIN_OPTIONS..=MAX_OPTIONS).contains(&choice.options.len())
                    {
                        return Err(invalid("at most 2 choices of 2 to 12 options"));
                    }
                    if !valid_id(&choice.id) || !valid_text(&choice.label, MAX_LABEL) {
                        return Err(invalid("the id or label of a choice"));
                    }
                    ids.push(&choice.id);
                    for option in &choice.options {
                        if !valid_id(&option.id) || !valid_text(&option.label, MAX_LABEL) {
                            return Err(invalid("the id or label of an option"));
                        }
                        ids.push(&option.id);
                    }
                }
                Block::Progress(p) => {
                    progress = progress.saturating_add(1);
                    if progress > MAX_PROGRESS_BLOCKS || !p.valid() {
                        return Err(invalid("one progress of 1 s to a day, `at` within `of`"));
                    }
                }
            }
        }
        let twice = ids
            .iter()
            .enumerate()
            .any(|(at, id)| ids.iter().skip(at.saturating_add(1)).any(|o| o == id));
        if twice {
            return Err(invalid("an id twice in one panel"));
        }
        Ok(())
    }

    /// The panel as `ui` is written, for a `meta` that carries more.
    /// Refuses a panel the server would ([`Panel::check`]).
    pub fn to_value(&self) -> Result<Value> {
        self.check()?;
        let blocks: Vec<Value> = self
            .blocks
            .iter()
            .map(|block| match block {
                Block::Fields(rows) => json!({
                    "k": "fields",
                    "rows": rows.iter().map(|r| json!([r.label, r.value])).collect::<Vec<_>>(),
                }),
                Block::Status { state, text } => {
                    json!({"k": "status", "state": state.as_str(), "text": text})
                }
                Block::Buttons(items) => json!({
                    "k": "buttons",
                    "items": items.iter().map(|b| {
                        let mut item = json!({"id": b.id, "label": b.label});
                        if b.danger {
                            item["tone"] = json!(TONE_DANGER);
                        }
                        item
                    }).collect::<Vec<_>>(),
                }),
                Block::Choice(c) => json!({
                    "k": "choice",
                    "id": c.id,
                    "label": c.label,
                    "options": c.options.iter()
                        .map(|o| json!({"id": o.id, "label": o.label}))
                        .collect::<Vec<_>>(),
                }),
                Block::Progress(p) => {
                    let mut block = json!({"k": "progress", "at": p.at, "of": p.of});
                    if let Some(since) = p.since {
                        block["since"] = json!(since);
                    }
                    block
                }
            })
            .collect();
        Ok(json!({"v": VERSION, "blocks": blocks}))
    }

    /// `meta` that carries this panel and nothing else: `{"ui":{…}}`.
    pub fn to_meta(&self) -> Result<String> {
        let mut meta = Map::new();
        meta.insert(KEY.to_owned(), self.to_value()?);
        Ok(Value::Object(meta).to_string())
    }
}

impl Button {
    /// A button without a tone.
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Button {
            id: id.into(),
            label: label.into(),
            danger: false,
        }
    }

    /// A button for what cannot be undone.
    pub fn danger(id: impl Into<String>, label: impl Into<String>) -> Self {
        Button {
            danger: true,
            ..Button::new(id, label)
        }
    }
}

/// The panel of `m`, if it is to be drawn: its signature held, its author
/// is marked a bot now (`author_is_bot`, from the members as the server
/// last listed them), its text stands alone, and its panel is sound.
/// [`crate::State::panel`] asks this with what it knows.
pub fn of(m: &Message, author_is_bot: bool) -> Option<Panel> {
    if !m.verified || !author_is_bot || m.content.trim().is_empty() {
        return None;
    }
    Panel::read(m.meta.as_deref()?)
}

fn fields(block: &Map<String, Value>) -> Option<Block> {
    if !only(block, &["k", "rows"]) {
        return None;
    }
    let rows = list(block.get("rows"), 1, MAX_ROWS)?
        .iter()
        .map(|row| match row.as_array()?.as_slice() {
            [label, value] => Some(Field {
                label: text(label, MAX_LABEL)?,
                value: text(value, MAX_VALUE)?,
            }),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Block::Fields(rows))
}

fn status(block: &Map<String, Value>) -> Option<Block> {
    if !only(block, &["k", "state", "text"]) {
        return None;
    }
    Some(Block::Status {
        state: Status::parse(block.get("state")?.as_str()?)?,
        text: text(block.get("text")?, MAX_VALUE)?,
    })
}

fn buttons(block: &Map<String, Value>) -> Option<Block> {
    if !only(block, &["k", "items"]) {
        return None;
    }
    let items = list(block.get("items"), 1, MAX_BUTTONS)?
        .iter()
        .map(|item| {
            let item = item.as_object()?;
            if !only(item, &["id", "label", "tone"]) {
                return None;
            }
            let danger = match item.get("tone") {
                None => false,
                Some(tone) if tone.as_str() == Some(TONE_DANGER) => true,
                Some(_) => return None,
            };
            Some(Button {
                id: id(item.get("id")?)?,
                label: text(item.get("label")?, MAX_LABEL)?,
                danger,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Block::Buttons(items))
}

fn choice(block: &Map<String, Value>) -> Option<Block> {
    if !only(block, &["k", "id", "label", "options"]) {
        return None;
    }
    let options = list(block.get("options"), MIN_OPTIONS, MAX_OPTIONS)?
        .iter()
        .map(|option| {
            let option = option.as_object()?;
            if !only(option, &["id", "label"]) {
                return None;
            }
            Some(Choosable {
                id: id(option.get("id")?)?,
                label: text(option.get("label")?, MAX_LABEL)?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Block::Choice(Choice {
        id: id(block.get("id")?)?,
        label: text(block.get("label")?, MAX_LABEL)?,
        options,
    }))
}

fn progress(block: &Map<String, Value>) -> Option<Block> {
    if !only(block, &["k", "at", "of", "since"]) {
        return None;
    }
    let since = match block.get("since") {
        None => None,
        Some(since) => Some(since.as_i64()?),
    };
    let progress = Progress {
        at: u32::try_from(block.get("at")?.as_u64()?).ok()?,
        of: u32::try_from(block.get("of")?.as_u64()?).ok()?,
        since,
    };
    progress.valid().then_some(Block::Progress(progress))
}

fn only(map: &Map<String, Value>, keys: &[&str]) -> bool {
    map.keys().all(|key| keys.contains(&key.as_str()))
}

fn list(value: Option<&Value>, min: usize, max: usize) -> Option<&Vec<Value>> {
    value
        .and_then(Value::as_array)
        .filter(|items| (min..=max).contains(&items.len()))
}

fn text(value: &Value, max: usize) -> Option<String> {
    value
        .as_str()
        .filter(|text| valid_text(text, max))
        .map(str::to_owned)
}

fn id(value: &Value) -> Option<String> {
    value.as_str().filter(|id| valid_id(id)).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn built() -> Panel {
        Panel::new()
            .fields([("Branch", "main"), ("Took", "3 min")])
            .status(Status::Busy, "Building")
            .buttons([
                Button::new("retry", "Retry"),
                Button::danger("stop", "Stop"),
            ])
            .choice("target", "Target", [("linux", "Linux"), ("mac", "Mac")])
            .progress(Progress::running(30, 200, 1_765_000_000_000))
    }

    #[test]
    fn what_is_built_is_read_back_the_same() {
        let panel = built();
        let meta = panel.to_meta().unwrap();
        assert_eq!(Panel::read(&meta), Some(panel));
    }

    #[test]
    fn a_panel_the_server_would_refuse_is_not_sent() {
        assert!(Panel::new().to_meta().is_err());
        assert!(Panel::new().status(Status::Idle, " ").to_meta().is_err());
        assert!(
            Panel::new()
                .buttons([Button::new("a", "A"), Button::new("a", "B")])
                .to_meta()
                .is_err()
        );
        assert!(
            Panel::new()
                .choice("a", "A", [("b", "B")])
                .to_meta()
                .is_err()
        );
        let mut seven = Panel::new();
        for _ in 0..7 {
            seven = seven.status(Status::Done, "ok");
        }
        assert!(seven.to_meta().is_err());
    }

    #[test]
    fn unknown_kinds_are_left_out_and_broken_known_ones_end_the_panel() {
        let read = |ui: Value| Panel::read(&json!({ "ui": ui }).to_string());
        let status = json!({"k": "status", "state": "done", "text": "ok"});
        let panel = read(json!({"v": 1, "blocks": [{"k": "later", "at": 1}, status]})).unwrap();
        assert_eq!(panel.blocks.len(), 1);
        assert_eq!(read(json!({"v": 1, "blocks": [{"k": "later"}]})), None);
        // A known kind in a wrong form ends the panel.
        assert_eq!(
            read(json!({"v": 1, "blocks": [{"k": "progress", "at": 1}, status]})),
            None
        );
        assert_eq!(
            read(json!({"v": 1, "blocks": [status, {"k": "status", "state": "done"}]})),
            None
        );
        assert_eq!(read(json!({"v": 1, "blocks": [status, 7]})), None);
        assert_eq!(read(json!({"v": 1, "blocks": [status, {"x": 1}]})), None);
        assert_eq!(read(json!({"v": 2, "blocks": [status]})), None);
        assert_eq!(read(json!({"v": 1, "blocks": [status], "x": 1})), None);
        // Seven blocks are too many even when one is unknown.
        let mut blocks = vec![status.clone(); 6];
        blocks.push(json!({"k": "later"}));
        assert_eq!(read(json!({"v": 1, "blocks": blocks})), None);
        assert_eq!(Panel::read("{}"), None);
        assert_eq!(Panel::read("not json"), None);
    }

    #[test]
    fn progress_is_read_within_its_bounds_and_counts_on_by_the_clock() {
        let read = |p: Value| Panel::read(&json!({"ui": {"v": 1, "blocks": [p]}}).to_string());
        let p = read(json!({"k": "progress", "at": 30, "of": 200, "since": 1_000_000})).unwrap();
        let Block::Progress(p) = p.blocks[0] else {
            panic!("{p:?}")
        };
        assert_eq!(p, Progress::running(30, 200, 1_000_000));
        assert_eq!(p.at_time(1_000_000), 30);
        assert_eq!(p.at_time(1_010_999), 40);
        assert_eq!(p.at_time(999_000_000), 200);
        assert_eq!(p.at_time(0), 30, "a clock behind does not run it back");
        assert!(p.moving(1_000_000));
        assert!(!p.moving(999_000_000));
        let standing = Progress::new(5, 10);
        assert_eq!(standing.at_time(i64::MAX), 5);
        assert!(!standing.moving(0));
        for broken in [
            json!({"k": "progress", "at": 0, "of": 0}),
            json!({"k": "progress", "at": 2, "of": 1}),
            json!({"k": "progress", "at": 0, "of": 86_401}),
            json!({"k": "progress", "at": 0, "of": u64::MAX}),
            json!({"k": "progress", "at": -1, "of": 1}),
            json!({"k": "progress", "at": 0.5, "of": 1}),
            json!({"k": "progress", "at": 0, "of": 1, "since": -1}),
            json!({"k": "progress", "at": 0, "of": 1, "since": i64::MAX}),
            json!({"k": "progress", "at": 0, "of": 1, "since": null}),
            json!({"k": "progress", "at": 0, "of": 1, "x": 1}),
        ] {
            assert_eq!(read(broken.clone()), None, "{broken}");
        }
        let one = json!({"k": "progress", "at": 0, "of": 1});
        assert_eq!(
            Panel::read(&json!({"ui": {"v": 1, "blocks": [one, one]}}).to_string()),
            None
        );
        assert!(
            Panel::new()
                .progress(Progress::new(0, 1))
                .progress(Progress::new(0, 1))
                .to_meta()
                .is_err()
        );
        assert!(
            Panel::new()
                .progress(Progress::new(2, 1))
                .to_meta()
                .is_err()
        );
        assert!(
            Panel::new()
                .progress(Progress::running(0, 1, -5))
                .to_meta()
                .is_err()
        );
    }
}
