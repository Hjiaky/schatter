//! The seed frames of `core/tests/damaged.rs`, copied as they are.

/// One frame of every kind the server sends, as it sends them.
pub fn frames() -> Vec<String> {
    let user = "ab".repeat(32);
    let sig = "cd".repeat(64);
    let server = format!(
        r##"{{"id":"{user}","name":"S","open":false,"version":"0.1.0","build":"abc","features":["act","msg2"],"limits":{{"content":4000,"meta":4096,"name":32,"channel_name":48,"avatar":262144,"avatar_side":1024,"upload":100000000,"upload_chunk":524288,"files_per_msg":10,"screen_mbit":8,"card":262144,"card_width":1536,"card_height":512,"cases":200,"items":640,"case_minutes":30,"cases_daily":4,"case_gift":10}},"member_invites":false,"icon":"aa","desktop":{{"version":"1.0.0"}},"native":{{"version":"0.2.0","linux":{{"url":"/desktop/schatter-native-0.2.0-x86_64.AppImage","sha256":"ab","size":3}}}}}}"##
    );
    let member = format!(
        r##"{{"id":"{user}","name":"Mo","role":"mod","online":true,"muted_until":5,"groups":["g1"],"avatar":"aa","card":"{user}","skin":{{"tier":4,"seed":4294967295,"heat":1000}}}}"##
    );
    let channel = r##"{"id":"c1","name":"general","kind":"text","position":1,"last_seq":4,"read_seq":2,"mentions":1,"topic":"t","can":["view","send"],"restricted":true}"##;
    let message = format!(
        r##"{{"seq":3,"id":"msg0000000000000001","channel":"c1","author":"{user}","content":"hi\nthere","meta":"{{\"reply\":\"x\"}}","ts":5,"at":6,"sig":"{sig}","edit":{{"ts":7,"sig":"{sig}"}},"reactions":[{{"e":"👍","n":2,"me":true}}],"ping":true,"files":[{{"id":"f","h":"h","n":"n"}}]}}"##
    );
    let voice = format!(
        r##"{{"user":"{user}","channel":"v1","muted":false,"deafened":true,"screen":true,"gagged":true,"listen_only":true,"viewers":["{user}"]}}"##
    );
    vec![
        format!(r##"{{"t":"challenge","v":1,"server":{server},"nonce":"abcd","sig":"{sig}"}}"##),
        format!(
            r##"{{"t":"ready","me":{member},"server":{server},"channels":[{channel}],"members":[{member}],"voice":[{voice}],"prefs":{{"server":"all"}},"groups":[{{"id":"g1","name":"crew","color":"#112233"}}],"dms":[{{"channel":"d","peer":"{user}","last_seq":1,"read_seq":null}}],"blocked":["{user}"],"dm_open":true,"soundboard":{{"slots":{{"member":4,"mod":8,"admin":16}},"sounds":[{{"id":"s","name":"n","color":"#112233","role":"member","file":"f"}}]}},"file_key":"k","storage":{{"used":1,"quota":2}},"cases":{{"n":2,"today":1,"ms":5,"worn":"00000000000000aa","items":[{{"id":"00000000000000aa","tier":0,"seed":7,"heat":12}}]}},"cases_group":"g1"}}"##
        ),
        r##"{"t":"error","code":"bad_request","message":"no","ref":"msg0000000000000001"}"##.into(),
        format!(r##"{{"t":"message","m":{message}}}"##),
        format!(
            r##"{{"t":"history","channel":"c1","messages":[{message},{message}],"more":true,"more_after":true}}"##
        ),
        format!(
            r##"{{"t":"kept","channel":"c1","messages":[{{"seq":5,"id":"msg0000000000000003","channel":"c1","author":"{user}","content":"Low Tide","meta":"{{\"ui\":{{\"v\":1,\"blocks\":[{{\"k\":\"progress\",\"at\":30,\"of\":200,\"since\":1765000000000}}]}}}}","ts":5,"at":6,"sig":"{sig}"}}]}}"##
        ),
        format!(r##"{{"t":"messages","channel":"c1","messages":[{message}],"gone":["x"]}}"##),
        format!(
            r##"{{"t":"edited","channel":"c1","id":"m","content":"c","meta":"{{}}","edit":{{"ts":7,"sig":"{sig}"}}}}"##
        ),
        r##"{"t":"file_ticket","id":"f","url":"/api/upload/x"}"##.into(),
        format!(
            r##"{{"t":"files","channel":"c1","entries":[{{"id":"f","folder":"/","name":"n","hash":"h","thumb":"t","size":5,"mime":"image/png","uploader":"{user}","ts":5,"msg":"m"}}]}}"##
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
        format!(r##"{{"t":"dm_settings","blocked":["{user}"],"dm_open":false}}"##),
        format!(
            r##"{{"t":"poke","from":"{user}","id":"pok0000000000000001","ts":5,"text":"over here","sig":"{sig}"}}"##
        ),
        r##"{"t":"poked","id":"pok0000000000000001"}"##.into(),
        format!(
            r##"{{"t":"bot_commands","channel":"c1","bots":[{{"bot":"{user}","ts":5,"commands":"{{\"v\":1,\"list\":[{{\"name\":\"deploy\",\"desc\":\"Deploy\",\"args\":[{{\"name\":\"target\",\"kind\":\"choice\",\"need\":true,\"options\":[{{\"id\":\"a\",\"label\":\"A\"}},{{\"id\":\"b\",\"label\":\"B\"}}]}}]}}]}}","sig":"{sig}"}}],"more":false}}"##
        ),
        r##"{"t":"commands_ok","ts":5}"##.into(),
        r##"{"t":"acl","channel":"c1","lists":{"view":["r:mod","u:x"]}}"##.into(),
        r##"{"t":"read","channel":"c1","seq":4}"##.into(),
        r##"{"t":"notify","scope":"server","level":null}"##.into(),
        format!(r##"{{"t":"member","member":{member}}}"##),
        format!(r##"{{"t":"channel","channel":{channel}}}"##),
        r##"{"t":"channel_deleted","id":"c1"}"##.into(),
        format!(r##"{{"t":"server","server":{server}}}"##),
        r##"{"t":"invite","code":"abc"}"##.into(),
        r##"{"t":"acted","id":"act0000000000000001"}"##.into(),
        format!(r##"{{"t":"members","members":[{{"id":"{user}","name":"n","gone":true}}]}}"##),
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
        format!(
            r##"{{"t":"member_info","info":{{"user":"{user}","name":"n","status":"member","joined_at":1,"invite":"c","invited_by":null}}}}"##
        ),
        format!(
            r##"{{"t":"presence","presence":{{"user":"{user}","joined_at":1,"online_since":2,"active_at":3,"devices":2,"voice":{{"since":1,"rtt":12.5,"loss_up":0.1,"bytes_up":1,"bytes_down":2,"rate_up":3,"rate_down":4}}}}}}"##
        ),
        format!(r##"{{"t":"voice_state","state":{voice}}}"##),
        r##"{"t":"voice_answer","sdp":"v=0\r\n"}"##.into(),
        r##"{"t":"voice_offer","sdp":"v=0\r\n","screen":{"video":"3","audio":"4"}}"##.into(),
        r##"{"t":"screen_codecs","accepts":["VP8","H264 42e01f 1"]}"##.into(),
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
    ]
}

