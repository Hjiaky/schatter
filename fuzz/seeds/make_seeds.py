#!/usr/bin/env python3
"""Writes the seed corpora of the byte-level targets (`client_frame`,
`media`) from frames shaped as in server/tests/protocol.rs. Run from the
repository root: python3 fuzz/seeds/make_seeds.py"""
import base64, hashlib, json, os, pathlib

root = pathlib.Path(__file__).resolve().parent.parent
U = "ab" * 32
C = "0123456789abcdef01234567"
M = "msg0000000000000001"
SIG = "cd" * 64
TS = 1_700_000_000_000
H = "ef" * 32
sdp = (root.parent / "server/tests/fixtures/chrome_offer.sdp").read_text()
png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR" + bytes([0, 0, 1, 0, 0, 0, 0, 0x80])
gif = b"GIF89a\x40\x00\x20\x00rest"
jpeg = bytes([0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2, 0xff, 0xc2, 0, 17, 8, 0, 200, 1, 44])
b64 = lambda b: base64.b64encode(b).decode()
meta = json.dumps({"re": M, "at": [U], "all": True,
                   "files": [{"h": H, "n": "a.png", "s": 10, "m": "image/png", "w": 2, "ht": 2}],
                   "dir": "/a/"}, separators=(",", ":"))
eph_meta = json.dumps({"files": [{"h": H, "n": "a.bin", "s": 10, "m": "x/y"}]}, separators=(",", ":"))
actions = [
    {"k": "leave"}, {"k": "role", "user": U, "role": "admin"},
    {"k": "timeout", "user": U, "until": TS, "reason": "r"},
    {"k": "kick", "user": U, "reason": "r"},
    {"k": "ban", "user": U, "until": TS, "reason": "r", "purge": 3600000, "block_addr": True},
    {"k": "unban", "user": U}, {"k": "voice_mute", "user": U, "on": True},
    {"k": "voice_kick", "user": U}, {"k": "invite_revoke", "code": "abcd"},
    {"k": "invite_create", "max_uses": 1, "expires_in": 3600},
    {"k": "channel_create", "name": "x", "kind": "voice", "view": [U]},
    {"k": "channel_delete", "id": C},
    {"k": "file_move", "file": H, "from": "/", "folder": "/a/", "name": "b.png"},
    {"k": "file_delete", "file": H, "name": "a.png"},
    {"k": "channel_update", "id": C, "name": "n", "topic": "t", "position": 2},
    {"k": "acl_set", "channel": C, "perm": "view", "subjects": ["members", U]},
    {"k": "group_create", "name": "g", "color": "#ff0000"},
    {"k": "group_update", "id": C, "name": "g2", "color": "#00ff00"},
    {"k": "group_delete", "id": C}, {"k": "group_member", "group": C, "user": U, "on": True},
    {"k": "server_update", "name": "s", "invites_by": "member"}, {"k": "tables", "on": True},
    {"k": "cases", "on": True, "group": C}, {"k": "case_gift", "user": U, "n": 3},
]
frames = [
    {"t": "hello", "nonce": "00" * 32},
    {"t": "auth", "user": U, "sig": SIG, "name": "Ada", "host": "127.0.0.1:1", "invite": "x", "claim": None},
    {"t": "send", "channel": C, "id": M, "ts": TS, "content": "hi", "sig": SIG},
    {"t": "send", "channel": C, "id": M, "ts": TS, "content": "hi", "meta": meta, "sig": SIG},
    {"t": "edit", "channel": C, "id": M, "ts": TS, "content": "x", "meta": meta, "sig": SIG},
    {"t": "delete", "channel": C, "id": M, "ts": TS, "sig": SIG},
    {"t": "react", "channel": C, "id": M, "emoji": "👍", "on": True, "ts": TS, "sig": SIG},
    {"t": "poke", "to": U, "id": M, "ts": TS, "text": "hey", "sig": SIG},
    {"t": "eph", "channel": C, "id": M, "ts": TS, "ttl": 60, "content": "x", "meta": eph_meta, "sig": SIG},
    {"t": "eph_piece", "id": M, "file": 0, "at": 0, "data": b64(b"0123456789")},
    {"t": "eph_cancel", "id": M},
    {"t": "invite_list"}, {"t": "bans_get"}, {"t": "audit_get", "before": TS, "limit": 10},
    {"t": "member_info", "user": U}, {"t": "presence_get", "user": U}, {"t": "active"},
    {"t": "set_avatar", "data": b64(png)}, {"t": "set_avatar", "data": None},
    {"t": "set_card", "data": b64(gif)}, {"t": "set_icon", "data": b64(jpeg)},
    {"t": "case_open"}, {"t": "case_wear", "id": "x"}, {"t": "case_drop", "id": "x"},
    {"t": "case_craft", "ids": ["x"] * 10},
    {"t": "sound_add", "name": "s", "color": "#fff000", "role": "member", "data": b64(b"OggS\0\0")},
    {"t": "sound_update", "id": "x", "name": "s", "color": None, "role": "mod"},
    {"t": "sound_delete", "id": "x"}, {"t": "sound_slots", "member": 1, "mod": 2, "admin": 3},
    {"t": "members_get", "ids": [U]},
    {"t": "history", "channel": C, "before": 5, "after": 1, "around": M, "limit": 50},
    {"t": "messages_get", "channel": C, "ids": [M]},
    {"t": "dm_open", "user": U}, {"t": "block", "user": U, "on": True},
    {"t": "dm_policy", "allow": "everyone"}, {"t": "dm_archive", "channel": C, "on": True, "seq": 3},
    {"t": "acl_get", "channel": C}, {"t": "read", "channel": C, "seq": 4},
    {"t": "notify_set", "scope": C, "level": "mentions"},
    {"t": "file_begin", "id": M, "channel": C, "size": 10, "sha256": H},
    {"t": "file_cancel", "id": M}, {"t": "files_list", "channel": C},
    {"t": "reactions_get", "id": M}, {"t": "set_name", "name": "Ada"},
    {"t": "channel_create"}, {"t": "set_role"},
    {"t": "voice_join", "channel": C, "sdp": sdp}, {"t": "voice_sdp", "sdp": sdp},
    {"t": "voice_leave"}, {"t": "voice_state", "muted": True, "deafened": False},
    {"t": "screen_start", "audio": True}, {"t": "screen_stop"},
    {"t": "screen_start", "audio": False, "title": "Factorio"},
    {"t": "screen_title", "title": "Factorio"}, {"t": "screen_title", "title": ""},
    {"t": "screen_watch", "user": U, "watch": True},
    {"t": "watch", "user": U, "kind": "camera", "on": True, "layer": "m"},
    {"t": "camera_start", "layers": ["l", "m", "h"]},
    {"t": "screen_start", "audio": True, "layers": ["l", "h"]},
    {"t": "table_join", "id": "table0000000001", "channel": C},
    {"t": "table_leave", "id": "table0000000001"},
    {"t": "table_send", "id": "table0000000001", "data": b64(b"move e2e4")},
]
for a in actions:
    frames.append({"t": "act", "id": M, "ts": TS, "act": json.dumps(a, separators=(",", ":")), "sig": SIG})

def write(target, items):
    d = root / "corpus" / target
    d.mkdir(parents=True, exist_ok=True)
    for b in items:
        (d / hashlib.sha1(b).hexdigest()).write_bytes(b)

write("client_frame", [json.dumps(f, ensure_ascii=False).encode() for f in frames]
      + [json.dumps(a).encode() for a in actions])
jpeg_canvas = bytes([0xff, 0xd8, 0xff, 0xe0, 0, 16]) + b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0" \
    + b"".join(bytes([0xff, 0xdb, 0, 67, t]) + bytes([1] * 64) for t in (0, 1)) \
    + bytes([0xff, 0xc0, 0, 17, 8, 0, 30, 0, 40, 3])
write("media", [png, gif, jpeg, jpeg_canvas, b"OggS\0rest", b"RIFF\x10\0\0\0WAVEfmt ",
                b"ID3\x04rest", bytes([0xff, 0xfb, 0x90, 0]), b"\0\0\0\x20ftypM4A ",
                b"RIFF\0\0\0\0WEBPVP8 ", b"\0\0\0\x1cftypavif", b"\0\0\0\x20ftypisom",
                bytes([0x1a, 0x45, 0xdf, 0xa3, 1]), b"fLaC\0\0"])
print("seeds written")
