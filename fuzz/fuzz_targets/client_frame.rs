//! Raw bytes as a WebSocket text frame: exactly what `ws::next_frame` does
//! with them (`serde_json::from_str::<ClientMsg>`), and the `act` string of
//! an `act` frame as `Action`. Differential: an `Action` that parses must
//! survive serialize -> parse -> serialize unchanged, since the server
//! stores and relays the parsed form while the signature covers the text.
#![no_main]

use libfuzzer_sys::fuzz_target;
use schatter_server::proto::{Action, ChannelKind, ClientMsg, Role};

fuzz_target!(|data: &[u8]| {
    // A text frame is UTF-8 or tungstenite refuses it before the server
    // sees it.
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let _ = serde_json::from_str::<ClientMsg>(text);
    if let Ok(action) = serde_json::from_str::<Action>(text) {
        let once = serde_json::to_string(&action).expect("an Action serializes");
        let again: Action = serde_json::from_str(&once).expect("what was written reads back");
        let twice = serde_json::to_string(&again).unwrap();
        assert_eq!(once, twice, "Action round trip changed: {text:?}");
    }
    let _ = ChannelKind::parse(text);
    let _ = Role::parse(text);
});
