//! Damaged input, a lot of it: frames and session descriptions of the right
//! shape with something wrong in them, and plain noise. Nothing may panic,
//! and what is damaged beyond reading has to be refused, not half-used.
//!
//! The damage is drawn from a fixed seed, so a failure can be run again.

// Tests may end on what they did not expect; the code they test may not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::time::Instant;

use schatter_core::state::{self, State};
use schatter_core::voice::{Output, VideoCodec, Voice, VoiceEvent};
use schatter_core::wire::{CameraSlots, Frame, ScreenSlots};
use schatter_core::{Address, Identity, IdentityFile};
use str0m::change::SdpOffer;
use str0m::{Candidate, Rtc};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// One frame of every kind the server sends, as it sends them.
fn frames() -> Vec<String> {
    let user = "ab".repeat(32);
    let sig = "cd".repeat(64);
    // As long as the shortest sealed text, and sealed for nobody here.
    let sealed = "HyAh".repeat(56);
    let enc = "c4".repeat(16);
    let act = format!(
        r##"{{"user":"{user}","id":"act0000000000000001","ts":5,"act":"{{\"k\":\"channel_delete\",\"id\":\"{enc}\"}}","sig":"{sig}"}}"##
    );
    let server = format!(
        r##"{{"id":"{user}","name":"S","open":false,"version":"0.1.0","build":"abc","features":["act","msg2","guests"],"limits":{{"content":4000,"meta":4096,"name":32,"channel_name":48,"server_name":48,"reason":200,"avatar":262144,"avatar_side":1024,"upload":100000000,"upload_chunk":524288,"files_per_msg":10,"screen_mbit":8,"card":262144,"card_width":1536,"card_height":512,"cases":200,"items":640,"case_minutes":30,"cases_daily":4,"case_gift":10,"case_craft":10,"commands":8,"command":48}},"member_invites":false,"guests":true,"icon":"aa","desktop":{{"version":"1.0.0"}},"native":{{"version":"0.2.0","linux":{{"url":"/desktop/schatter-native-0.2.0-x86_64.AppImage","sha256":"ab","size":3}}}}}}"##
    );
    let member = format!(
        r##"{{"id":"{user}","name":"Mo","role":"mod","online":true,"bot":true,"muted_until":5,"groups":["g1"],"avatar":"aa","card":"{user}","skin":{{"tier":4,"seed":4294967295,"heat":1000}},"dm_key":{{"enc":1,"ts":5,"sig":"{sig}"}}}}"##
    );
    let channel = r##"{"id":"c1","name":"general","kind":"text","position":1,"last_seq":4,"read_seq":2,"mentions":1,"topic":"t","can":["view","send"],"restricted":true,"guests":true}"##;
    let message = format!(
        r##"{{"seq":3,"id":"msg0000000000000001","channel":"c1","author":"{user}","content":"hi\nthere","meta":"{{\"reply\":\"x\"}}","ts":5,"at":6,"sig":"{sig}","edit":{{"ts":7,"sig":"{sig}"}},"reactions":[{{"e":"👍","n":2,"me":true}}],"ping":true,"files":[{{"id":"f","h":"h","n":"n"}}]}}"##
    );
    let voice = format!(
        r##"{{"user":"{user}","channel":"v1","muted":false,"deafened":true,"screen":true,"gagged":true,"listen_only":true,"viewers":["{user}"],"title":"Factorio"}}"##
    );
    vec![
        format!(r##"{{"t":"challenge","v":1,"server":{server},"nonce":"abcd","sig":"{sig}"}}"##),
        format!(
            r##"{{"t":"ready","me":{member},"server":{server},"channels":[{channel}],"members":[{member}],"voice":[{voice}],"prefs":{{"server":"all"}},"groups":[{{"id":"g1","name":"crew","color":"#112233"}}],"dms":[{{"channel":"d","peer":"{user}","last_seq":1,"read_seq":null}}],"blocked":["{user}"],"dm_open":true,"soundboard":{{"slots":{{"member":4,"mod":8,"admin":16}},"sounds":[{{"id":"s","name":"n","color":"#112233","role":"member","file":"f"}}]}},"file_key":"k","storage":{{"used":1,"quota":2}},"cases":{{"n":2,"today":1,"ms":5,"worn":"00000000000000aa","items":[{{"id":"00000000000000aa","tier":0,"seed":7,"heat":12}}]}},"cases_group":"g1","call":"0123456789abcdef"}}"##
        ),
        r##"{"t":"error","code":"bad_request","message":"no","ref":"msg0000000000000001"}"##.into(),
        format!(r##"{{"t":"message","m":{message}}}"##),
        format!(
            r##"{{"t":"history","channel":"c1","messages":[{message},{message}],"more":true,"more_after":true}}"##
        ),
        format!(r##"{{"t":"messages","channel":"c1","messages":[{message}],"gone":["x"]}}"##),
        format!(
            r##"{{"t":"edited","channel":"c1","id":"m","content":"c","meta":"{{}}","edit":{{"ts":7,"sig":"{sig}"}}}}"##
        ),
        r##"{"t":"file_ticket","id":"f","url":"/api/upload/x"}"##.into(),
        format!(
            r##"{{"t":"files","channel":"c1","entries":[{{"id":"f","folder":"/","name":"n","hash":"h","thumb":"t","size":5,"mime":"image/png","uploader":"{user}","ts":5,"msg":"m"}}]}}"##
        ),
        format!(
            r##"{{"t":"files","channel":"","entries":[{{"id":"f","channel":"c1","folder":"/maps","name":"n","hash":"h","size":5,"mime":"image/png","uploader":"{user}","ts":5,"msg":"m"}}],"more":true}}"##
        ),
        r##"{"t":"file_changed","channel":"c1","msg":"m","files":[{"id":"f","h":"h","n":"n"}]}"##
            .into(),
        format!(
            r##"{{"t":"reaction","channel":"c1","id":"m","user":"{user}","emoji":"👍","on":true,"ts":5,"sig":"{sig}"}}"##
        ),
        format!(
            r##"{{"t":"reactions","id":"m","items":[{{"user":"{user}","emoji":"👍","ts":5,"sig":"{sig}"}}]}}"##
        ),
        format!(
            r##"{{"t":"dm","dm":{{"channel":"d","peer":"{user}","last_seq":1,"read_seq":1}}}}"##
        ),
        format!(
            r##"{{"t":"dm","dm":{{"channel":"d","peer":"{user}","last_seq":1,"read_seq":1,"archived":1}}}}"##
        ),
        format!(r##"{{"t":"dm_settings","blocked":["{user}"],"dm_open":false}}"##),
        format!(
            r##"{{"t":"poke","from":"{user}","id":"pok0000000000000001","ts":5,"text":"over here","sig":"{sig}"}}"##
        ),
        r##"{"t":"poked","id":"pok0000000000000001"}"##.into(),
        r##"{"t":"acl","channel":"c1","lists":{"view":["r:mod","u:x"]}}"##.into(),
        r##"{"t":"read","channel":"c1","seq":4}"##.into(),
        r##"{"t":"notify","scope":"server","level":null}"##.into(),
        format!(r##"{{"t":"member","member":{member}}}"##),
        format!(
            r##"{{"t":"member","member":{{"id":"{user}","name":"Mia","role":"regular","online":true}}}}"##
        ),
        // A role from a later server.
        format!(
            r##"{{"t":"member","member":{{"id":"{user}","name":"Max","role":"captain","online":true}}}}"##
        ),
        format!(r##"{{"t":"channel","channel":{channel}}}"##),
        r##"{"t":"channel_deleted","id":"c1"}"##.into(),
        format!(r##"{{"t":"server","server":{server}}}"##),
        r##"{"t":"invite","code":"abc"}"##.into(),
        r##"{"t":"acted","id":"act0000000000000001"}"##.into(),
        format!(r##"{{"t":"members","members":[{{"id":"{user}","name":"n","gone":true,"bot":true}}]}}"##),
        format!(
            r##"{{"t":"deleted","channel":"c1","id":"m","by":"{user}","ts":5,"sig":"{sig}"}}"##
        ),
        format!(r##"{{"t":"purged","user":"{user}","since_seq":3}}"##),
        format!(
            r##"{{"t":"invites","invites":[{{"code":"c","created_by":"{user}","created_at":1,"max_uses":2,"uses":1,"expires_at":null}}]}}"##
        ),
        format!(
            r##"{{"t":"bans","bans":[{{"user":"{user}","name":"n","by":"{user}","at":1,"until":null,"reason":"r"}}]}}"##
        ),
        format!(
            r##"{{"t":"audit","entries":[{{"seq":1,"id":"a","actor":"{user}","ts":1,"at":2,"act":"{{}}","sig":null}}],"more":true,"next":7}}"##
        ),
        // A page of nothing the reader is shown, and where to go on from.
        r##"{"t":"audit","entries":[],"more":true,"next":9000000000000000000}"##.into(),
        format!(
            r##"{{"t":"member_info","info":{{"user":"{user}","name":"n","status":"member","joined_at":1,"invite":"c","invited_by":null}}}}"##
        ),
        format!(
            r##"{{"t":"presence","presence":{{"user":"{user}","joined_at":1,"online_since":2,"active_at":3,"devices":2,"voice":{{"since":1,"rtt":12.5,"loss_up":0.1,"bytes_up":1,"bytes_down":2,"rate_up":3,"rate_down":4}}}}}}"##
        ),
        format!(r##"{{"t":"voice_state","state":{voice}}}"##),
        r##"{"t":"voice_answer","sdp":"v=0\r\n"}"##.into(),
        r##"{"t":"voice_answer","sdp":"v=0\r\na=mid:abc\r\n","call":"0123456789abcdef"}"##.into(),
        r##"{"t":"voice_offer","sdp":"v=0\r\n","call":"0123456789abcdef"}"##.into(),
        r##"{"t":"voice_closed","reason":"moved","call":"0123456789abcdef"}"##.into(),
        r##"{"t":"error","code":"full","message":"m","ref":"voice_join","call":"0123456789abcdef"}"##.into(),
        r##"{"t":"voice_offer","sdp":"v=0\r\n","screen":{"video":"3","audio":"4"}}"##.into(),
        r##"{"t":"screen_codecs","accepts":["VP8","H264 42e01f 1"]}"##.into(),
        r##"{"t":"voice_offer","sdp":"v=0\r\n","camera":{"video":"3"}}"##.into(),
        r##"{"t":"camera_codecs","accepts":["VP8","H264 42e01f 1"]}"##.into(),
        format!(
            r##"{{"t":"camera_snap","user":"{user}","data":"/9j/4AAEAAD/wAALCAC0AUABAREA"}}"##
        ),
        r##"{"t":"layers_wanted","kind":"screen","layers":["l","h"]}"##.into(),
        format!(
            r##"{{"t":"layer_shown","user":"{user}","kind":"camera","layer":"m","layers":["l","m","h"]}}"##
        ),
        r##"{"t":"line","lost":12}"##.into(),
        r##"{"t":"voice_closed","reason":"renegotiate"}"##.into(),
        format!(r##"{{"t":"table","id":"table000000000001","channel":"c1","users":["{user}"]}}"##),
        format!(
            r##"{{"t":"table_data","id":"table000000000001","from":"{user}","data":"aGVsbG8="}}"##
        ),
        format!(
            r##"{{"t":"eph","e":{{"id":"eph0000000000000001","channel":"c1","author":"{user}","ts":5,"ttl":60,"content":"hi\nthere","meta":"{{\"files\":[{{\"n\":\"a\",\"s\":3,\"h\":\"{sig}\",\"m\":\"x\"}}]}}","sig":"{sig}","at":6}}}}"##
        ),
        r##"{"t":"eph_sent","id":"eph0000000000000001","to":2,"relay":true}"##.into(),
        r##"{"t":"eph_piece","id":"eph0000000000000001","file":0,"at":0,"data":"YWJj"}"##.into(),
        r##"{"t":"eph_ack","id":"eph0000000000000001"}"##.into(),
        r##"{"t":"eph_end","id":"eph0000000000000001","reason":"stalled"}"##.into(),
        r##"{"t":"cases","cases":{"n":3,"today":1,"ms":60000,"worn":"00000000000000aa"},"gained":1,"by":"time"}"##.into(),
        r##"{"t":"cases","cases":{"n":2,"today":1,"ms":60000,"worn":"00000000000000ab"},"add":{"id":"00000000000000ab","tier":2,"seed":4294967295,"heat":1000},"drop":"00000000000000aa"}"##.into(),
        r##"{"t":"case_opened","item":{"id":"00000000000000aa","tier":4,"seed":123456,"heat":999}}"##.into(),
        r##"{"t":"case_crafted","item":{"id":"00000000000000ab","tier":1,"seed":4294967295,"heat":0}}"##.into(),
        // Sealed: a message, an edit and an ephemeral message with a file.
        format!(
            r##"{{"t":"message","m":{{"seq":3,"id":"msg0000000000000004","channel":"d","author":"{user}","content":"{sealed}","meta":"{{\"re\":\"msg0000000000000001\",\"enc\":1}}","ts":5,"at":6,"sig":"{sig}"}}}}"##
        ),
        format!(
            r##"{{"t":"edited","channel":"d","id":"msg0000000000000004","content":"{sealed}","meta":"{{\"enc\":1}}","edit":{{"ts":7,"sig":"{sig}"}}}}"##
        ),
        format!(
            r##"{{"t":"eph","e":{{"id":"eph0000000000000002","channel":"d","author":"{user}","ts":5,"ttl":60,"content":"{sealed}","meta":"{{\"enc\":1,\"files\":[{{\"s\":16424,\"h\":\"{user}\"}}]}}","sig":"{sig}","at":6}}}}"##
        ),
        // A conversation that is called a channel, and a statement refused.
        r##"{"t":"channel","channel":{"id":"d","name":"general","kind":"text","position":1,"last_seq":4}}"##.into(),
        r##"{"t":"error","code":"bad_request","message":"Your clock is too far ahead.","ref":"dm_key"}"##.into(),
        // Encrypted channels: what keeps their groups going.
        format!(
            r##"{{"t":"mls_ready","devices":[{{"user":"{user}","key":"{user}","kind":"web","ts":5,"sig":"{sig}","package":"{user}"}}],"channels":[{{"channel":"{enc}","generation":1,"epoch":3,"mark":"0123456789abcdef0123456789abcdef","welcome":true}}]}}"##
        ),
        format!(r##"{{"t":"mls_state","channel":"{enc}","generation":1,"epoch":3,"mark":"0123456789abcdef0123456789abcdef"}}"##),
        format!(
            r##"{{"t":"mls_device","user":"{user}","key":"{user}","kind":"web","ts":5,"sig":"{sig}","package":"{user}","gone":true}}"##
        ),
        format!(
            r##"{{"t":"mls_packages","channel":"{enc}","packages":[{{"user":"{user}","package":"AAEC"}}]}}"##
        ),
        format!(
            r##"{{"t":"mls_group","channel":"{enc}","generation":1,"epoch":3,"mark":"0123456789abcdef0123456789abcdef","state":{{"info":"AAEC","tree":"AAEC"}}}}"##
        ),
        format!(
            r##"{{"t":"mls_log","channel":"{enc}","generation":1,"epoch":3,"commits":["AAEC"],"cut":true,"restart":{{"user":"{user}","generation":2,"state":{{"info":"AAEC","tree":"AAEC"}},"sig":"{sig}"}}}}"##
        ),
        format!(
            r##"{{"t":"mls_commit","channel":"{enc}","generation":1,"epoch":3,"commit":"AAEC"}}"##
        ),
        format!(
            r##"{{"t":"mls_welcome","channel":"{enc}","generation":1,"epoch":3,"welcome":"AAEC","tree":"AAEC"}}"##
        ),
        format!(
            r##"{{"t":"mls_due","channel":"{enc}","users":["{user}"],"devices":["{user}"],"act":{act}}}"##
        ),
        format!(r##"{{"t":"mls_stale","channel":"{enc}","generation":1,"epoch":3,"mark":"0123456789abcdef0123456789abcdef"}}"##),
        format!(
            r##"{{"t":"mls_restart","channel":"{enc}","user":"{user}","generation":2,"state":{{"info":"AAEC","tree":"AAEC"}},"sig":"{sig}"}}"##
        ),
        format!(
            r##"{{"t":"mls_bad","channel":"{enc}","generation":1,"epoch":3,"hash":"{user}","user":"{user}"}}"##
        ),
        format!(r##"{{"t":"mls_gone","channel":"{enc}","act":{act}}}"##),
        // One of them in the clear, and one sealed.
        format!(
            r##"{{"t":"channel","channel":{{"id":"{enc}","name":"plans","kind":"text","last_seq":4}}}}"##
        ),
        format!(
            r##"{{"t":"message","m":{{"seq":5,"id":"msg0000000000000005","channel":"{enc}","author":"{user}","content":"clear","ts":5,"at":6,"sig":"{sig}"}}}}"##
        ),
        format!(
            r##"{{"t":"message","m":{{"seq":6,"id":"msg0000000000000006","channel":"{enc}","author":"{user}","content":"{sealed}","meta":"{{\"enc\":2,\"ep\":3,\"g\":1,\"k\":\"0123456789abcdef0123456789abcdef\"}}","ts":5,"at":6,"sig":"{sig}"}}}}"##
        ),
        // fix-06: what is signed, with fields that would end a line or are
        // not there.
        format!(
            r##"{{"t":"audit","entries":[{{"seq":2,"id":"act0000000000000002","actor":"{user}","ts":5,"at":6,"act":"{{\"k\":\"message_delete\",\"channel\":\"c1\",\"id\":\"msg0000000000000001\",\"author\":\"{user}\",\"ts\":5,\"sig\":\"{sig}\"}}","sig":null}},{{"seq":3,"id":"a","actor":"{user}","ts":5,"at":6,"act":"{{\"k\":\"message_delete\",\"channel\":1,\"ts\":\"5\"}}","sig":null}}],"more":false}}"##
        ),
        format!(
            r##"{{"t":"message","m":{{"seq":3,"id":"msg0000000000000001\n5","channel":"c1\n","author":"{user}","content":"x","meta":"{{}}\n","ts":-5,"at":6,"sig":"{sig}"}}}}"##
        ),
        r##"{"t":"error","code":"x","message":"y","ref":"not\nan id"}"##.into(),
        // fix-07: reactions a message brings that live ones could not be
        // (R22-2), and a ready that lists a channel and a DM twice (R22-4).
        format!(
            r##"{{"t":"message","m":{{"seq":3,"id":"msg0000000000000003","channel":"c1","author":"{user}","content":"x","ts":5,"at":6,"sig":"{sig}","reactions":[{{"e":"","n":1}},{{"e":"{}","n":1}},{{"e":"a","n":1}},{{"e":"a","n":2}}]}}}}"##,
            "e".repeat(200)
        ),
        format!(
            r##"{{"t":"ready","me":{member},"server":{server},"channels":[{channel},{channel}],"dms":[{{"channel":"d","peer":"{user}"}},{{"channel":"d","peer":"{user}"}}]}}"##
        ),
    ]
}

/// fix-07: frames of the right shape that carry more than any server sends
/// (R22-1, R10-1). They are refused whole.
fn too_large() -> Vec<String> {
    let user = "ab".repeat(32);
    let sig = "cd".repeat(64);
    let message = |content: &str| {
        format!(
            r##"{{"seq":3,"id":"msg0000000000000002","channel":"c1","author":"{user}","content":"{content}","ts":5,"at":6,"sig":"{sig}"}}"##
        )
    };
    let big = "x".repeat(70_000);
    vec![
        format!(r##"{{"t":"message","m":{}}}"##, message(&big)),
        format!(
            r##"{{"t":"history","channel":"c1","messages":[{},{}]}}"##,
            message("x"),
            message(&big)
        ),
        format!(
            r##"{{"t":"edited","channel":"c1","id":"m","content":"{big}","edit":{{"ts":7,"sig":"{sig}"}}}}"##
        ),
        format!(r##"{{"t":"member","member":{{"id":"{user}","name":"{big}","role":"member"}}}}"##),
        format!(r##"{{"t":"members","members":[{{"id":"{user}","name":"{big}"}}]}}"##),
        format!(
            r##"{{"t":"voice_state","state":{{"user":"{user}","channel":"v","viewers":[{}]}}}}"##,
            vec![format!("\"{user}\""); 2000].join(",")
        ),
        format!(
            r##"{{"t":"voice_state","state":{{"user":"{user}","channel":"v","screen":true,"title":"{big}"}}}}"##
        ),
        format!(r##"{{"t":"channel","channel":{{"id":"c1","name":"{big}","kind":"text"}}}}"##),
        format!(r##"{{"t":"dm","dm":{{"channel":"{big}","peer":"{user}"}}}}"##),
        format!(r##"{{"t":"dm","dm":{{"channel":"d","peer":"{big}","archived":1}}}}"##),
        format!(
            r##"{{"t":"file_changed","channel":"c1","msg":"m","files":[{}]}}"##,
            vec![r##"{"id":"f","h":"h","n":"n"}"##; 100].join(",")
        ),
        format!(r##"{{"t":"deleted","channel":"c1","id":"m","by":"{big}","ts":5,"sig":"{sig}"}}"##),
        format!(
            r##"{{"t":"deleted","channel":"c1","id":"m","by":"{user}","ts":5,"sig":"{big}"}}"##
        ),
        format!(
            r##"{{"t":"ready","me":{{"id":"{user}","name":"x","role":"member"}},"server":{{"id":"{user}","name":"S"}},"groups":[{}]}}"##,
            vec![r##"{"id":"g","name":"n"}"##; 2000].join(",")
        ),
        // Frames that are only passed on: each larger than any server sends.
        format!(r##"{{"t":"file_ticket","id":"f","url":"{big}"}}"##),
        format!(r##"{{"t":"eph_sent","id":"{big}","to":1,"relay":false}}"##),
        format!(
            r##"{{"t":"eph_piece","id":"e","file":0,"at":0,"data":"{}"}}"##,
            "A".repeat(300_000)
        ),
        format!(r##"{{"t":"eph_ack","id":"{big}"}}"##),
        format!(r##"{{"t":"eph_end","id":"e","reason":"{big}"}}"##),
        format!(
            r##"{{"t":"files","channel":"c1","entries":[{}]}}"##,
            vec![
                format!(
                    r##"{{"id":"f","folder":"/","name":"n","hash":"h","size":5,"mime":"x","uploader":"{user}","ts":5,"msg":"m"}}"##
                );
                5000
            ]
            .join(",")
        ),
        format!(r##"{{"t":"dm_settings","blocked":[{}],"dm_open":true}}"##, vec!["\"u\""; 5000].join(",")),
        format!(r##"{{"t":"poked","id":"{big}"}}"##),
        format!(r##"{{"t":"acl","channel":"c1","lists":{{"view":["{big}"]}}}}"##),
        format!(r##"{{"t":"read","channel":"{big}","seq":1}}"##),
        format!(r##"{{"t":"notify","scope":"{big}"}}"##),
        format!(r##"{{"t":"channel_deleted","id":"{big}"}}"##),
        format!(
            r##"{{"t":"invites","invites":[{}]}}"##,
            vec![format!(r##"{{"code":"c","created_by":"{user}","created_at":1}}"##); 5000].join(",")
        ),
        format!(
            r##"{{"t":"bans","bans":[{{"user":"{user}","by":"{user}","at":1,"reason":"{big}"}}]}}"##
        ),
        format!(
            r##"{{"t":"member_info","info":{{"user":"{user}","name":"{big}","status":"member","joined_at":1}}}}"##
        ),
        format!(r##"{{"t":"presence","presence":{{"user":"{big}","joined_at":1}}}}"##),
        format!(
            r##"{{"t":"screen_codecs","accepts":[{}]}}"##,
            vec!["\"VP8\""; 5000].join(",")
        ),
        format!(r##"{{"t":"mls_bad","channel":"c","generation":1,"epoch":1,"hash":"x","user":"{big}"}}"##),
        format!(
            r##"{{"t":"mls_due","channel":"c","users":[{}],"devices":[]}}"##,
            vec!["\"u\""; 500].join(",")
        ),
        format!(
            r##"{{"t":"mls_due","channel":"c","users":[],"devices":[],"act":{{"id":"a","ts":1,"act":"{big}","sig":""}}}}"##
        ),
        format!(
            r##"{{"t":"mls_gone","channel":"c","act":{{"id":"a","ts":1,"act":"{big}","sig":""}}}}"##
        ),
        format!(
            r##"{{"t":"mls_packages","channel":"c","packages":[{}]}}"##,
            vec![r##"{"user":"u","package":""}"##; 500].join(",")
        ),
        format!(
            r##"{{"t":"mls_ready","devices":[],"channels":[{}]}}"##,
            vec![r##"{"channel":"c","generation":1,"epoch":1,"mark":""}"##; 5000].join(",")
        ),
        format!(r##"{{"t":"invite","code":"{big}"}}"##),
        format!(r##"{{"t":"acted","id":"{big}"}}"##),
        format!(
            r##"{{"t":"audit","entries":[{{"seq":1,"id":"a","actor":"{user}","ts":1,"at":2,"act":"{big}","sig":null}}],"more":true,"next":7}}"##
        ),
        format!(
            r##"{{"t":"audit","entries":[{}],"more":false}}"##,
            vec![format!(r##"{{"seq":1,"id":"a","actor":"{user}","ts":1,"at":2,"act":"{{}}"}}"##); 5000].join(",")
        ),
    ]
}

/// fix-07: the state a client keeps is within every bound it promises.
fn within_bounds(state: &State) {
    use schatter_core::wire::{MAX_ID, MAX_LIST, MAX_NAME};
    assert!(state.channels.len() <= state::MAX_CHANNELS);
    assert!(state.dms.len() <= state::MAX_DMS);
    assert!(state.members.len() <= state::MAX_MEMBERS);
    let mut total = 0;
    for channel in state
        .channels
        .iter()
        .map(|c| c.id.as_str())
        .chain(state.dms.iter().map(|d| d.channel.as_str()))
    {
        let Some(log) = state.log(channel) else {
            continue;
        };
        assert!(log.messages.len() <= state::MAX_LOG);
        assert!(log.removed.len() <= state::MAX_REMOVED);
        for r in &log.removed {
            assert!(r.id.len() <= MAX_ID && r.author.len() <= MAX_ID);
            assert!(r.by.as_ref().is_none_or(|by| by.len() <= MAX_ID));
        }
        let bytes: usize = log.messages.iter().map(state::weigh).sum();
        assert!(bytes <= state::MAX_LOG_BYTES);
        total += bytes;
        for m in &log.messages {
            assert!(m.fits(), "a message out of bounds kept");
            if schatter_proto::is_enc_channel(&m.channel) {
                assert!(m.content.is_empty(), "shown though nothing opened it");
            }
            assert!(m.reactions.len() <= state::MAX_REACTIONS);
            for (i, r) in m.reactions.iter().enumerate() {
                assert!(!r.e.is_empty() && r.e.len() <= state::MAX_EMOJI && r.n > 0);
                assert!(
                    m.reactions[..i].iter().all(|o| o.e != r.e),
                    "an emoji twice"
                );
            }
        }
    }
    assert!(total <= state::MAX_LOGS_BYTES);
    for (i, c) in state.channels.iter().enumerate() {
        assert!(c.fits());
        assert!(
            state.channels[..i].iter().all(|o| o.id != c.id),
            "a channel twice"
        );
    }
    for (i, d) in state.dms.iter().enumerate() {
        assert!(d.fits());
        assert!(
            state.dms[..i].iter().all(|o| o.channel != d.channel),
            "a DM twice"
        );
    }
    assert!(state.members.values().all(|m| m.fits()));
    assert!(state.voice.values().all(|v| v.fits()));
    assert!(
        state
            .voice
            .values()
            .all(|v| v.title.as_deref().is_none_or(|t| v.screen
                && v.channel.is_some()
                && schatter_proto::screen_title_ok(t))),
        "a title that cannot be kept"
    );
    assert!(
        state.me.name.len() <= MAX_NAME
            && state.me.groups.len() <= MAX_LIST
            && state.server.id.len() <= MAX_ID
    );
}

/// A state of the honest `ready` of [`frames`].
fn honest_state() -> State {
    let Ok(Frame::Ready(ready)) = Frame::parse(&frames()[1]) else {
        panic!("the honest ready")
    };
    State::new(*ready)
}

/// `text` with something wrong in it.
fn damage(rng: &mut Rng, text: &str) -> Vec<u8> {
    let mut bytes = text.as_bytes().to_vec();
    const SPLICES: &[&str] = &[
        "null",
        "-1",
        "1e999",
        "99999999999999999999999",
        "\"\"",
        "[]",
        "{}",
        "true",
        "\\u0000",
        "\\ud800",
        "\"t\":\"ready\",",
        "[[[[[[[[[[[[[[[[",
        "\n",
        "\u{202e}",
        "0.5",
        "\"x\":",
        "}",
        "{",
    ];
    for _ in 0..1 + rng.below(4) {
        if bytes.is_empty() {
            break;
        }
        let at = rng.below(bytes.len());
        match rng.below(7) {
            0 => bytes[at] ^= 1 << rng.below(8),
            1 => bytes.truncate(at),
            2 => {
                bytes.remove(at);
            }
            3 => {
                let splice = SPLICES[rng.below(SPLICES.len())].as_bytes();
                bytes.splice(at..at, splice.iter().copied());
            }
            4 => {
                let end = (at + 1 + rng.below(40)).min(bytes.len());
                let splice = SPLICES[rng.below(SPLICES.len())].as_bytes();
                bytes.splice(at..end, splice.iter().copied());
            }
            5 => {
                let end = (at + rng.below(60)).min(bytes.len());
                let piece = bytes[at..end].to_vec();
                bytes.splice(at..at, piece);
            }
            _ => bytes[at] = rng.next() as u8,
        }
    }
    bytes
}

#[test]
fn every_kind_of_frame_is_read() {
    let mut state = honest_state();
    for text in frames() {
        let frame = Frame::parse(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
        assert_ne!(frame, Frame::Unknown, "{text}");
        // fix-07: and taken in by a state, which keeps to its bounds.
        state.apply(&frame);
        within_bounds(&state);
    }
    // Refused when read (a server describing itself so), or left out one by
    // one by the session's checks and the state (members, channels,
    // messages): either way nothing larger than it can be is kept.
    for text in too_large() {
        if let Ok(frame) = Frame::parse(&text) {
            let mut state = honest_state();
            state.apply(&frame);
            within_bounds(&state);
        }
    }
    // Those that are only passed on are said not to be within bounds, which
    // the session takes for unreadable.
    for text in too_large()
        .iter()
        .skip_while(|t| !t.contains("file_ticket"))
    {
        let frame = Frame::parse(text).unwrap_or_else(|e| panic!("{e}: {}", &text[..80]));
        assert!(!frame.bounded(), "{}", &text[..80]);
    }
    // Every kind there is has its line among the frames.
    let kinds: Vec<String> = frames()
        .iter()
        .filter_map(|t| {
            let v: serde_json::Value = serde_json::from_str(t).ok()?;
            v["t"].as_str().map(str::to_owned)
        })
        .collect();
    for kind in [
        "file_ticket",
        "eph_sent",
        "eph_piece",
        "eph_ack",
        "eph_end",
        "files",
        "file_changed",
        "dm_settings",
        "poked",
        "acl",
        "read",
        "notify",
        "channel_deleted",
        "invites",
        "bans",
        "member_info",
        "presence",
        "screen_codecs",
        "camera_codecs",
        "camera_snap",
        "layers_wanted",
        "layer_shown",
        "line",
        "mls_ready",
        "mls_state",
        "mls_device",
        "mls_packages",
        "mls_group",
        "mls_log",
        "mls_commit",
        "mls_welcome",
        "mls_due",
        "mls_stale",
        "mls_restart",
        "mls_bad",
        "mls_gone",
    ] {
        assert!(kinds.iter().any(|k| k == kind), "no line for {kind}");
    }
    // What the session alone says is not taken from a server.
    for lie in [
        r#"{"t":"encrypted","e":"trouble","why":"locked"}"#,
        r#"{"t":"mls","e":1}"#,
    ] {
        assert_eq!(Frame::parse(lie), Ok(Frame::Unknown));
    }
    // What a later version adds is skipped, not refused.
    assert_eq!(
        Frame::parse(r#"{"t":"from_the_future","x":1}"#),
        Ok(Frame::Unknown)
    );
    let with_more = r#"{"t":"invite","code":"abc","new_field":{"a":[1,2]}}"#;
    assert_eq!(
        Frame::parse(with_more),
        Ok(Frame::Invite { code: "abc".into() })
    );
    // What must be there must be there.
    assert!(Frame::parse(r#"{"t":"invite"}"#).is_err());
    assert!(Frame::parse(r#"{"code":"abc"}"#).is_err());
    assert!(Frame::parse("").is_err());
}

#[test]
fn damaged_frames_are_refused_or_read_never_more() {
    let mut rng = Rng(0x5eed_5eed_5eed_5eed);
    let frames = frames();
    let (mut read, mut refused) = (0u32, 0u32);
    let mut state = honest_state();
    for n in 0..150_000 {
        let text = &frames[n % frames.len()];
        let damaged = damage(&mut rng, text);
        // A WebSocket text frame is UTF-8; what is not never gets this far.
        let Ok(damaged) = String::from_utf8(damaged) else {
            continue;
        };
        match Frame::parse(&damaged) {
            Ok(frame) => {
                read += 1;
                // fix-07: what is read is also taken in, and the state
                // stays within its bounds.
                state.apply(&frame);
                if n % 1000 == 0 {
                    within_bounds(&state);
                }
            }
            Err(why) => {
                assert!(why.len() <= 210, "an error of {} bytes", why.len());
                refused += 1;
            }
        }
    }
    within_bounds(&state);
    // Both happen: damage that leaves a frame whole, and damage that does not.
    assert!(
        read > 1000 && refused > 1000,
        "{read} read, {refused} refused"
    );
    // Deep nesting ends in an error, not in the stack.
    assert!(Frame::parse(&"[".repeat(1_000_000)).is_err());
    assert!(
        Frame::parse(&format!(
            r#"{{"t":"invite","code":{}"#,
            "{\"a\":".repeat(100_000)
        ))
        .is_err()
    );
}

/// The list of whom nothing goes to in the clear, damaged: what is read of
/// it is read again as it was, and what is whole of it counts.
#[test]
fn a_damaged_list_of_sealed_conversations_is_read_as_far_as_it_goes() {
    let (server, people) = ("5e".repeat(32), "0123456789abcdef".repeat(3));
    let whole = format!("{server} {people}\n{server} ={people}\n");
    let mut rng = Rng(7);
    for _ in 0..20_000 {
        let bytes = damage(&mut rng, &whole);
        let pins = schatter_core::Pins::read(&String::from_utf8_lossy(&bytes));
        let text = pins.text();
        assert_eq!(schatter_core::Pins::read(&text).text(), text);
    }
    let after = format!("{}\n{whole}", "x".repeat(99));
    let pins = schatter_core::Pins::read(&after);
    assert!(pins.has(&server, &people) && pins.has_talk(&server, &people));
}

#[test]
fn damaged_identities_and_addresses_are_refused() {
    let mut rng = Rng(0x1d_1d_1d_1d);
    let file = Identity::generate("Olivia").unwrap().export();
    let id = Identity::import(&file).unwrap();
    for _ in 0..20_000 {
        if let Ok(text) = String::from_utf8(damage(&mut rng, &file))
            && let Ok(other) = Identity::import(&text)
        {
            // Read at all, it is a whole identity that signs.
            assert!(schatter_proto::verify(other.id(), "x", &other.sign("x")));
            let _ = other.id() == id.id();
        }
    }
    // One in a box: whatever was done to it, it is quickly read or refused,
    // asks no more work than a file may, and holds the same identity or
    // none. (Opened with its key: a password would take minutes here.)
    let key = [7u8; 32];
    let file = id.sealed("secret-service", "0011", &key).unwrap();
    let mut opened = 0;
    for _ in 0..20_000 {
        if let Ok(text) = String::from_utf8(damage(&mut rng, &file))
            && let Ok(IdentityFile::Locked(locked)) = IdentityFile::read(&text)
            && let Ok(other) = locked.open_with(&key)
        {
            assert_eq!(other.id(), id.id());
            opened += 1;
        }
    }
    assert!(opened < 20_000);
    for base in [
        "https://chat.example.org:4747/x",
        "http://[::1]:80",
        "ws://127.0.0.1:1",
    ] {
        for _ in 0..20_000 {
            if let Ok(text) = String::from_utf8(damage(&mut rng, base))
                && let Ok(address) = Address::parse(&text)
            {
                // Read at all, it names a host that fits on one line.
                let host = address.host_header();
                assert!(
                    !host.is_empty() && !host.contains(['\n', '\r', ' ', '@', '/']),
                    "{host:?}"
                );
            }
        }
    }
}

fn local() -> SocketAddr {
    "127.0.0.1:40000".parse().unwrap()
}

/// What an honest server answers to `offer`, and the offer it then makes
/// with one voice and a screen slot in it.
fn honest(offer: &str) -> (String, String) {
    str0m::crypto::from_feature_flags().install_process_default();
    let mut server = Rtc::builder()
        .set_ice_lite(true)
        .set_rtp_mode(true)
        .clear_codecs()
        .enable_opus(true, false)
        .enable_vp8(true)
        .enable_h264(true)
        .build(Instant::now());
    server.add_local_candidate(Candidate::host("127.0.0.1:50000".parse().unwrap(), "udp").unwrap());
    let answer = server
        .sdp_api()
        .accept_offer(SdpOffer::from_sdp_string(offer).unwrap())
        .unwrap();
    let mut change = server.sdp_api();
    use str0m::media::{Direction, MediaKind};
    change.add_media(
        MediaKind::Audio,
        Direction::SendOnly,
        Some("ab".repeat(32)),
        None,
        None,
    );
    change.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
    let (next, _pending) = change.apply().unwrap();
    (answer.to_sdp_string(), next.to_sdp_string())
}

/// Runs a connection dry and says whether it ended.
fn drain(voice: &mut Voice) -> bool {
    let mut closed = false;
    for _ in 0..10_000 {
        match voice.poll() {
            Output::Wait(_) => return closed,
            Output::Event(VoiceEvent::Closed(why)) => {
                assert!(why.len() <= 210);
                assert!(!closed, "closed twice");
                closed = true;
            }
            _ => {}
        }
    }
    panic!("a connection that never comes to rest");
}

#[test]
fn damaged_session_descriptions_end_the_call_and_nothing_else() {
    let mut rng = Rng(0x0ff3_7000_0ff3_7001);
    let mut engine_failures = 0;
    let (mut accepted, mut ended) = (0u32, 0u32);
    for n in 0..1500 {
        let mut voice = Voice::new(local(), Instant::now()).unwrap();
        let offer = voice.join_offer().unwrap();
        let (answer, next) = honest(&offer);

        // A damaged answer, or a good one and then a damaged offer.
        let slots = ScreenSlots {
            video: "é\n".repeat(rng.below(30)),
            audio: Some("1".into()),
        };
        let lens = CameraSlots {
            video: "\u{0}1".repeat(rng.below(30)),
        };
        let result = if n % 2 == 0 {
            match String::from_utf8(damage(&mut rng, &answer)) {
                Ok(damaged) => voice.answer(&damaged),
                Err(_) => continue,
            }
        } else {
            voice.answer(&answer).unwrap();
            match String::from_utf8(damage(&mut rng, &next)) {
                Ok(damaged) => voice.offer(&damaged, Some(&slots), Some(&lens)).map(|_| ()),
                Err(_) => continue,
            }
        };
        let closed = drain(&mut voice);
        match result {
            Ok(()) => accepted += 1,
            Err(e) => {
                ended += 1;
                assert!(closed, "refused without ending: {e}");
                if e.to_string().contains("engine failed") {
                    engine_failures += 1;
                }
                // Dead is dead: everything after is refused, quietly.
                assert!(voice.send_voice(Instant::now(), b"x", 960).is_err());
                assert!(voice.offer(&next, None, None).is_err());
                assert!(!voice.is_connected());
                assert!(!drain(&mut voice));
            }
        }
        // Noise on the socket, from anyone, changes nothing.
        for _ in 0..20 {
            let len = rng.below(200);
            let noise: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
            voice.receive(Instant::now(), "203.0.113.9:9".parse().unwrap(), &noise);
        }
        voice.tick(Instant::now());
        drain(&mut voice);
        // Media before anything is connected is dropped, not an end.
        let _ = voice.send_voice(Instant::now(), b"frame", 960);
        let _ = voice.send_screen_audio(Instant::now(), b"frame", 960);
        drain(&mut voice);
    }
    assert!(
        accepted > 50 && ended > 50,
        "{accepted} accepted, {ended} ended"
    );
    // The engine underneath may fail on what it is fed; that is contained,
    // and worth knowing: the server feeds the same engine.
    eprintln!(
        "{accepted} accepted, {ended} ended, {engine_failures} of them by a failure of the engine"
    );
}

#[test]
fn an_honest_exchange_still_works() {
    let mut voice = Voice::new(local(), Instant::now()).unwrap();
    let offer = voice.join_offer().unwrap();
    assert!(voice.join_offer().is_err(), "joining twice");
    let (answer, next) = honest(&offer);
    voice.answer(&answer).unwrap();
    let mid = next
        .lines()
        .filter_map(|l| l.strip_prefix("a=mid:"))
        .next_back();
    let slots = ScreenSlots {
        video: mid.unwrap().trim().into(),
        audio: None,
    };
    let reply = voice.offer(&next, Some(&slots), None).unwrap();
    assert!(reply.contains("m=video"));
    let mut events = Vec::new();
    loop {
        match voice.poll() {
            Output::Wait(_) => break,
            Output::Event(event) => events.push(event),
            Output::Transmit { .. } => {}
        }
    }
    assert!(
        // The server lists VP8 first, as a browser would send it there.
        events.contains(&VoiceEvent::ScreenReady {
            audio: false,
            first: Some(VideoCodec::Vp8),
        }),
        "{events:?}"
    );
    // The tracks themselves are told once media flows; `tests/voice.rs`
    // does that against a real server.
    voice.close();
    assert!(drain(&mut voice));
}

// fix-06: whatever a damaged frame says, checking its signatures ends in
// a yes or a no, and never panics.
#[test]
fn checking_damaged_frames_ends_in_yes_or_no() {
    use schatter_core::verify;
    let server = "ab".repeat(32);
    let server = server.as_str();
    let check = |frame: &Frame| match frame {
        Frame::Message { m } => {
            verify::message(server, m);
        }
        Frame::History { messages, .. } | Frame::Messages { messages, .. } => {
            for m in messages {
                verify::message(server, m);
            }
        }
        Frame::Edited {
            channel,
            id,
            content,
            meta,
            edit,
            ..
        } => {
            verify::edited(server, server, channel, id, content, meta.as_deref(), edit);
        }
        Frame::Reaction {
            channel,
            id,
            user,
            emoji,
            on,
            ts,
            sig,
        } => {
            verify::reaction(server, channel, id, user, emoji, *on, *ts, sig);
        }
        Frame::Reactions { id, items } => {
            for r in items {
                verify::reaction_item(server, id, id, r);
            }
        }
        Frame::Poke {
            from,
            id,
            ts,
            text,
            sig,
        } => {
            verify::poke(server, from, from, id, *ts, text, sig);
        }
        Frame::Deleted {
            channel,
            id,
            by,
            ts,
            sig,
            ..
        } => {
            verify::deleted(server, channel, id, by, *ts, sig);
        }
        Frame::Audit { entries, .. } => {
            for e in entries {
                verify::audit(server, e);
            }
        }
        Frame::Eph { e } => {
            verify::ephemeral(server, e);
        }
        _ => {}
    };
    let mut rng = Rng(0x0006_0006_0006_0006);
    let frames = frames();
    for text in &frames {
        check(&Frame::parse(text).unwrap());
    }
    for n in 0..100_000 {
        let text = &frames[n % frames.len()];
        if let Ok(damaged) = String::from_utf8(damage(&mut rng, text))
            && let Ok(frame) = Frame::parse(&damaged)
        {
            check(&frame);
        }
    }
    // Fields that end a line, put there on purpose.
    for field in ["channel", "id", "meta"] {
        let text = frames
            .iter()
            .find(|f| f.starts_with(r#"{"t":"message""#))
            .unwrap();
        let mut value: serde_json::Value = serde_json::from_str(text).unwrap();
        value["m"]["edit"] = serde_json::Value::Null;
        value["m"][field] = format!("x\n{}", value["m"][field].as_str().unwrap()).into();
        check(&Frame::parse(&value.to_string()).unwrap());
    }
}

// ------------------------------------------------------ fix-07: voice
//
// What a server's descriptions make the engine keep has an end: candidates
// per description and in all (R10-2), m-lines whether or not they are of
// someone (R10-4), offers at once and over time (R10-2), and peer-reflexive
// candidates from STUN requests the server never makes (R10-2).

/// A connection that has joined and been answered, and the server's next
/// offer.
fn answered() -> (Voice, String, String, String) {
    let mut voice = Voice::new(local(), Instant::now()).unwrap();
    let offer = voice.join_offer().unwrap();
    let (answer, next) = honest(&offer);
    voice.answer(&answer).unwrap();
    (voice, offer, answer, next)
}

/// `sdp` with `n` more candidates, at addresses counted from `from`.
fn with_candidates(sdp: &str, from: u32, n: u32) -> String {
    let at = sdp.find("a=candidate:").expect("a candidate");
    let mut lines = String::new();
    for i in from..from + n {
        let ip = std::net::Ipv4Addr::from(0x0a00_0000 + i);
        lines.push_str(&format!(
            "a=candidate:{i} 1 udp 2130706431 {ip} {} typ host\r\n",
            1000 + i % 60_000
        ));
    }
    format!("{}{lines}{}", &sdp[..at], &sdp[at..])
}

fn ended(voice: &mut Voice) -> Option<String> {
    let mut why = None;
    for _ in 0..10_000 {
        match voice.poll() {
            Output::Wait(_) => return why,
            Output::Event(VoiceEvent::Closed(reason)) => why = Some(reason),
            _ => {}
        }
    }
    panic!("a connection that never comes to rest");
}

#[test]
fn fix07_candidates_have_an_end() {
    // Too many in one offer.
    let (mut voice, _, _, next) = answered();
    assert!(
        voice
            .offer(&with_candidates(&next, 0, 8), None, None)
            .is_ok()
    );
    assert!(
        voice
            .offer(&with_candidates(&next, 100, 17), None, None)
            .is_err()
    );
    assert_eq!(ended(&mut voice).as_deref(), Some("too many candidates"));

    // A few fresh ones in every offer, as long as the server likes: the
    // call ends soon, and no offer before it takes long.
    let (mut voice, _, _, next) = answered();
    let mut taken = 0;
    let start = Instant::now();
    let mut slowest = std::time::Duration::ZERO;
    for n in 0..200 {
        let sdp = with_candidates(&next, n * 15, 15);
        let t = Instant::now();
        let result = voice.offer(&sdp, None, None);
        slowest = slowest.max(t.elapsed());
        if result.is_err() {
            break;
        }
        taken += 1;
    }
    assert!(taken <= 4, "{taken} offers of fresh candidates were taken");
    assert_eq!(ended(&mut voice).as_deref(), Some("too many candidates"));
    assert!(
        start.elapsed() < std::time::Duration::from_secs(5),
        "{:?} for {taken} offers, the slowest {slowest:?}",
        start.elapsed()
    );
}

#[test]
fn fix07_m_lines_of_nobody_have_an_end() {
    let mut voice = Voice::new(local(), Instant::now()).unwrap();
    let offer = voice.join_offer().unwrap();
    // An engine of opus alone, so that many lines fit in a description.
    let mut server = Rtc::builder()
        .set_ice_lite(true)
        .set_rtp_mode(true)
        .clear_codecs()
        .enable_opus(true, false)
        .build(Instant::now());
    server.add_local_candidate(Candidate::host("127.0.0.1:50000".parse().unwrap(), "udp").unwrap());
    let answer = server
        .sdp_api()
        .accept_offer(SdpOffer::from_sdp_string(&offer).unwrap())
        .unwrap();
    voice.answer(&answer.to_sdp_string()).unwrap();
    use str0m::media::{Direction, MediaKind};
    let mut change = server.sdp_api();
    for _ in 0..515 {
        // No stream id: a track of nobody.
        change.add_media(MediaKind::Audio, Direction::SendOnly, None, None, None);
    }
    let (next, _pending) = change.apply().unwrap();
    let sdp = next.to_sdp_string();
    assert!(sdp.len() <= 512 * 1024, "{} bytes", sdp.len());
    assert!(
        voice.offer(&sdp, None, None).is_err(),
        "516 lines were taken"
    );
    assert_eq!(ended(&mut voice).as_deref(), Some("too many tracks"));
}

#[test]
fn fix07_offers_have_a_rate() {
    // At once: no more than a burst.
    let (mut voice, _, _, next) = answered();
    let now = Instant::now();
    let mut taken = 0;
    for _ in 0..100 {
        if voice.offer_at(now, &next, None, None).is_err() {
            break;
        }
        taken += 1;
    }
    assert_eq!(taken, 64);
    assert_eq!(ended(&mut voice).as_deref(), Some("too many offers"));

    // Spread out as a server spreads them: all taken.
    let (mut voice, _, _, next) = answered();
    let start = Instant::now();
    for n in 0..300u32 {
        let at = start + std::time::Duration::from_millis(250) * n;
        voice.offer_at(at, &next, None, None).unwrap();
    }
    assert_eq!(ended(&mut voice), None);
}

/// A STUN binding request to this client, signed with its password, as
/// only someone who saw its offer can make.
fn binding_request(offer: &str, answer: &str) -> Vec<u8> {
    let attr = |sdp: &str, name: &str| {
        sdp.lines()
            .find_map(|l| l.trim_end().strip_prefix(name))
            .unwrap()
            .to_owned()
    };
    let (ufrag, pwd) = (attr(offer, "a=ice-ufrag:"), attr(offer, "a=ice-pwd:"));
    let theirs = attr(answer, "a=ice-ufrag:");
    let username = format!("{ufrag}:{theirs}");
    let message = str0m::ice::StunMessage::binding_request(
        &username,
        str0m::ice::TransId::new(),
        false,
        7,
        1_000_000,
        false,
    );
    let provider = str0m::crypto::from_feature_flags();
    let mut buf = vec![0u8; 1500];
    let n = message
        .to_bytes(Some(pwd.as_bytes()), &mut buf, |key, payloads| {
            provider.sha1_hmac_provider.sha1_hmac(key, payloads)
        })
        .unwrap();
    buf.truncate(n);
    buf
}

/// Whether the connection sends anything to `to`.
fn sends_to(voice: &mut Voice, to: SocketAddr) -> bool {
    let mut sent = false;
    for _ in 0..10_000 {
        match voice.poll() {
            Output::Wait(_) => return sent,
            Output::Transmit { to: dest, .. } => sent |= dest == to,
            _ => {}
        }
    }
    panic!("a connection that never comes to rest");
}

#[test]
fn fix07_a_stun_request_from_where_the_server_is_not_is_dropped() {
    let (mut voice, offer, answer, _) = answered();
    let request = binding_request(&offer, &answer);
    let stranger: SocketAddr = "203.0.113.9:9".parse().unwrap();
    voice.receive(Instant::now(), stranger, &request);
    assert!(
        !sends_to(&mut voice, stranger),
        "a peer-reflexive candidate was taken from a stranger"
    );
    // The same from the server's own address is answered: the request is
    // a good one.
    let server: SocketAddr = "127.0.0.1:50000".parse().unwrap();
    voice.receive(Instant::now(), server, &request);
    assert!(sends_to(&mut voice, server));
}

/// JSON that asks serde_json to read a string inside it as JSON again, and
/// that again `rounds` times, each round `deep` lists down. Read as a
/// `Value`, versions before 1.0.157 gave each round a new allowance of
/// depth and ran out of stack (RUSTSEC-2026-0650).
fn read_again(rounds: usize, deep: usize) -> String {
    let mut text = "1".to_owned();
    for _ in 0..rounds {
        let inner = serde_json::to_string(&text).unwrap();
        text = format!(
            r#"{}{{"$serde_json::private::RawValue":{inner}}}{}"#,
            "[".repeat(deep),
            "]".repeat(deep)
        );
    }
    text
}

#[test]
fn r2_29_a_value_that_asks_to_be_read_again_is_not_followed_down() {
    // The first frame a server sends, before it has proved anything, on a
    // stack no larger than the one a client reads frames on.
    let user = Identity::generate("x").unwrap().id().to_owned();
    for (rounds, deep) in [(1, 1), (6, 100), (11, 120), (14, 120)] {
        let nested = read_again(rounds, deep);
        let frames = [
            format!(
                r##"{{"t":"challenge","v":1,"server":{{"id":"{user}","name":"S","open":false,"desktop":{nested}}},"nonce":"ab","sig":"00"}}"##
            ),
            format!(
                r##"{{"t":"challenge","v":1,"server":{{"id":"{user}","name":"S","open":false,"native":{nested}}},"nonce":"ab","sig":"00"}}"##
            ),
            format!(
                r##"{{"t":"server","server":{{"id":"{user}","name":"S","open":false,"desktop":{nested}}}}}"##
            ),
        ];
        for text in frames {
            std::thread::Builder::new()
                .stack_size(2 * 1024 * 1024)
                .spawn(move || {
                    // Read or refused: either will do. It must come back.
                    let _ = Frame::parse(&text);
                })
                .unwrap()
                .join()
                .unwrap();
        }
    }
}
