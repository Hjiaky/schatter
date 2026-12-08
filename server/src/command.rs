//! A bot's commands (feature `commands`): the list a bot declares, and a
//! command as a message runs it (`meta.cmd`), checked here against
//! `docs/design/bots-proposal.md` §15. A list is stored and passed on byte
//! for byte as the bot signed it; a run is a message like any other.
//!
//! What only the database knows (whether the bot is one now and may see
//! the place, whether a member or a channel named in a run exists and may
//! be seen by the sender) is decided where the request is (`ws.rs`).

use schatter_proto::command::{
    KINDS, MAX_ARGS, MAX_COMMANDS, MAX_DESC, MAX_LIST_BYTES, MAX_OPTIONS, MAX_TEXT, MIN_OPTIONS,
    VERSION, valid_name, valid_number,
};
use schatter_proto::panel::{MAX_LABEL, valid_id, valid_text};
use serde_json::{Map, Value};

/// A declared argument, as far as a run is checked against it.
#[derive(Debug, Clone, PartialEq)]
pub struct Arg {
    pub name: String,
    pub kind: Kind,
    pub need: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Text,
    Number,
    Member,
    Channel,
    /// The ids of its options.
    Choice(Vec<String>),
}

/// A declared command.
#[derive(Debug, Clone, PartialEq)]
pub struct Command {
    pub name: String,
    pub args: Vec<Arg>,
}

/// The commands of a list as §15 has it, or `None` if it breaks any rule.
/// An empty list is a list.
pub fn read_list(commands: &str) -> Option<Vec<Command>> {
    if commands.len() > MAX_LIST_BYTES || !crate::auth::one_line(commands) {
        return None;
    }
    let top: Map<String, Value> = serde_json::from_str(commands).ok()?;
    if !only(&top, &["v", "list"]) || top.get("v").and_then(Value::as_u64) != Some(VERSION) {
        return None;
    }
    let list = top.get("list")?.as_array()?;
    if list.len() > MAX_COMMANDS {
        return None;
    }
    let mut out: Vec<Command> = Vec::with_capacity(list.len());
    for command in list {
        let command = command.as_object()?;
        if !only(command, &["name", "desc", "args"]) {
            return None;
        }
        let name = name(command.get("name"))?;
        if out.iter().any(|c| c.name == name) {
            return None;
        }
        if !command
            .get("desc")
            .and_then(Value::as_str)
            .is_some_and(|d| valid_text(d, MAX_DESC))
        {
            return None;
        }
        let args = match command.get("args") {
            None => Vec::new(),
            Some(args) => {
                let args = args.as_array().filter(|a| a.len() <= MAX_ARGS)?;
                let mut read: Vec<Arg> = Vec::with_capacity(args.len());
                for arg in args {
                    let arg = read_arg(arg)?;
                    if read.iter().any(|a| a.name == arg.name) {
                        return None;
                    }
                    read.push(arg);
                }
                read
            }
        };
        out.push(Command { name, args });
    }
    Some(out)
}

fn read_arg(arg: &Value) -> Option<Arg> {
    let arg = arg.as_object()?;
    if !only(arg, &["name", "kind", "need", "options"]) {
        return None;
    }
    let name = name(arg.get("name"))?;
    let need = match arg.get("need") {
        None => false,
        Some(Value::Bool(need)) => *need,
        Some(_) => return None,
    };
    let kind = arg.get("kind")?.as_str().filter(|k| KINDS.contains(k))?;
    let options = arg.get("options");
    let kind = match (kind, options) {
        ("text", None) => Kind::Text,
        ("number", None) => Kind::Number,
        ("member", None) => Kind::Member,
        ("channel", None) => Kind::Channel,
        ("choice", Some(options)) => {
            let options = options
                .as_array()
                .filter(|o| (MIN_OPTIONS..=MAX_OPTIONS).contains(&o.len()))?;
            let mut ids: Vec<String> = Vec::with_capacity(options.len());
            for option in options {
                let option = option.as_object()?;
                let id = option.get("id").and_then(Value::as_str)?;
                let label = option.get("label").and_then(Value::as_str)?;
                if !only(option, &["id", "label"])
                    || !valid_id(id)
                    || !valid_text(label, MAX_LABEL)
                    || ids.iter().any(|other| other == id)
                {
                    return None;
                }
                ids.push(id.to_owned());
            }
            Kind::Choice(ids)
        }
        _ => return None,
    };
    Some(Arg { name, kind, need })
}

/// What a run says before the database is asked: its form.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub bot: String,
    pub name: String,
    /// Name and value, in the order they came; names differ.
    pub args: Vec<(String, Value)>,
}

/// `cmd` read for its form alone, or `None`.
pub fn read_run(cmd: &Value) -> Option<Run> {
    let cmd = cmd.as_object()?;
    if !only(cmd, &["bot", "name", "args"]) {
        return None;
    }
    let bot = cmd
        .get("bot")
        .and_then(Value::as_str)
        .filter(|b| crate::auth::is_hex(b, 64))?;
    let name = name(cmd.get("name"))?;
    let args = cmd
        .get("args")?
        .as_object()
        .filter(|a| a.len() <= MAX_ARGS)?;
    if !args.keys().all(|k| valid_name(k)) {
        return None;
    }
    Some(Run {
        bot: bot.to_owned(),
        name,
        args: args.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
    })
}

/// What of a run the database has to say yes to: the members and the
/// channels it names.
#[derive(Debug, Default, PartialEq)]
pub struct Named {
    pub members: Vec<String>,
    pub channels: Vec<String>,
}

/// Whether `run` fits `command`: every argument declared, every needed
/// one there, each value of its kind. Returns the members and channels it
/// names, which the caller holds against the database.
pub fn fits(run: &Run, command: &Command) -> Option<Named> {
    let mut named = Named::default();
    for (name, value) in &run.args {
        let arg = command.args.iter().find(|a| &a.name == name)?;
        let fine = match &arg.kind {
            Kind::Text => value.as_str().is_some_and(|t| valid_text(t, MAX_TEXT)),
            Kind::Number => value.as_f64().is_some_and(valid_number),
            Kind::Member => match value.as_str() {
                Some(id) if crate::auth::is_hex(id, 64) => {
                    named.members.push(id.to_owned());
                    true
                }
                _ => false,
            },
            Kind::Channel => match value.as_str() {
                Some(id) if (1..=64).contains(&id.len()) => {
                    named.channels.push(id.to_owned());
                    true
                }
                _ => false,
            },
            Kind::Choice(ids) => value.as_str().is_some_and(|v| ids.iter().any(|i| i == v)),
        };
        if !fine {
            return None;
        }
    }
    let needed = command
        .args
        .iter()
        .filter(|a| a.need)
        .all(|a| run.args.iter().any(|(name, _)| name == &a.name));
    needed.then_some(named)
}

fn only(map: &Map<String, Value>, keys: &[&str]) -> bool {
    map.keys().all(|key| keys.contains(&key.as_str()))
}

fn name(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|n| valid_name(n))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn full() -> Value {
        json!({"v": 1, "list": [
            {"name": "deploy", "desc": "Deploy a branch", "args": [
                {"name": "target", "kind": "choice", "need": true, "options": [
                    {"id": "staging", "label": "Staging"}, {"id": "live", "label": "Live"}]},
                {"name": "who", "kind": "member"},
                {"name": "n", "kind": "number", "need": false},
                {"name": "note", "kind": "text"},
            ]},
            {"name": "ping", "desc": "Say pong"},
        ]})
    }

    #[test]
    fn a_list_as_written_down_is_read() {
        let list = read_list(&full().to_string()).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].args.len(), 4);
        assert!(read_list(r#"{"v":1,"list":[]}"#).unwrap().is_empty());
    }

    #[test]
    fn whatever_is_not_written_down_is_refused() {
        let broken = |change: &dyn Fn(&mut Value)| {
            let mut list = full();
            change(&mut list);
            read_list(&list.to_string()).is_none()
        };
        assert!(broken(&|l| l["v"] = json!(2)));
        assert!(broken(&|l| l["x"] = json!(1)));
        assert!(broken(&|l| l["list"][0]["x"] = json!(1)));
        assert!(broken(&|l| l["list"][1]["name"] = json!("deploy")));
        assert!(broken(&|l| l["list"][1]["name"] = json!("Ping")));
        assert!(broken(&|l| l["list"][1]["name"] = json!("a".repeat(25))));
        assert!(broken(&|l| l["list"][1]["desc"] = json!("")));
        assert!(broken(&|l| l["list"][1]["desc"] = json!("a".repeat(101))));
        assert!(broken(&|l| l["list"][1]["desc"] = json!("a\nb")));
        assert!(broken(&|l| l["list"][0]["args"][1]["kind"] = json!("role")));
        assert!(broken(
            &|l| l["list"][0]["args"][1]["name"] = json!("target")
        ));
        assert!(broken(&|l| l["list"][0]["args"][1]["need"] = json!(1)));
        assert!(broken(&|l| l["list"][0]["args"][1]["options"] = json!([])));
        assert!(broken(&|l| {
            l["list"][0]["args"][0]["options"][1]["id"] = json!("staging")
        }));
        assert!(broken(&|l| {
            l["list"][0]["args"][0]["options"]
                .as_array_mut()
                .unwrap()
                .pop();
        }));
        assert!(broken(&|l| {
            l["list"][0]["args"]
                .as_array_mut()
                .unwrap()
                .push(json!({"name": "five", "kind": "text"}))
        }));
        assert!(broken(&|l| {
            let one = l["list"][1].clone();
            let list = l["list"].as_array_mut().unwrap();
            list.clear();
            for i in 0..=MAX_COMMANDS {
                let mut c = one.clone();
                c["name"] = json!(format!("c{i}"));
                list.push(c);
            }
        }));
    }

    #[test]
    fn a_run_fits_its_command_or_not() {
        let list = read_list(&full().to_string()).unwrap();
        let run = |cmd: Value| read_run(&cmd).and_then(|r| fits(&r, &list[0]));
        let who = "a".repeat(64);
        let named = run(json!({"bot": who, "name": "deploy",
            "args": {"target": "staging", "who": who, "n": 3, "note": "now"}}))
        .unwrap();
        assert_eq!(named.members, vec![who.clone()]);
        assert!(run(json!({"bot": who, "name": "deploy", "args": {}})).is_none());
        assert!(run(json!({"bot": who, "name": "deploy", "args": {"target": "moon"}})).is_none());
        assert!(
            run(json!({"bot": who, "name": "deploy", "args": {"target": "live", "n": "3"}}))
                .is_none()
        );
        assert!(
            run(json!({"bot": who, "name": "deploy", "args": {"target": "live", "x": 1}}))
                .is_none()
        );
        assert!(
            run(json!({"bot": who, "name": "deploy", "args": {"target": "live", "n": 1e300}}))
                .is_none()
        );
        assert!(read_run(&json!({"bot": "B", "name": "deploy", "args": {}})).is_none());
        assert!(read_run(&json!({"bot": who, "name": "deploy"})).is_none());
        assert!(read_run(&json!({"bot": who, "name": "deploy", "args": {}, "x": 1})).is_none());
    }
}
