//! A bot's commands (feature `commands`; `docs/design/bots-proposal.md`
//! §15; the web client's `CommandPalette.svelte`, `CommandForm.svelte`,
//! `CommandLine.svelte` and `lib/command.ts`).
//!
//! `/` at the start of an empty line opens the palette: the commands of
//! the bots that may see this place, asked for each time it opens (never
//! pushed), under each bot's square and name, filtered as one types.
//! Choosing one turns the line into its fields; Enter runs it (a message
//! whose `meta` is the run alone, its text the readable line), Escape gives
//! the line back as text. A command someone ran in a channel is one quiet
//! line, "Mia ran deploy Live", made from the signed run, never from the
//! text beside it, and drawn as plain text.
//!
//! Lists come from the core ([`schatter_core::command::Declared`]): only
//! those whose signature held and that read by §15, at most four times
//! sixteen bots in an answer. Here only the answer for the place last asked
//! about is kept, of at most [`MAX_BOTS`] bots marked a bot now, each once,
//! and nothing a bot or a server sends opens or changes the line.

use rune::{Cursor, El, KeyEvent, TextEdit, Tx, row, text, text_input};
use schatter_core::command::{Command, Declared, Kind, Run, Value};
use schatter_proto::command::{MAX_BOTS, MAX_TEXT, valid_number};

use super::i18n::{t, tp};
use super::parts::{self, Face, Named};
use super::theme::*;
use super::{Client, Pending, cut};
use crate::net::{Cmd, Key};
use std::time::Instant;

/// The lists of commands of one place, as last asked for: `None` while the
/// answer is on its way.
pub struct Lists {
    pub server: Key,
    pub channel: String,
    pub bots: Option<Vec<Declared>>,
}

/// A command offered in the palette: the bot, and the command.
pub type Offered<'a> = (&'a str, &'a Command);

/// What the palette offers for `query` (what follows the `/`): the commands
/// whose name holds it, those that start with it first, grouped under their
/// bot in the order the bots came.
pub fn offered<'a>(bots: &'a [Declared], query: &str) -> Vec<Offered<'a>> {
    let q = query.to_lowercase();
    let mut out = Vec::new();
    for b in bots {
        let mut hits: Vec<&Command> = b.list.iter().filter(|c| c.name.contains(&q)).collect();
        hits.sort_by_key(|c| !c.name.starts_with(&q));
        out.extend(hits.into_iter().map(|c| (b.bot.as_str(), c)));
    }
    out
}

/// What is kept of an answer: each bot once, marked a bot now (`is_bot`),
/// with a list that is not empty, at most [`MAX_BOTS`].
pub fn kept_lists(bots: &[Declared], is_bot: impl Fn(&str) -> bool) -> Vec<Declared> {
    let mut kept: Vec<Declared> = Vec::new();
    for b in bots {
        if kept.len() >= MAX_BOTS {
            break;
        }
        if b.list.is_empty() || !is_bot(&b.bot) || kept.iter().any(|k| k.bot == b.bot) {
            continue;
        }
        kept.push(b.clone());
    }
    kept
}

/// What the palette asks for by the line `text`: what follows a `/` at
/// its start, of the letters a name has, or `None`.
pub fn query_of(text: &str) -> Option<&str> {
    let rest = text.strip_prefix('/')?;
    (rest.len() <= schatter_proto::command::MAX_NAME
        && rest
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()))
    .then_some(rest)
}

/// The words of a run, as a quiet line says them after "ran": its name and
/// each value, a member by name and a channel by `#name` where they are
/// known, an option by its label where the list is known. Plain text.
pub fn run_words(
    run: &Run,
    member: &dyn Fn(&str) -> Option<String>,
    channel: &dyn Fn(&str) -> Option<String>,
    list: Option<&[Command]>,
) -> Vec<String> {
    let command = list.and_then(|l| l.iter().find(|c| c.name == run.name));
    let mut words = vec![run.name.clone()];
    for (name, value) in &run.args {
        let value = match value {
            Value::Number(n) => {
                words.push(number(*n));
                continue;
            }
            Value::Str(s) => s,
        };
        let arg = command.and_then(|c| c.find(name));
        let option = arg.and_then(|a| match &a.kind {
            Kind::Choice(options) => options.iter().find(|o| o.id == *value),
            _ => None,
        });
        let kind = |k: &Kind| {
            arg.is_none_or(|a| std::mem::discriminant(&a.kind) == std::mem::discriminant(k))
        };
        let shown = option
            .map(|o| o.label.clone())
            .or_else(|| kind(&Kind::Member).then(|| member(value)).flatten())
            .or_else(|| {
                kind(&Kind::Channel)
                    .then(|| channel(value))
                    .flatten()
                    .map(|c| format!("#{c}"))
            })
            .unwrap_or_else(|| value.clone());
        words.push(cut(&shown, 64));
    }
    words
}

/// A number as JSON writes it: whole ones without a point.
fn number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e16 {
        format!("{n:.0}")
    } else {
        n.to_string()
    }
}

/// The readable line older clients show: `/deploy Live Mia`.
pub fn readable_line(words: &[String]) -> String {
    format!("/{}", words.join(" "))
}

/// A chosen command, in place of the line: its fields as they stand.
pub struct Form {
    pub server: Key,
    pub channel: String,
    pub bot: String,
    pub command: Command,
    pub fields: Vec<Field>,
    /// The field whose list is open (a member's, a channel's or a choice's)
    /// and the entry the keyboard is on.
    pub open: Option<usize>,
    pub open_at: usize,
}

/// A field of a [`Form`]: what is typed, and what was chosen (an id and
/// its words) for a member, a channel or a choice.
pub struct Field {
    pub edit: TextEdit,
    pub chosen: Option<(String, String)>,
}

impl Form {
    /// Every field starts empty: a needed list starts on "Choose", never on
    /// its first option.
    pub fn new(server: Key, channel: String, bot: String, command: Command) -> Self {
        let fields = command
            .args
            .iter()
            .map(|_| Field {
                edit: TextEdit::new(""),
                chosen: None,
            })
            .collect();
        Form {
            server,
            channel,
            bot,
            command,
            fields,
            open: None,
            open_at: 0,
        }
    }

    /// The run as filled in, or what is wrong, in words.
    pub fn build(&self) -> Result<Run, String> {
        let mut run = Run::new(self.bot.clone(), self.command.name.clone());
        for (arg, field) in self.command.args.iter().zip(&self.fields) {
            let raw = match &arg.kind {
                Kind::Member | Kind::Channel | Kind::Choice(_) => field
                    .chosen
                    .as_ref()
                    .map(|(id, _)| id.clone())
                    .unwrap_or_default(),
                _ => field.edit.text.trim().to_owned(),
            };
            if raw.is_empty() {
                if arg.need {
                    return Err(tp("chat.command.missing", &[("name", &arg.name)]));
                }
                continue;
            }
            let value = match &arg.kind {
                Kind::Number => match raw.replace(',', ".").parse::<f64>() {
                    Ok(n) if valid_number(n) => Value::Number(n),
                    _ => return Err(tp("chat.command.notNumber", &[("name", &arg.name)])),
                },
                Kind::Text if !schatter_proto::panel::valid_text(&raw, MAX_TEXT) => {
                    return Err(tp(
                        "chat.command.invalid",
                        &[("name", &arg.name), ("max", &MAX_TEXT.to_string())],
                    ));
                }
                _ => Value::Str(raw),
            };
            run = run.with(arg.name.clone(), value);
        }
        if !run.fits(&self.command) {
            return Err(t("chat.message.notSent"));
        }
        Ok(run)
    }

    /// The line as it stands, as text: what Escape gives back.
    pub fn as_text(&self) -> String {
        let mut words = vec![format!("/{}", self.command.name)];
        for (arg, field) in self.command.args.iter().zip(&self.fields) {
            let shown = match &arg.kind {
                Kind::Choice(_) => field
                    .chosen
                    .as_ref()
                    .map(|(_, l)| l.clone())
                    .unwrap_or_default(),
                _ => field.edit.text.trim().to_owned(),
            };
            if !shown.is_empty() {
                words.push(shown);
            }
        }
        cut(&words.join(" "), 4000)
    }

    /// What the field `i` offers: a member's or a channel's for what is
    /// typed in it (at most 8), or a choice's options.
    pub fn choices(&self, i: usize, state: &schatter_core::State) -> Vec<(String, String)> {
        let (Some(arg), Some(field)) = (self.command.args.get(i), self.fields.get(i)) else {
            return Vec::new();
        };
        let q = field
            .edit
            .text
            .trim_start_matches(['@', '#'])
            .to_lowercase();
        match &arg.kind {
            Kind::Member => {
                let mut found: Vec<(bool, String, String)> = state
                    .members
                    .values()
                    .filter(|m| m.name.to_lowercase().contains(&q))
                    .take(2000)
                    .map(|m| {
                        (
                            !m.name.to_lowercase().starts_with(&q),
                            cut(&m.name, 32),
                            m.id.clone(),
                        )
                    })
                    .collect();
                found.sort();
                found
                    .into_iter()
                    .take(8)
                    .map(|(_, n, id)| (id, n))
                    .collect()
            }
            Kind::Channel => state
                .channels
                .iter()
                .filter(|c| {
                    c.kind != schatter_core::wire::ChannelKind::Dm
                        && c.name.to_lowercase().contains(&q)
                })
                .take(8)
                .map(|c| (c.id.clone(), format!("#{}", cut(&c.name, 48))))
                .collect(),
            Kind::Choice(options) => options
                .iter()
                .map(|o| (o.id.clone(), o.label.clone()))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Takes entry `at` of the open list of field `i`.
    fn pick(&mut self, i: usize, choice: (String, String)) {
        if let Some(field) = self.fields.get_mut(i) {
            if !matches!(
                self.command.args.get(i).map(|a| &a.kind),
                Some(Kind::Choice(_))
            ) {
                field.edit.replace_text(&choice.1);
            }
            field.chosen = Some(choice);
        }
        self.open = None;
        self.open_at = 0;
    }

    /// Steps the choice of field `i` by `step`: from "Choose" (or "None")
    /// to the first option and on, as a select does with the arrow keys.
    fn step(&mut self, i: usize, step: isize) {
        let Some(Kind::Choice(options)) = self.command.args.get(i).map(|a| &a.kind) else {
            return;
        };
        let Some(field) = self.fields.get_mut(i) else {
            return;
        };
        let now = field
            .chosen
            .as_ref()
            .and_then(|(id, _)| options.iter().position(|o| o.id == *id));
        let n = options.len();
        if n == 0 {
            return;
        }
        let next = match (now, step > 0) {
            (None, true) => 0,
            (None, false) => n - 1,
            (Some(at), true) => (at + 1) % n,
            (Some(at), false) => (at + n - 1) % n,
        };
        field.chosen = options.get(next).map(|o| (o.id.clone(), o.label.clone()));
    }
}

/// The key of field `i` of the form.
fn field_key(i: usize) -> String {
    format!("chat-command-field-{i}")
}

impl Client {
    /// What the palette is asked for now: the line is `/` and a name's
    /// start, the server lists `commands`, nothing else holds the line,
    /// and Escape did not put the palette away at this text.
    pub(super) fn palette_query(&self) -> Option<String> {
        let s = self.active_server()?;
        if !s.has("commands")
            || self.editing.is_some()
            || self.eph
            || self.command_form.is_some()
            || self.palette_shut.as_deref() == Some(self.composer.text.as_str())
        {
            return None;
        }
        query_of(&self.composer.text).map(str::to_owned)
    }

    /// The line changed: the palette opens, filters, or closes; each time it
    /// opens the lists are asked for, since a bot's may have changed.
    pub(super) fn palette_changed(&mut self) {
        if self
            .palette_shut
            .as_ref()
            .is_some_and(|shut| *shut != self.composer.text)
        {
            self.palette_shut = None;
        }
        self.palette_at = 0;
        let open = self.palette_query().is_some();
        if open
            && !self.palette_asked
            && let Some((key, channel)) = self.rows_for.clone()
        {
            self.ask_commands(&key, &channel);
        }
        self.palette_asked = open;
    }

    /// Asks for the commands of the bots that may see `channel`; the
    /// answer lands in `commands`, for this place only.
    pub(super) fn ask_commands(&mut self, key: &str, channel: &str) {
        if !self.server(key).is_some_and(|s| s.has("commands")) {
            return;
        }
        let same = self
            .commands
            .as_ref()
            .is_some_and(|l| l.server == key && l.channel == channel);
        let bots = if same {
            self.commands.as_mut().and_then(|l| l.bots.take())
        } else {
            None
        };
        self.commands = Some(Lists {
            server: key.to_owned(),
            channel: channel.to_owned(),
            bots,
        });
        self.trace(|| "commands asked".to_owned());
        self.send(Cmd::Request {
            server: key.to_owned(),
            request: schatter_core::wire::Request::BotCommands {
                channel: channel.to_owned(),
            },
        });
    }

    /// An answer to `bot_commands`: kept only for the place last asked
    /// about, each bot once and marked a bot now, a list that is not empty,
    /// at most [`MAX_BOTS`]. Says whether it was taken.
    pub(super) fn take_commands(&mut self, key: &str, channel: &str, bots: &[Declared]) -> bool {
        let Some(lists) = &self.commands else {
            return false;
        };
        if lists.server != key || lists.channel != channel {
            return false;
        }
        let Some(state) = self.server(key).and_then(|s| s.state.as_ref()) else {
            return false;
        };
        let kept = kept_lists(bots, |bot| state.is_bot(bot));
        self.trace(|| {
            format!(
                "commands {}",
                kept.iter()
                    .flat_map(|b| b.list.iter().map(|c| c.name.clone()))
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        });
        if let Some(lists) = &mut self.commands {
            lists.bots = Some(kept);
        }
        true
    }

    /// The commands the palette offers now.
    fn palette_entries(&self) -> Vec<(String, Command)> {
        let (Some(query), Some((key, channel))) = (self.palette_query(), self.rows_for.as_ref())
        else {
            return Vec::new();
        };
        match &self.commands {
            Some(l) if l.server == *key && l.channel == *channel => l
                .bots
                .as_deref()
                .map(|bots| {
                    offered(bots, &query)
                        .into_iter()
                        .map(|(b, c)| (b.to_owned(), c.clone()))
                        .collect()
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// A key in the line while the palette is open: arrows move in it,
    /// Enter and Tab choose, Escape puts it away. Says whether it took it.
    pub(super) fn palette_key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        if self.palette_query().is_none() {
            return false;
        }
        let n = self.palette_entries().len();
        match e.key {
            rune::Key::Down | rune::Key::Up if n > 0 => {
                let step = if e.key == rune::Key::Down { 1 } else { n - 1 };
                self.palette_at = (self.palette_at + step) % n;
                true
            }
            rune::Key::Enter | rune::Key::Tab if n > 0 => {
                let at = self.palette_at.min(n - 1);
                self.choose_command(at, tx);
                true
            }
            rune::Key::Escape => {
                self.palette_shut = Some(self.composer.text.clone());
                true
            }
            _ => false,
        }
    }

    /// Turns the line into the command at `at` of the palette.
    fn choose_command(&mut self, at: usize, tx: &mut Tx) {
        let Some((bot, command)) = self.palette_entries().into_iter().nth(at) else {
            return;
        };
        let Some((key, channel)) = self.rows_for.clone() else {
            return;
        };
        self.trace(|| format!("command chosen {}", command.name));
        let mut form = Form::new(key, channel, bot, command);
        // The keys go to the first field.
        match form.command.args.first().map(|a| &a.kind) {
            Some(Kind::Choice(_)) | None => tx.focus(field_key(0), true),
            Some(_) => {
                if let Some(f) = form.fields.first_mut() {
                    f.edit.focused = true;
                }
            }
        }
        self.composer.clear();
        self.composer.focused = false;
        self.mention = None;
        self.palette_shut = None;
        self.palette_asked = false;
        self.command_form = Some(form);
    }

    /// Escape: the line back as text, and the palette put away at it.
    fn cancel_command(&mut self) {
        let Some(form) = self.command_form.take() else {
            return;
        };
        let text = form.as_text();
        self.composer.replace_text(&text);
        self.composer.focused = true;
        self.palette_shut = Some(text);
    }

    /// Enter: runs the command as filled in, or says on the line's notice
    /// what is wrong.
    fn run_command(&mut self) {
        let Some(form) = &self.command_form else {
            return;
        };
        let run = match form.build() {
            Ok(run) => run,
            Err(why) => {
                self.say_notice(why);
                return;
            }
        };
        let (key, channel) = (form.server.clone(), form.channel.clone());
        let Some(s) = self.server(&key) else { return };
        let Some(state) = &s.state else { return };
        let member = |id: &str| state.members.get(id).map(|m| m.name.clone());
        let channel_name = |id: &str| {
            state
                .channel(id)
                .filter(|c| c.kind != schatter_core::wire::ChannelKind::Dm)
                .map(|c| c.name.clone())
        };
        let line = readable_line(&run_words(
            &run,
            &member,
            &channel_name,
            Some(std::slice::from_ref(&form.command)),
        ));
        let meta = match run.to_meta() {
            Ok(meta) => meta,
            Err(e) => {
                self.say_notice(e.to_string());
                return;
            }
        };
        if !matches!(s.status, crate::net::ConnStatus::Online) {
            self.say_notice(t("core.conn.notConnected"));
            return;
        }
        let Ok(id) = schatter_core::new_id() else {
            return;
        };
        self.trace(|| format!("command run {line}"));
        if let Some(s) = self.server_mut(&key) {
            s.pending.push(Pending {
                id: id.clone(),
                channel: channel.clone(),
                text: line.clone(),
                meta: Some(meta.clone()),
                at: Instant::now(),
                failed: None,
            });
        }
        self.send(Cmd::Say {
            server: key,
            channel,
            id,
            text: line,
            meta: Some(meta),
        });
        self.notice = None;
        self.command_form = None;
        self.composer.focused = true;
        self.rebuild();
    }

    /// The field `i` of the form, for its `.on_edit(..)`.
    fn form_edit(&mut self, i: usize) -> &mut TextEdit {
        let there = self
            .command_form
            .as_ref()
            .is_some_and(|f| i < f.fields.len());
        if !there {
            return &mut self.spare;
        }
        match self.command_form.as_mut().and_then(|f| f.fields.get_mut(i)) {
            Some(f) => &mut f.edit,
            None => Box::leak(Box::new(TextEdit::new(""))),
        }
    }

    /// What was typed into field `i` changed: it is no choice yet, and its
    /// list opens.
    fn form_typed(&mut self, i: usize) {
        if let Some(form) = &mut self.command_form {
            if let Some(f) = form.fields.get_mut(i) {
                parts::cap(&mut f.edit, MAX_TEXT);
            }
            let completes = matches!(
                form.command.args.get(i).map(|a| &a.kind),
                Some(Kind::Member | Kind::Channel)
            );
            if let Some(f) = form.fields.get_mut(i) {
                f.chosen = None;
            }
            if completes {
                form.open = Some(i);
                form.open_at = 0;
            }
        }
    }

    /// The entries of the list open in the form.
    fn form_list(&self) -> Vec<(String, String)> {
        let Some(form) = &self.command_form else {
            return Vec::new();
        };
        let Some(i) = form.open else {
            return Vec::new();
        };
        let Some(state) = self.server(&form.server).and_then(|s| s.state.as_ref()) else {
            return Vec::new();
        };
        form.choices(i, state)
    }

    /// A key in field `i`: in its open list, arrows move and Enter or Tab
    /// pick; Escape closes the list, or gives the line back; Enter runs; in
    /// a choice, the arrows step through its options. Says whether it
    /// took it.
    fn form_key(&mut self, i: usize, key: &rune::Key, shift: bool) -> bool {
        let list = self.form_list();
        let Some(form) = &mut self.command_form else {
            return false;
        };
        let open = form.open == Some(i) && !list.is_empty();
        let choice = matches!(
            form.command.args.get(i).map(|a| &a.kind),
            Some(Kind::Choice(_))
        );
        match key {
            rune::Key::Down | rune::Key::Up if open => {
                let n = list.len();
                let step = if *key == rune::Key::Down { 1 } else { n - 1 };
                form.open_at = (form.open_at + step) % n;
                true
            }
            rune::Key::Enter | rune::Key::Tab if open => {
                let at = form.open_at.min(list.len() - 1);
                if let Some(c) = list.get(at).cloned() {
                    form.pick(i, c);
                }
                true
            }
            rune::Key::Down | rune::Key::Up if choice => {
                form.step(i, if *key == rune::Key::Down { 1 } else { -1 });
                true
            }
            rune::Key::Text(t) if choice && t == " " => {
                form.open = Some(i);
                form.open_at = 0;
                true
            }
            rune::Key::Escape => {
                if form.open.is_some() {
                    form.open = None;
                } else {
                    self.cancel_command();
                }
                true
            }
            rune::Key::Enter if !shift => {
                self.run_command();
                true
            }
            _ => false,
        }
    }

    /// The palette, above the line: commands grouped under their bot's
    /// square and name, the one the keyboard is on marked.
    pub(super) fn palette_view(&self) -> Option<El> {
        self.palette_query()?;
        let th = &self.th;
        let (key, channel) = self.rows_for.as_ref()?;
        let state = self.server(key)?.state.as_ref()?;
        let entries = self.palette_entries();
        let loading = self
            .commands
            .as_ref()
            .is_none_or(|l| l.server != *key || l.channel != *channel || l.bots.is_none());
        let mut pop = parts::popover(th)
            .key("chat-command-palette")
            .role("listbox")
            .label(t("chat.command.label"))
            .pin(Some(S5), None, Some(S5), Some(80.0))
            .max_h(360.0)
            .scroll(rune::ScrollSpec::default());
        if entries.is_empty() {
            pop = pop.child(row().px(S3).py(S2).child(parts::small(
                t(if loading {
                    "chat.loading"
                } else {
                    "chat.command.none"
                }),
                th.text_3,
            )));
        }
        let mut last: Option<&str> = None;
        for (i, (bot, command)) in entries.iter().enumerate() {
            if last != Some(bot.as_str()) {
                let name = cut(&state.name_of(bot), 64);
                pop = pop.child(
                    row()
                        .center_y()
                        .gap(S2)
                        .px(S3)
                        .pt(S2)
                        .pb(S1)
                        .child(parts::avatar(
                            Face {
                                user: bot,
                                name: &name,
                                picture: None,
                                size: 18.0,
                                online: true,
                                speaking: false,
                                bot: true,
                            },
                            th,
                        ))
                        .child(parts::small(name.clone(), th.text_2).truncate()),
                );
                last = Some(bot.as_str());
            }
            let args: Vec<&str> = command.args.iter().map(|a| a.name.as_str()).collect();
            let mut item = row()
                .key(format!("chat-command-{i}"))
                .role("option")
                .checked(i == self.palette_at)
                .center_y()
                .gap(S3)
                .min_h(H_ROW)
                .px(S3)
                .radius(RADIUS_S)
                .cursor(Cursor::Pointer)
                .hover_fill(th.fill_hover)
                .child(
                    text(command.name.clone())
                        .font(text_of(FS_M).mono())
                        .color(th.text)
                        .nowrap(),
                );
            if !args.is_empty() {
                item = item.child(parts::small(args.join(" "), th.text_3).nowrap());
            }
            item = item.child(
                parts::small(command.desc.clone(), th.text_3)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            );
            if i == self.palette_at {
                item = item.fill(th.fill_hover);
            }
            pop = pop.child(item.on_press_tx(move |s: &mut Client, tx| s.choose_command(i, tx)));
        }
        Some(pop)
    }

    /// The list open in the form (a member's, a channel's, a choice's),
    /// above the line.
    pub(super) fn form_list_view(&self) -> Option<El> {
        let th = &self.th;
        let form = self.command_form.as_ref()?;
        let i = form.open?;
        let list = self.form_list();
        if list.is_empty() {
            return None;
        }
        let member = matches!(
            form.command.args.get(i).map(|a| &a.kind),
            Some(Kind::Member)
        );
        let mut pop = parts::popover(th)
            .key("chat-command-choices")
            .role("listbox")
            .pin(Some(S5), None, Some(S5), Some(80.0))
            .max_h(360.0)
            .scroll(rune::ScrollSpec::default());
        for (at, (id, label)) in list.into_iter().enumerate() {
            let shown = if member {
                format!("{label}  ·  {}", super::cut_id(&id))
            } else {
                label.clone()
            };
            let mut item =
                parts::menu_item(format!("chat-command-choice-{at}"), None, shown, false, th);
            if at == form.open_at {
                item = item.fill(th.fill_hover);
            }
            pop = pop.child(item.on_press(move |s: &mut Client| {
                if let Some(form) = &mut s.command_form {
                    form.pick(i, (id.clone(), label.clone()));
                }
            }));
        }
        Some(pop)
    }

    /// The form, in place of the line: the bot's square, the command's
    /// name, each argument as a field (needed ones say so), and the button
    /// that runs it.
    pub(super) fn form_view(&self) -> Option<El> {
        let th = &self.th;
        let form = self.command_form.as_ref()?;
        let state = self.server(&form.server)?.state.as_ref()?;
        let name = cut(&state.name_of(&form.bot), 64);
        let mut line = row()
            .key("chat-command-form")
            .flex_wrap()
            .center_y()
            .gap(S2)
            .grow(1.0)
            .min_w(0.0)
            .child(
                parts::avatar(
                    Face {
                        user: &form.bot,
                        name: &name,
                        picture: None,
                        size: 18.0,
                        online: true,
                        speaking: false,
                        bot: true,
                    },
                    th,
                )
                .help(name.clone()),
            )
            .child(
                text(form.command.name.clone())
                    .font(text_of(FS_M).mono())
                    .color(th.text)
                    .nowrap(),
            );
        for (i, (arg, field)) in form.command.args.iter().zip(&form.fields).enumerate() {
            let label = if arg.need {
                tp("chat.command.needed", &[("name", &arg.name)])
            } else {
                arg.name.clone()
            };
            let control = match &arg.kind {
                Kind::Choice(_) => {
                    let shown = field.chosen.as_ref().map_or_else(
                        || {
                            t(if arg.need {
                                "chat.command.choose"
                            } else {
                                "chat.command.none.option"
                            })
                        },
                        |(_, l)| l.clone(),
                    );
                    parts::select(field_key(i), shown, th)
                        .w(180.0)
                        .min_h(H_ICON)
                        .label(label.clone())
                        .on_key(move |s: &mut Client, e: &KeyEvent, _tx| {
                            s.form_key(i, &e.key, e.mods.shift)
                        })
                        .on_press(move |s: &mut Client| {
                            if let Some(form) = &mut s.command_form {
                                form.open = if form.open == Some(i) { None } else { Some(i) };
                                form.open_at = 0;
                            }
                        })
                }
                kind => {
                    let placeholder = match kind {
                        Kind::Member => "@",
                        Kind::Channel => "#",
                        _ => "",
                    };
                    let input = text_input(&field.edit, TEXT_M)
                        .key(field_key(i))
                        .single_line()
                        .color(th.text)
                        .selection_color(th.accent_soft)
                        .placeholder(placeholder, th.text_3)
                        .on_edit(rune::edit_access(move |s: &mut Client| s.form_edit(i)))
                        .on_input_change(move |s: &mut Client, _tx| s.form_typed(i))
                        .on_submit(move |s: &mut Client, _tx| {
                            s.form_key(i, &rune::Key::Enter, false);
                        })
                        .on_input_key(move |s: &mut Client, e: &KeyEvent, _tx| match e.key {
                            rune::Key::Enter => false,
                            _ => s.form_key(i, &e.key, e.mods.shift),
                        });
                    row()
                        .w(if matches!(kind, Kind::Text) {
                            220.0
                        } else {
                            140.0
                        })
                        .h(H_ICON)
                        .px(S2)
                        .center_y()
                        .radius(RADIUS_S)
                        .fill(th.surface)
                        .child(input.grow(1.0).min_w(0.0))
                }
            };
            line = line.child(
                row()
                    .center_y()
                    .gap(S1)
                    .child(parts::small(label, th.text_3).nowrap())
                    .child(control),
            );
        }
        if form.command.args.is_empty() {
            // Something holds the keys for Enter and Escape.
            line = line.child(
                parts::small(form.command.desc.clone(), th.text_2)
                    .key(field_key(0))
                    .focusable(true)
                    .truncate()
                    .min_w(0.0)
                    .on_key(move |s: &mut Client, e: &KeyEvent, _tx| {
                        s.form_key(0, &e.key, e.mods.shift)
                    })
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut Client| s.run_command()),
            );
        }
        let run = parts::icon_btn_c("chat-command-send", "send", th.accent, th)
            .named(tp("chat.command.run", &[("name", &form.command.name)]))
            .on_press(|s: &mut Client| s.run_command());
        Some(
            row()
                .grow(1.0)
                .min_w(0.0)
                .center_y()
                .gap(S2)
                .child(line)
                .child(run),
        )
    }
}

/// A command someone ran in a channel, as one quiet line: their square,
/// "Mia ran deploy Live", the time. Every word plain text.
pub fn quiet_line(m: &super::chat::MsgRow, words: &[String], bot_name: &str, th: &Theme) -> El {
    let (id, author, name, time, full) = (&m.id, &m.author, m.name.as_str(), &m.time, &m.full);
    let (command, args) = match words.split_first() {
        Some((c, rest)) => (c.clone(), rest.join(" ")),
        None => (String::new(), String::new()),
    };
    let template = t("chat.command.ran");
    let mut said = row().center_y().gap(S1).min_w(0.0).shrink();
    for (tag, part) in super::i18n::parts(&template) {
        let filled = super::i18n::fill(
            &part,
            &[("name", name), ("command", &command), ("args", &args)],
        );
        said = said.child(match tag.as_deref() {
            Some("who") => text(filled)
                .font(weight(TEXT_S, MEDIUM))
                .color(th.text_2)
                .nowrap(),
            Some("cmd") => text(filled)
                .font(text_of(FS_S).mono())
                .color(th.text_2)
                .nowrap(),
            _ => parts::small(filled, th.text_3).truncate().min_w(0.0),
        });
    }
    row()
        .key(format!("chat-ran-{id}"))
        .center_y()
        .gap(S4)
        .w_full()
        .min_w(0.0)
        .help(tp("chat.command.for", &[("bot", bot_name)]))
        .child(row().w(36.0).justify_center().child(parts::avatar(
            Face {
                user: author,
                name,
                picture: None,
                size: 18.0,
                online: true,
                speaking: false,
                bot: false,
            },
            th,
        )))
        .child(said)
        .child(
            parts::small(time.clone(), th.text_3)
                .nowrap()
                .help(full.clone()),
        )
}

/// A list of `n` choices for a test of what is offered.
#[cfg(test)]
pub(super) fn declared(bot: &str, list: Vec<Command>) -> Declared {
    Declared {
        bot: bot.into(),
        ts: 1,
        commands: String::new(),
        sig: String::new(),
        list,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use schatter_core::panel::Choosable;

    fn deploy() -> Command {
        Command::new("deploy", "Ships it")
            .arg(
                "target",
                Kind::Choice(vec![
                    Choosable {
                        id: "staging".into(),
                        label: "Staging".into(),
                    },
                    Choosable {
                        id: "live".into(),
                        label: "Live".into(),
                    },
                ]),
                true,
            )
            .arg("who", Kind::Member, false)
    }

    fn roll() -> Command {
        Command::new("roll", "Rolls").arg("sides", Kind::Number, false)
    }

    #[test]
    fn the_palette_offers_what_holds_the_query_starts_first_under_each_bot() {
        let bots = [
            declared("a", vec![deploy(), roll(), Command::new("redo", "Again")]),
            declared("b", vec![Command::new("rollback", "Back")]),
        ];
        let names = |q: &str| {
            offered(&bots, q)
                .into_iter()
                .map(|(b, c)| format!("{b}:{}", c.name))
                .collect::<Vec<_>>()
        };
        assert_eq!(names(""), ["a:deploy", "a:roll", "a:redo", "b:rollback"]);
        assert_eq!(names("ro"), ["a:roll", "b:rollback"]);
        assert_eq!(names("o"), ["a:deploy", "a:roll", "a:redo", "b:rollback"]);
        assert_eq!(names("re"), ["a:redo"]);
        assert!(names("x").is_empty());
    }

    #[test]
    fn what_is_kept_of_an_answer_has_an_end() {
        let mut bots: Vec<Declared> = (0..100)
            .map(|i| declared(&format!("{i:064x}"), vec![roll()]))
            .collect();
        bots.insert(0, declared(&format!("{:064x}", 1), vec![deploy()]));
        bots.push(declared("person", vec![roll()]));
        bots.push(declared("empty", Vec::new()));
        let kept = kept_lists(&bots, |b| b != "person");
        assert_eq!(kept.len(), MAX_BOTS);
        // Each bot once: the first of its lists.
        assert_eq!(kept[0].list[0].name, "deploy");
        assert_eq!(
            kept.iter()
                .filter(|b| b.bot == format!("{:064x}", 1))
                .count(),
            1
        );
        let few = kept_lists(&bots[100..], |b| b != "person");
        assert_eq!(
            few.len(),
            1,
            "a person's list and an empty one are left out"
        );
    }

    #[test]
    fn only_a_slash_and_a_names_start_asks_the_palette() {
        assert_eq!(query_of("/"), Some(""));
        assert_eq!(query_of("/dep"), Some("dep"));
        assert_eq!(query_of("/deploy2"), Some("deploy2"));
        for no in ["", "dep", " /dep", "/Dep", "/dep ", "/de-p", "/über"] {
            assert_eq!(query_of(no), None, "{no}");
        }
        assert_eq!(
            query_of(&format!("/{}", "a".repeat(24))).map(str::len),
            Some(24)
        );
        assert_eq!(query_of(&format!("/{}", "a".repeat(25))), None);
    }

    #[test]
    fn a_run_is_said_with_labels_and_names_where_they_are_known() {
        let mia = "a".repeat(64);
        let run = Run::new("b".repeat(64), "deploy")
            .with("target", Value::Str("live".into()))
            .with("who", Value::Str(mia.clone()));
        let member = |id: &str| (id == mia).then(|| "Mia".to_owned());
        let channel = |_: &str| None;
        let list = [deploy()];
        assert_eq!(
            run_words(&run, &member, &channel, Some(&list)),
            ["deploy", "Live", "Mia"]
        );
        // Without the list: the option by its id, the member still by name.
        assert_eq!(
            run_words(&run, &member, &channel, None),
            ["deploy", "live", "Mia"]
        );
        let rolled = Run::new("b".repeat(64), "roll").with("sides", Value::Number(20.0));
        assert_eq!(run_words(&rolled, &member, &channel, None), ["roll", "20"]);
        let half = Run::new("b".repeat(64), "roll").with("sides", Value::Number(2.5));
        assert_eq!(run_words(&half, &member, &channel, None), ["roll", "2.5"]);
        assert_eq!(
            readable_line(&["deploy".into(), "Live".into()]),
            "/deploy Live"
        );
    }

    #[test]
    fn a_form_builds_its_run_or_says_what_is_missing() {
        let mut form = Form::new("s".into(), "general".into(), "b".repeat(64), deploy());
        // A needed choice starts on nothing.
        assert_eq!(
            form.build(),
            Err(tp("chat.command.missing", &[("name", "target")]))
        );
        form.step(0, 1);
        assert_eq!(
            form.fields[0].chosen.as_ref().map(|c| c.0.as_str()),
            Some("staging")
        );
        form.step(0, 1);
        form.step(0, 1);
        assert_eq!(
            form.fields[0].chosen.as_ref().map(|c| c.0.as_str()),
            Some("staging")
        );
        form.step(0, -1);
        assert_eq!(
            form.fields[0].chosen.as_ref().map(|c| c.0.as_str()),
            Some("live")
        );
        let run = form.build().unwrap();
        assert_eq!(run.choice("target"), Some("live"));
        assert_eq!(run.get("who"), None);
        // A member typed and not chosen is no member.
        form.fields[1].edit.replace_text("Mi");
        assert!(form.build().unwrap().get("who").is_none());
        form.pick(1, ("a".repeat(64), "Mia".into()));
        assert_eq!(
            form.build().unwrap().member("who"),
            Some("a".repeat(64).as_str())
        );
        assert_eq!(form.as_text(), "/deploy Live Mia");
        // A number that is none, or too large.
        let mut rolling = Form::new("s".into(), "general".into(), "b".repeat(64), roll());
        assert!(rolling.build().unwrap().get("sides").is_none());
        for bad in ["six", "1e300", "inf", "NaN", "9007199254740992"] {
            rolling.fields[0].edit.replace_text(bad);
            assert_eq!(
                rolling.build(),
                Err(tp("chat.command.notNumber", &[("name", "sides")])),
                "{bad}"
            );
        }
        rolling.fields[0].edit.replace_text("2,5");
        assert_eq!(rolling.build().unwrap().number("sides"), Some(2.5));
        // A text that breaks the line or runs too long.
        let say = Command::new("say", "Says").arg("words", Kind::Text, true);
        let mut saying = Form::new("s".into(), "general".into(), "b".repeat(64), say);
        for bad in ["\u{202e}evil".to_owned(), "x".repeat(201)] {
            saying.fields[0].edit.replace_text(&bad);
            assert!(saying.build().is_err(), "{bad}");
        }
        saying.fields[0].edit.replace_text("hello there");
        assert_eq!(saying.build().unwrap().text("words"), Some("hello there"));
    }

    #[test]
    fn a_form_and_a_quiet_line_are_drawn() {
        let th = Theme::new(&Look::default(), false);
        let words = ["deploy".to_owned(), "Live".to_owned()];
        let row = super::super::chat::MsgRow::bare("m", "a", "Mia", "me");
        let _ = quiet_line(&row, &words, "Example", &th);
        let odd = super::super::chat::MsgRow::bare("m", "a", "<who>x</who> {command}", "me");
        let _ = quiet_line(&odd, &[], "", &th);
    }
}
