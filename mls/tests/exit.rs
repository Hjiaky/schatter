//! What may leave: `vectors/exit.json`, which the other clients read too.
use schatter_mls::exit::{Media, may_leave, media_may_leave};
use serde_json::Value;

#[test]
fn only_what_is_on_the_list_leaves() {
    let all: Value = serde_json::from_str(include_str!("vectors/exit.json")).unwrap();
    for case in all["frames"].as_array().unwrap() {
        let leaves = case["leaves"].as_bool().unwrap();
        assert_eq!(may_leave(&case["frame"]), leaves, "{}", case["why"]);
    }
    for case in all["media"].as_array().unwrap() {
        let what = match case["what"].as_str().unwrap() {
            "voice" => Media::Voice,
            "camera" => Media::Camera,
            "still" => Media::Still,
            "screen" => Media::Screen,
            "screen_sound" => Media::ScreenSound,
            other => panic!("{other}"),
        };
        let is = |key: &str| case[key].as_bool().unwrap();
        let channel = case["channel"].as_str().unwrap();
        let leaves = media_may_leave(channel, what, is("sealed"), is("chose"));
        assert_eq!(leaves, is("leaves"), "{case}");
    }
}
