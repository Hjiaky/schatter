//! What a bot's commands may be (feature `commands`;
//! `docs/design/bots-proposal.md` §15). The server refuses a list or a run
//! that breaks any of these, and a client offers and draws none that does,
//! so both take the numbers and the rule for a name from here. A text (a
//! description, a text argument) and an option (id and label) follow the
//! rules of a panel: [`crate::panel::valid_text`], [`crate::panel::valid_id`].
//!
//! ```text
//! {"v": 1, "list": [{"name": name, "desc": text, "args"?: [arg, …]}, …]}
//! arg: {"name": name, "kind": "text"|"number"|"member"|"channel"|"choice",
//!       "need"?: bool, "options"?: [{"id": id, "label": label}, …]}
//! meta of a run: {"cmd": {"bot": user, "name": name, "args": {name: value}}}
//! ```

/// The key of `meta` a run stands under.
pub const KEY: &str = "cmd";
/// The only `v` of a list there is.
pub const VERSION: u64 = 1;

/// Bytes of a list as it is signed and stored.
pub const MAX_LIST_BYTES: usize = 16 * 1024;
/// Commands in one list.
pub const MAX_COMMANDS: usize = 20;
/// Bytes of the name of a command or an argument: at least one.
pub const MAX_NAME: usize = 24;
/// Characters of a command's description: at least one.
pub const MAX_DESC: usize = 100;
/// Arguments of one command.
pub const MAX_ARGS: usize = 4;
/// Options of a `choice` argument.
pub const MIN_OPTIONS: usize = 2;
pub const MAX_OPTIONS: usize = 12;
/// Characters of a `text` argument's value: at least one.
pub const MAX_TEXT: usize = 200;
/// The largest a `number` argument may be either side of zero: the
/// largest integer every JSON reader here holds exactly.
pub const MAX_NUMBER: f64 = 9_007_199_254_740_991.0;
/// Bots one answer to `bot_commands` lists.
pub const MAX_BOTS: usize = 16;

/// The kinds an argument may be of.
pub const KINDS: [&str; 5] = ["text", "number", "member", "channel", "choice"];

/// A name of a command or an argument: 1 to [`MAX_NAME`] of `a-z`, `0-9`.
pub fn valid_name(name: &str) -> bool {
    (1..=MAX_NAME).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// A value of a `number` argument: finite and within [`MAX_NUMBER`].
pub fn valid_number(n: f64) -> bool {
    n.is_finite() && n.abs() <= MAX_NUMBER
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_numbers_are_held_to_their_form() {
        assert!(valid_name("deploy"));
        assert!(valid_name("a1"));
        assert!(valid_name(&"a".repeat(MAX_NAME)));
        for name in ["", "Deploy", "a-b", "a_b", "a b", "ä", "/x"] {
            assert!(!valid_name(name), "{name}");
        }
        assert!(!valid_name(&"a".repeat(MAX_NAME + 1)));
        assert!(valid_number(0.5));
        assert!(valid_number(-MAX_NUMBER));
        assert!(!valid_number(MAX_NUMBER * 2.0));
        assert!(!valid_number(f64::NAN));
        assert!(!valid_number(f64::INFINITY));
    }
}
