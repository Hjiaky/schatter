//! Commands: the orders a bot declares it takes, and a command as a
//! message runs it (feature `commands`; `docs/design/bots-proposal.md`
//! §15).
//!
//! **A bot** declares its list ([`Command`]s) with
//! [`crate::Handle::set_commands`], which signs it and refuses a list the
//! server would ([`check`]). When someone runs one, the bot receives the
//! message as the message it is; [`Run::of`] gives it a typed view of it,
//! only for a message whose signature held, meant for this bot, naming a
//! command of the list it declared, with arguments that fit it. Then
//! [`Run::text`], [`Run::number`], [`Run::member`], [`Run::channel`] and
//! [`Run::choice`] read an argument by name.
//!
//! **A client** asks for the lists of the bots that may see a place with
//! [`crate::Handle::bot_commands`]; the answer is
//! [`crate::wire::Frame::BotCommands`], whose [`Declared`] entries the
//! session has checked: signed by the bot named, and a list as §15 has it
//! (an entry that is neither is left out). It runs a command with
//! [`crate::Handle::run`]. [`crate::State::command`] says which messages
//! are commands to be drawn as one quiet line: signed, never edited, of a
//! `cmd` in its form, naming a member marked a bot now. Every text here is
//! plain text, never markup or a link.
//!
//! That a member or a channel named in a run exists is checked by the
//! server when the command is sent; here only its form is.

use schatter_proto::command::{
    KEY, KINDS, MAX_ARGS, MAX_COMMANDS, MAX_DESC, MAX_LIST_BYTES, MAX_OPTIONS, MAX_TEXT,
    MIN_OPTIONS, VERSION, valid_name, valid_number,
};
use schatter_proto::panel::{MAX_LABEL, valid_id, valid_text};
use serde::Deserialize;
use serde_json::{Map, Value as Json, json};

use crate::panel::Choosable;
use crate::wire::{MAX_META_BYTES, Message};
use crate::{Error, Result};

/// A command a bot takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    /// 1 to 24 of `a-z`, `0-9`; what follows the `/`.
    pub name: String,
    /// What it does, in at most 100 characters of plain text.
    pub desc: String,
    /// At most 4, names different.
    pub args: Vec<Arg>,
}

/// An argument of a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arg {
    /// 1 to 24 of `a-z`, `0-9`.
    pub name: String,
    pub kind: Kind,
    /// Whether a run has to give it.
    pub need: bool,
}

/// What an argument takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// A line of 1 to 200 characters.
    Text,
    /// A number, at most 2⁵³ − 1 either side of zero.
    Number,
    /// The id of a member.
    Member,
    /// The id of a channel (not a conversation).
    Channel,
    /// The id of one of 2 to 12 options.
    Choice(Vec<Choosable>),
}

impl Kind {
    /// As it is written on the wire.
    pub fn as_str(&self) -> &'static str {
        match self {
            Kind::Text => "text",
            Kind::Number => "number",
            Kind::Member => "member",
            Kind::Channel => "channel",
            Kind::Choice(_) => "choice",
        }
    }
}

impl Command {
    /// A command without arguments.
    pub fn new(name: impl Into<String>, desc: impl Into<String>) -> Self {
        Command {
            name: name.into(),
            desc: desc.into(),
            args: Vec::new(),
        }
    }

    /// Adds an argument.
    pub fn arg(mut self, name: impl Into<String>, kind: Kind, need: bool) -> Self {
        self.args.push(Arg {
            name: name.into(),
            kind,
            need,
        });
        self
    }

    /// The argument named `name`.
    pub fn find(&self, name: &str) -> Option<&Arg> {
        self.args.iter().find(|a| a.name == name)
    }
}

/// A list of commands as signed by its bot, checked: the signature held
/// and the list is one as §15 has it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Declared {
    pub bot: String,
    pub ts: i64,
    /// The list as the bot signed it.
    pub commands: String,
    pub sig: String,
    /// `commands`, read. Not from the server: filled in by the session.
    #[serde(skip)]
    pub list: Vec<Command>,
}

/// Whether a list is one the server takes: at most 20 commands, names
/// different and in their form, descriptions, arguments and options in
/// their bounds.
pub fn check(list: &[Command]) -> Result<()> {
    let invalid = Error::Invalid;
    if list.len() > MAX_COMMANDS {
        return Err(invalid("a list has at most 20 commands"));
    }
    for (at, command) in list.iter().enumerate() {
        if !valid_name(&command.name) || list[..at].iter().any(|c| c.name == command.name) {
            return Err(invalid("the name of a command, or a name twice"));
        }
        if !valid_text(&command.desc, MAX_DESC) {
            return Err(invalid("the description of a command"));
        }
        if command.args.len() > MAX_ARGS {
            return Err(invalid("a command has at most 4 arguments"));
        }
        for (at, arg) in command.args.iter().enumerate() {
            if !valid_name(&arg.name) || command.args[..at].iter().any(|a| a.name == arg.name) {
                return Err(invalid("the name of an argument, or a name twice"));
            }
            if let Kind::Choice(options) = &arg.kind {
                if !(MIN_OPTIONS..=MAX_OPTIONS).contains(&options.len()) {
                    return Err(invalid("a choice has 2 to 12 options"));
                }
                for (at, option) in options.iter().enumerate() {
                    if !valid_id(&option.id)
                        || !valid_text(&option.label, MAX_LABEL)
                        || options[..at].iter().any(|o| o.id == option.id)
                    {
                        return Err(invalid("the id or label of an option, or an id twice"));
                    }
                }
            }
        }
    }
    Ok(())
}

/// The list as it is signed and sent: `{"v":1,"list":[…]}`. Refuses one
/// the server would ([`check`]).
pub fn to_json(list: &[Command]) -> Result<String> {
    check(list)?;
    let commands: Vec<Json> = list
        .iter()
        .map(|c| {
            let mut command = json!({"name": c.name, "desc": c.desc});
            if !c.args.is_empty() {
                let args: Vec<Json> = c
                    .args
                    .iter()
                    .map(|a| {
                        let mut arg = json!({"name": a.name, "kind": a.kind.as_str()});
                        if a.need {
                            arg["need"] = json!(true);
                        }
                        if let Kind::Choice(options) = &a.kind {
                            arg["options"] = options
                                .iter()
                                .map(|o| json!({"id": o.id, "label": o.label}))
                                .collect();
                        }
                        arg
                    })
                    .collect();
                command["args"] = Json::Array(args);
            }
            command
        })
        .collect();
    let text = json!({"v": VERSION, "list": commands}).to_string();
    if text.len() > MAX_LIST_BYTES {
        return Err(Error::Invalid("a list of commands of at most 16 kB"));
    }
    Ok(text)
}

/// The list `commands` holds, read by the rules of §15; `None` if it
/// breaks any.
pub fn read(commands: &str) -> Option<Vec<Command>> {
    if commands.len() > MAX_LIST_BYTES || commands.contains(['\n', '\r']) {
        return None;
    }
    let top: Map<String, Json> = serde_json::from_str(commands).ok()?;
    if !only(&top, &["v", "list"]) || top.get("v").and_then(Json::as_u64) != Some(VERSION) {
        return None;
    }
    let listed = top.get("list")?.as_array()?;
    if listed.len() > MAX_COMMANDS {
        return None;
    }
    let mut list = Vec::with_capacity(listed.len());
    for command in listed {
        let command = command.as_object()?;
        if !only(command, &["name", "desc", "args"]) {
            return None;
        }
        let args = match command.get("args") {
            None => Vec::new(),
            Some(args) => args
                .as_array()
                .filter(|a| a.len() <= MAX_ARGS)?
                .iter()
                .map(read_arg)
                .collect::<Option<Vec<_>>>()?,
        };
        list.push(Command {
            name: name(command.get("name")?)?,
            desc: command
                .get("desc")?
                .as_str()
                .filter(|d| valid_text(d, MAX_DESC))?
                .to_owned(),
            args,
        });
    }
    check(&list).is_ok().then_some(list)
}

fn read_arg(arg: &Json) -> Option<Arg> {
    let arg = arg.as_object()?;
    if !only(arg, &["name", "kind", "need", "options"]) {
        return None;
    }
    let need = match arg.get("need") {
        None => false,
        Some(Json::Bool(need)) => *need,
        Some(_) => return None,
    };
    let kind = arg.get("kind")?.as_str().filter(|k| KINDS.contains(k))?;
    let kind = match (kind, arg.get("options")) {
        ("text", None) => Kind::Text,
        ("number", None) => Kind::Number,
        ("member", None) => Kind::Member,
        ("channel", None) => Kind::Channel,
        ("choice", Some(options)) => Kind::Choice(
            options
                .as_array()
                .filter(|o| (MIN_OPTIONS..=MAX_OPTIONS).contains(&o.len()))?
                .iter()
                .map(|o| {
                    let o = o.as_object()?;
                    if !only(o, &["id", "label"]) {
                        return None;
                    }
                    Some(Choosable {
                        id: o.get("id")?.as_str().filter(|i| valid_id(i))?.to_owned(),
                        label: o
                            .get("label")?
                            .as_str()
                            .filter(|l| valid_text(l, MAX_LABEL))?
                            .to_owned(),
                    })
                })
                .collect::<Option<Vec<_>>>()?,
        ),
        _ => return None,
    };
    Some(Arg {
        name: name(arg.get("name")?)?,
        kind,
        need,
    })
}

/// A value passed to an argument, as the wire has it: a member, a
/// channel, an option and a text are strings, a number is a number.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Str(String),
    Number(f64),
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            Value::Number(_) => None,
        }
    }

    fn to_json(&self) -> Json {
        match self {
            Value::Str(s) => json!(s),
            Value::Number(n) => json!(n),
        }
    }
}

/// A command as a message runs it (`meta.cmd`).
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// The bot it is for.
    pub bot: String,
    /// The command's name.
    pub name: String,
    /// Name and value, at most 4, names different.
    pub args: Vec<(String, Value)>,
}

impl Run {
    pub fn new(bot: impl Into<String>, name: impl Into<String>) -> Self {
        Run {
            bot: bot.into(),
            name: name.into(),
            args: Vec::new(),
        }
    }

    /// Adds an argument.
    pub fn with(mut self, name: impl Into<String>, value: Value) -> Self {
        self.args.push((name.into(), value));
        self
    }

    /// The value given to `name`.
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.args.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }

    /// A `text` argument's value. The same for [`Run::member`] (a user
    /// id), [`Run::channel`] (a channel id) and [`Run::choice`] (an
    /// option's id): after [`Run::of`] each is of the kind declared.
    pub fn text(&self, name: &str) -> Option<&str> {
        self.get(name).and_then(Value::as_str)
    }
    pub fn member(&self, name: &str) -> Option<&str> {
        self.text(name)
    }
    pub fn channel(&self, name: &str) -> Option<&str> {
        self.text(name)
    }
    pub fn choice(&self, name: &str) -> Option<&str> {
        self.text(name)
    }
    pub fn number(&self, name: &str) -> Option<f64> {
        match self.get(name) {
            Some(Value::Number(n)) => Some(*n),
            _ => None,
        }
    }

    /// The run `meta` describes, read for its form alone: `meta` is
    /// `{"cmd": …}` and nothing else, the bot a key, the name a name, at
    /// most 4 arguments of strings and numbers. Whether it fits a list is
    /// [`Run::fits`].
    pub fn read(meta: &str) -> Option<Run> {
        if meta.len() > MAX_META_BYTES {
            return None;
        }
        let meta: Map<String, Json> = serde_json::from_str(meta).ok()?;
        if meta.len() != 1 {
            return None;
        }
        let cmd = meta.get(KEY)?.as_object()?;
        if !only(cmd, &["bot", "name", "args"]) {
            return None;
        }
        let bot = cmd
            .get("bot")?
            .as_str()
            .filter(|b| schatter_proto::is_hex(b, 64))?;
        let given = cmd
            .get("args")?
            .as_object()
            .filter(|a| a.len() <= MAX_ARGS)?;
        let mut args = Vec::with_capacity(given.len());
        for (name, value) in given {
            if !valid_name(name) {
                return None;
            }
            let value = match value {
                Json::String(s) => Value::Str(s.clone()),
                Json::Number(n) => Value::Number(n.as_f64().filter(|n| valid_number(*n))?),
                _ => return None,
            };
            args.push((name.clone(), value));
        }
        Some(Run {
            bot: bot.to_owned(),
            name: self::name(cmd.get("name")?)?,
            args,
        })
    }

    /// Whether this run fits `command`: its name, every argument declared
    /// and of its kind, every needed one there.
    pub fn fits(&self, command: &Command) -> bool {
        if self.name != command.name || self.args.len() > MAX_ARGS {
            return false;
        }
        let given = self.args.iter().enumerate().all(|(at, (name, value))| {
            let Some(arg) = command.find(name) else {
                return false;
            };
            if self.args[..at].iter().any(|(n, _)| n == name) {
                return false;
            }
            match (&arg.kind, value) {
                (Kind::Text, Value::Str(t)) => valid_text(t, MAX_TEXT),
                (Kind::Number, Value::Number(n)) => valid_number(*n),
                (Kind::Member, Value::Str(id)) => schatter_proto::is_hex(id, 64),
                (Kind::Channel, Value::Str(id)) => {
                    !id.is_empty() && id.len() <= 64 && !id.contains(['\n', '\r'])
                }
                (Kind::Choice(options), Value::Str(id)) => options.iter().any(|o| &o.id == id),
                _ => false,
            }
        });
        given
            && command
                .args
                .iter()
                .filter(|a| a.need)
                .all(|a| self.get(&a.name).is_some())
    }

    /// The run of `m` for the bot `me`, typed by the list it declared:
    /// only when the signature held, the message was never edited (a
    /// command cannot be), its `meta` is a run meant for `me`, and the run
    /// fits one of `declared`.
    pub fn of(m: &Message, me: &str, declared: &[Command]) -> Option<Run> {
        if !m.verified || m.edit.is_some() {
            return None;
        }
        let run = Run::read(m.meta.as_deref()?)?;
        if run.bot != me {
            return None;
        }
        let command = declared.iter().find(|c| c.name == run.name)?;
        run.fits(command).then_some(run)
    }

    /// `meta` that carries this run and nothing else: `{"cmd":{…}}`.
    /// Refuses one the server would not take in any list.
    pub fn to_meta(&self) -> Result<String> {
        let invalid = Error::Invalid;
        if !schatter_proto::is_hex(&self.bot, 64) || !valid_name(&self.name) {
            return Err(invalid("a command names a bot by key and itself by a name"));
        }
        if self.args.len() > MAX_ARGS {
            return Err(invalid("a command has at most 4 arguments"));
        }
        let mut args = Map::new();
        for (name, value) in &self.args {
            let fine = valid_name(name)
                && match value {
                    Value::Str(s) => !s.is_empty() && !s.contains(['\n', '\r']),
                    Value::Number(n) => valid_number(*n),
                };
            if !fine || args.insert(name.clone(), value.to_json()).is_some() {
                return Err(invalid("an argument of a command"));
            }
        }
        let mut meta = Map::new();
        meta.insert(
            KEY.to_owned(),
            json!({"bot": self.bot, "name": self.name, "args": args}),
        );
        Ok(Json::Object(meta).to_string())
    }
}

/// The command of `m`, to be drawn as one: its signature held, it was
/// never edited, its `meta` is a run in its form, and the bot it names is
/// marked a bot now (`bot_is_bot`, from the members as the server last
/// listed them). [`crate::State::command`] asks this with what it knows.
pub fn of(m: &Message, bot_is_bot: impl Fn(&str) -> bool) -> Option<Run> {
    if !m.verified || m.edit.is_some() || m.content.trim().is_empty() {
        return None;
    }
    let run = Run::read(m.meta.as_deref()?)?;
    bot_is_bot(&run.bot).then_some(run)
}

fn only(map: &Map<String, Json>, keys: &[&str]) -> bool {
    map.keys().all(|key| keys.contains(&key.as_str()))
}

fn name(value: &Json) -> Option<String> {
    value.as_str().filter(|n| valid_name(n)).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list() -> Vec<Command> {
        vec![
            Command::new("deploy", "Deploy a branch")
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
                .arg("who", Kind::Member, false),
            Command::new("ping", "Say pong"),
        ]
    }

    #[test]
    fn what_is_built_is_read_back_the_same() {
        let json = to_json(&list()).unwrap();
        assert_eq!(read(&json), Some(list()));
        assert_eq!(read(&to_json(&[]).unwrap()), Some(vec![]));
    }

    #[test]
    fn a_list_the_server_would_refuse_is_not_sent() {
        assert!(to_json(&[Command::new("Ping", "x")]).is_err());
        assert!(to_json(&[Command::new("ping", "")]).is_err());
        assert!(to_json(&[Command::new("a", "x"), Command::new("a", "y")]).is_err());
        let five = (0..5).fold(Command::new("a", "x"), |c, i| {
            c.arg(format!("a{i}"), Kind::Text, false)
        });
        assert!(to_json(&[five]).is_err());
        let many: Vec<Command> = (0..21)
            .map(|i| Command::new(format!("c{i}"), "x"))
            .collect();
        assert!(to_json(&many).is_err());
        assert!(to_json(&[Command::new("a", "x").arg("b", Kind::Choice(vec![]), true)]).is_err());
    }

    #[test]
    fn a_run_is_typed_only_when_it_fits_what_was_declared() {
        let me = "a".repeat(64);
        let run = Run::new(&me, "deploy")
            .with("target", Value::Str("live".into()))
            .with("who", Value::Str("b".repeat(64)));
        let meta = run.to_meta().unwrap();
        let read = Run::read(&meta).unwrap();
        assert!(read.fits(&list()[0]));
        assert_eq!(read.choice("target"), Some("live"));
        assert!(!Run::new(&me, "deploy").fits(&list()[0]));
        assert!(
            !Run::new(&me, "deploy")
                .with("target", Value::Str("moon".into()))
                .fits(&list()[0])
        );
        assert!(
            !Run::new(&me, "deploy")
                .with("target", Value::Number(1.0))
                .fits(&list()[0])
        );
        assert!(Run::read(r#"{"cmd":{"bot":"x","name":"a","args":{}}}"#).is_none());
        let with_more = format!(r#"{{"cmd":{{"bot":"{me}","name":"a","args":{{}}}},"at":[]}}"#);
        assert!(Run::read(&with_more).is_none());
        let nested = format!(r#"{{"cmd":{{"bot":"{me}","name":"a","args":{{"x":[1]}}}}}}"#);
        assert!(Run::read(&nested).is_none());
    }
}
