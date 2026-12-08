//! A panel in a message's `meta` (`ui`, feature `panel`): checked here
//! against `docs/design/bots-proposal.md` §12 (and §14.1, the `progress`
//! block of feature `progress`), and otherwise stored and
//! passed on byte for byte with the rest of `meta`, as its author signed it.
//!
//! The server is stricter than a client has to be: a kind it does not know
//! is refused, so that no honest client is handed a panel it must repair.
//! Whether the author may send one at all (marked a bot, now) is decided
//! where the message is (`ws.rs`).

use schatter_proto::panel::{
    MAX_BLOCKS, MAX_BUTTON_BLOCKS, MAX_BUTTONS, MAX_CHOICE_BLOCKS, MAX_LABEL, MAX_OPTIONS,
    MAX_PROGRESS_BLOCKS, MAX_ROWS, MAX_VALUE, MIN_OPTIONS, STATES, TONE_DANGER, VERSION, valid_id,
    valid_progress, valid_text,
};
use serde_json::{Map, Value};

/// Whether `ui` is a panel as §12 has it: every key named, every count and
/// length within its bounds, every id of the panel different.
pub fn valid(ui: &Value) -> bool {
    let Some(ui) = ui.as_object() else {
        return false;
    };
    if !only(ui, &["v", "blocks"]) || ui.get("v").and_then(Value::as_u64) != Some(VERSION) {
        return false;
    }
    let Some(blocks) = list(ui.get("blocks"), 1, MAX_BLOCKS) else {
        return false;
    };
    let mut ids: Vec<&str> = Vec::new();
    let (mut buttons, mut choices, mut progress) = (0usize, 0usize, 0usize);
    for block in blocks {
        let Some(block) = block.as_object() else {
            return false;
        };
        let fits = match block.get("k").and_then(Value::as_str) {
            Some("fields") => fields(block),
            Some("status") => status(block),
            Some("buttons") => {
                buttons = buttons.saturating_add(1);
                buttons <= MAX_BUTTON_BLOCKS && button_items(block, &mut ids)
            }
            Some("choice") => {
                choices = choices.saturating_add(1);
                choices <= MAX_CHOICE_BLOCKS && choice(block, &mut ids)
            }
            Some("progress") => {
                progress = progress.saturating_add(1);
                progress <= MAX_PROGRESS_BLOCKS && progress_block(block)
            }
            _ => false,
        };
        if !fits {
            return false;
        }
    }
    // At most 2 × 5 + 2 × 13 ids: comparing each with each is cheap.
    ids.iter().enumerate().all(|(at, id)| {
        !ids.iter()
            .skip(at.saturating_add(1))
            .any(|other| other == id)
    })
}

fn fields(block: &Map<String, Value>) -> bool {
    only(block, &["k", "rows"])
        && list(block.get("rows"), 1, MAX_ROWS).is_some_and(|rows| {
            rows.iter()
                .all(|row| match row.as_array().map(Vec::as_slice) {
                    Some([label, value]) => {
                        text(Some(label), MAX_LABEL) && text(Some(value), MAX_VALUE)
                    }
                    _ => false,
                })
        })
}

fn status(block: &Map<String, Value>) -> bool {
    only(block, &["k", "state", "text"])
        && block
            .get("state")
            .and_then(Value::as_str)
            .is_some_and(|state| STATES.contains(&state))
        && text(block.get("text"), MAX_VALUE)
}

fn button_items<'a>(block: &'a Map<String, Value>, ids: &mut Vec<&'a str>) -> bool {
    only(block, &["k", "items"])
        && list(block.get("items"), 1, MAX_BUTTONS).is_some_and(|items| {
            items.iter().all(|item| {
                let Some(item) = item.as_object() else {
                    return false;
                };
                only(item, &["id", "label", "tone"])
                    && id(item.get("id"), ids)
                    && text(item.get("label"), MAX_LABEL)
                    && item
                        .get("tone")
                        .is_none_or(|tone| tone.as_str() == Some(TONE_DANGER))
            })
        })
}

fn choice<'a>(block: &'a Map<String, Value>, ids: &mut Vec<&'a str>) -> bool {
    only(block, &["k", "id", "label", "options"])
        && id(block.get("id"), ids)
        && text(block.get("label"), MAX_LABEL)
        && list(block.get("options"), MIN_OPTIONS, MAX_OPTIONS).is_some_and(|options| {
            options.iter().all(|option| {
                let Some(option) = option.as_object() else {
                    return false;
                };
                only(option, &["id", "label"])
                    && id(option.get("id"), ids)
                    && text(option.get("label"), MAX_LABEL)
            })
        })
}

/// `{"k": "progress", "at": n, "of": n, "since"?: ts}`: whole seconds,
/// `at` within `of`, `of` within a day, `since` a time as the server writes
/// one. A number with a fraction or a sign is no whole second.
fn progress_block(block: &Map<String, Value>) -> bool {
    let since = match block.get("since") {
        None => None,
        Some(since) => match since.as_i64() {
            Some(since) => Some(since),
            None => return false,
        },
    };
    only(block, &["k", "at", "of", "since"])
        && match (
            block.get("at").and_then(Value::as_u64),
            block.get("of").and_then(Value::as_u64),
        ) {
            (Some(at), Some(of)) => valid_progress(at, of, since),
            _ => false,
        }
}

/// No key but these.
fn only(map: &Map<String, Value>, keys: &[&str]) -> bool {
    map.keys().all(|key| keys.contains(&key.as_str()))
}

/// A list of `min` to `max` entries.
fn list(value: Option<&Value>, min: usize, max: usize) -> Option<&Vec<Value>> {
    value
        .and_then(Value::as_array)
        .filter(|items| (min..=max).contains(&items.len()))
}

fn text(value: Option<&Value>, max: usize) -> bool {
    value
        .and_then(Value::as_str)
        .is_some_and(|text| valid_text(text, max))
}

/// An id, noted to be held against the panel's others.
fn id<'a>(value: Option<&'a Value>, ids: &mut Vec<&'a str>) -> bool {
    match value.and_then(Value::as_str) {
        Some(id) if valid_id(id) => {
            ids.push(id);
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn full() -> Value {
        json!({"v": 1, "blocks": [
            {"k": "fields", "rows": [["Branch", "main"], ["Took", "3 min"]]},
            {"k": "status", "state": "busy", "text": "Building"},
            {"k": "buttons", "items": [{"id": "retry", "label": "Retry"},
                                       {"id": "stop", "label": "Stop", "tone": "danger"}]},
            {"k": "choice", "id": "target", "label": "Target",
             "options": [{"id": "linux", "label": "Linux"}, {"id": "mac", "label": "Mac"}]},
            {"k": "progress", "at": 30, "of": 200, "since": 1_765_000_000_000_i64},
        ]})
    }

    #[test]
    fn a_panel_as_written_down_is_taken() {
        assert!(valid(&full()));
        assert!(valid(
            &json!({"v": 1, "blocks": [{"k": "status", "state": "done", "text": "ok"}]})
        ));
    }

    #[test]
    fn whatever_is_not_written_down_is_refused() {
        let broken = |change: &dyn Fn(&mut Value)| {
            let mut ui = full();
            change(&mut ui);
            valid(&ui)
        };
        assert!(!broken(&|ui| ui["v"] = json!(2)));
        assert!(!broken(&|ui| ui["v"] = json!(1.0)));
        assert!(!broken(&|ui| ui["v"] = json!("1")));
        assert!(!broken(&|ui| ui["x"] = json!(1)));
        assert!(!broken(&|ui| ui["blocks"] = json!([])));
        assert!(!broken(&|ui| ui["blocks"][0]["k"] = json!("later")));
        assert!(!broken(&|ui| ui["blocks"][0]["k"] = json!("progress")));
        assert!(!broken(&|ui| ui["blocks"][0]["x"] = json!(1)));
        assert!(!broken(&|ui| ui["blocks"][0]["rows"][0] = json!(["a"])));
        assert!(!broken(
            &|ui| ui["blocks"][0]["rows"][0] = json!(["a", "b", "c"])
        ));
        assert!(!broken(&|ui| ui["blocks"][0]["rows"][0][1] = json!(7)));
        assert!(!broken(&|ui| ui["blocks"][1]["state"] = json!("asleep")));
        assert!(!broken(&|ui| ui["blocks"][1]["text"] = json!(" ")));
        assert!(!broken(
            &|ui| ui["blocks"][2]["items"][0]["tone"] = json!("accent")
        ));
        assert!(!broken(
            &|ui| ui["blocks"][2]["items"][0]["tone"] = Value::Null
        ));
        assert!(!broken(
            &|ui| ui["blocks"][2]["items"][0]["id"] = json!("Retry")
        ));
        assert!(!broken(
            &|ui| ui["blocks"][2]["items"][1]["id"] = json!("retry")
        ));
        assert!(!broken(&|ui| ui["blocks"][3]["id"] = json!("stop")));
        assert!(!broken(
            &|ui| ui["blocks"][3]["options"][0]["id"] = json!("target")
        ));
        assert!(!broken(&|ui| {
            ui["blocks"][3]["options"].as_array_mut().unwrap().pop();
        }));
        assert!(!broken(&|ui| ui["blocks"][3]["options"][0]["x"] = json!(1)));
        assert!(!broken(&|ui| ui["blocks"] = json!(vec![
            json!({"k": "status", "state": "idle", "text": "a"});
            7
        ])));
        assert!(!broken(&|ui| {
            ui["blocks"][2]["items"] = json!(vec![json!({"id": "a", "label": "b"}); 1]);
            let mut more = ui["blocks"][2].clone();
            more["items"][0]["id"] = json!("b");
            let mut third = ui["blocks"][2].clone();
            third["items"][0]["id"] = json!("c");
            ui["blocks"].as_array_mut().unwrap().extend([more, third]);
        }));
        assert!(!broken(&|ui| *ui = json!([1])));
    }

    #[test]
    fn progress_is_held_to_whole_seconds_within_a_day() {
        let with = |progress: Value| valid(&json!({"v": 1, "blocks": [progress]}));
        assert!(with(json!({"k": "progress", "at": 0, "of": 1})));
        assert!(with(
            json!({"k": "progress", "at": 86_400, "of": 86_400, "since": 0})
        ));
        assert!(with(
            json!({"k": "progress", "at": 1, "of": 2, "since": schatter_proto::MAX_TIME_MS})
        ));
        for broken in [
            json!({"k": "progress", "at": 0, "of": 0}),
            json!({"k": "progress", "at": 3, "of": 2}),
            json!({"k": "progress", "at": 0, "of": 86_401}),
            json!({"k": "progress", "at": -1, "of": 2}),
            json!({"k": "progress", "at": 1.0, "of": 2}),
            json!({"k": "progress", "at": 1, "of": 2.5}),
            json!({"k": "progress", "at": "1", "of": 2}),
            json!({"k": "progress", "of": 2}),
            json!({"k": "progress", "at": 1}),
            json!({"k": "progress", "at": 1, "of": 2, "since": -1}),
            json!({"k": "progress", "at": 1, "of": 2, "since": schatter_proto::MAX_TIME_MS + 1}),
            json!({"k": "progress", "at": 1, "of": 2, "since": 1.5}),
            json!({"k": "progress", "at": 1, "of": 2, "since": null}),
            json!({"k": "progress", "at": 1, "of": 2, "since": "now"}),
            json!({"k": "progress", "at": 1, "of": 2, "x": 1}),
            json!({"k": "progress", "at": u64::MAX, "of": u64::MAX}),
        ] {
            assert!(!with(broken.clone()), "{broken}");
        }
        let one = json!({"k": "progress", "at": 1, "of": 2});
        assert!(!valid(&json!({"v": 1, "blocks": [one, one]})));
    }
}
