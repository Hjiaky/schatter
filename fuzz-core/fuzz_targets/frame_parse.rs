//! Any bytes as a text frame from a server: `Frame::parse`, then what a
//! session and a state do with what was read (`mend`, `sound`, `apply`).
//! Nothing may panic, an error is short, and a state stays in its bounds.
#![no_main]

use libfuzzer_sys::fuzz_target;
use schatter_core::State;
use schatter_core::wire::Frame;
use schatter_fuzz_core::{check_state, server_key, violated};

fn base() -> State {
    let me = schatter_fuzz_core::person(0).id();
    let server = server_key().id();
    let ready = format!(
        r#"{{"t":"ready","me":{{"id":"{me}","name":"Me","role":"owner"}},"server":{{"id":"{server}","name":"S"}},
        "channels":[{{"id":"c1","name":"general","kind":"text","position":1}},{{"id":"v1","name":"voice","kind":"voice","position":2}}],
        "dms":[{{"channel":"d","peer":"{me}"}}]}}"#
    );
    let Ok(Frame::Ready(ready)) = Frame::parse(&ready) else {
        unreachable!()
    };
    State::new(*ready)
}

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    match Frame::parse(text) {
        Err(why) => {
            // `brief(…, 200)` plus the ellipsis.
            if why.len() > 203 {
                violated("error_long", || format!("an error of {} bytes", why.len()));
            }
        }
        Ok(mut frame) => {
            let _ = format!("{frame:?}");
            match &mut frame {
                Frame::Ready(ready) => {
                    ready.mend();
                    if ready.cases.as_ref().is_some_and(|c| !c.sound()) {
                        violated("mend_cases", || "cases still unsound after mend".into());
                    }
                    let _ = State::new((**ready).clone());
                }
                Frame::Member { member } => {
                    member.mend();
                    if member.skin.is_some_and(|s| !s.sound()) {
                        violated("mend_skin", || "skin unsound after mend".into());
                    }
                }
                Frame::Cases { add: Some(item), .. } | Frame::CaseOpened { item } => {
                    let _ = item.sound();
                }
                // A panel that is read at all is one a server would take.
                Frame::Message { m } => {
                    if let Some(panel) = m.meta.as_deref().and_then(schatter_core::Panel::read)
                        && panel.check().is_err()
                    {
                        violated("panel", || format!("a panel read past its bounds: {panel:?}"));
                    }
                }
                Frame::Eph { e } => {
                    let _ = schatter_core::ephemeral::files(e.meta.as_deref());
                    let _ = schatter_core::ephemeral::fresh(e, i64::MAX);
                    let _ = schatter_core::ephemeral::fresh(e, i64::MIN);
                }
                _ => {}
            }
            let mut state = base();
            state.apply(&frame);
            // Twice: what a server repeats is taken the same way.
            state.apply(&frame);
            let ids: Vec<String> = state
                .channels
                .iter()
                .map(|c| c.id.clone())
                .chain(state.dms.iter().map(|d| d.channel.clone()))
                .chain(["c1".to_owned(), "d".to_owned(), "v1".to_owned()])
                .collect();
            check_state(&state, ids.iter());
        }
    }
});
