//! The bot's commands (feature `commands`): two of them, declared as soon
//! as the bot is marked, and answered with a panel.
//!
//! - `/deploy target:<staging|live> who:<member>`: a list to choose from,
//!   which is needed, and a member, which is not. It deploys nothing.
//! - `/roll sides:<number>`: rolls a die, of six sides unless told.

use schatter_core::command::{Command, Kind, Run};
use schatter_core::panel::{Choosable, Status};
use schatter_core::wire::Message;
use schatter_core::{Handle, Panel, State};

/// What the bot declares.
pub fn list() -> Vec<Command> {
    let option = |id: &str, label: &str| Choosable {
        id: id.to_owned(),
        label: label.to_owned(),
    };
    vec![
        Command::new("deploy", "Pretend to deploy, and say so")
            .arg(
                "target",
                Kind::Choice(vec![option("staging", "Staging"), option("live", "Live")]),
                true,
            )
            .arg("who", Kind::Member, false),
        Command::new("roll", "Roll a die").arg("sides", Kind::Number, false),
    ]
}

/// The run of `m`, if it is one of this bot's commands that fits.
pub fn run_of(m: &Message, me: &str) -> Option<Run> {
    Run::of(m, me, &list())
}

/// Answers a run with a message that carries a panel.
pub async fn answer(handle: &Handle, state: &State, m: &Message, run: &Run) {
    let asker = state.name_of(&m.author);
    let (text, panel) = match run.name.as_str() {
        "deploy" => {
            let target = match run.choice("target") {
                Some("live") => "Live",
                _ => "Staging",
            };
            let who = run
                .member("who")
                .map_or(asker.clone(), |id| state.name_of(id));
            (
                format!("Deployed to {target} for {who} (not really)."),
                Panel::new()
                    .fields([("Target", target), ("For", who.as_str())])
                    .status(Status::Done, "Deployed (not really)"),
            )
        }
        _ => {
            let sides = run
                .number("sides")
                .unwrap_or(6.0)
                .clamp(2.0, 1000.0)
                .trunc() as u64;
            // A die that does not need to be fair: the message's own id.
            let rolled = m.id.bytes().fold(7u64, |acc, b| {
                acc.wrapping_mul(31).wrapping_add(u64::from(b))
            }) % sides
                + 1;
            let (sides, rolled) = (sides.to_string(), rolled.to_string());
            (
                format!("{asker} rolled {rolled} of {sides}."),
                Panel::new()
                    .fields([("Sides", sides.as_str()), ("Rolled", rolled.as_str())])
                    .status(Status::Done, "Rolled"),
            )
        }
    };
    if let Err(why) = handle.say_panel(&m.channel, &text, &panel).await {
        eprintln!("could not answer /{}: {why}", run.name);
    }
}

/// Declares the commands, once the bot is marked.
pub async fn declare(handle: &Handle) {
    if let Err(why) = handle.set_commands(&list()).await {
        eprintln!("could not declare the commands: {why}");
    }
}
