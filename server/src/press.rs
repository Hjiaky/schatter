//! Presses of a bot's panel (feature `press`; `docs/design/bots-proposal.md`
//! §13). A press is passed on to the bot's connections and nothing of it is
//! kept; what may be pressed is read here from the `meta` the server
//! stored with the message, never from what the presser says.

use schatter_proto::panel::KEY;
use serde_json::Value;

/// Whether `button` names something one can press in the panel of a
/// message whose stored `meta` this is: a button, or an option of a
/// choice (a choice itself is not pressed, its options are). A `meta`
/// whose panel is not sound as the server checks panels holds nothing to
/// press.
pub fn pressable(meta: &str, button: &str) -> bool {
    let Ok(Value::Object(meta)) = serde_json::from_str::<Value>(meta) else {
        return false;
    };
    let Some(ui) = meta.get(KEY) else {
        return false;
    };
    if !crate::panel::valid(ui) {
        return false;
    }
    let ids = |list: Option<&Value>| -> bool {
        list.and_then(Value::as_array).is_some_and(|items| {
            items
                .iter()
                .any(|item| item.get("id").and_then(Value::as_str) == Some(button))
        })
    };
    ui.get("blocks")
        .and_then(Value::as_array)
        .is_some_and(|blocks| {
            blocks
                .iter()
                .any(|block| match block.get("k").and_then(Value::as_str) {
                    Some("buttons") => ids(block.get("items")),
                    Some("choice") => ids(block.get("options")),
                    _ => false,
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const META: &str = r#"{"ui":{"v":1,"blocks":[
        {"k":"fields","rows":[["Who","me"]]},
        {"k":"buttons","items":[{"id":"again","label":"Again"},{"id":"stop","label":"Stop","tone":"danger"}]},
        {"k":"choice","id":"size","label":"Size","options":[{"id":"small","label":"Small"},{"id":"large","label":"Large"}]}
    ]},"re":"x"}"#;

    #[test]
    fn buttons_and_options_are_pressed_and_nothing_else() {
        for id in ["again", "stop", "small", "large"] {
            assert!(pressable(META, id), "{id}");
        }
        for id in ["size", "Who", "fields", "", "x", "v"] {
            assert!(!pressable(META, id), "{id}");
        }
    }

    #[test]
    fn what_is_no_sound_panel_holds_nothing_to_press() {
        assert!(!pressable("", "again"));
        assert!(!pressable("[]", "again"));
        assert!(!pressable(r#"{"re":"x"}"#, "again"));
        assert!(!pressable(
            r#"{"ui":{"v":2,"blocks":[{"k":"buttons","items":[{"id":"again","label":"A"}]}]}}"#,
            "again"
        ));
        assert!(!pressable(
            r#"{"ui":{"v":1,"blocks":[{"k":"buttons","items":[{"id":"again","label":"A","x":1}]}]}}"#,
            "again"
        ));
        assert!(pressable(
            r#"{"ui":{"v":1,"blocks":[{"k":"buttons","items":[{"id":"again","label":"A"}]}]}}"#,
            "again"
        ));
    }
}
