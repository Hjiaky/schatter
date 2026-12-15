# Review, round 2 (2026-12-15): findings as they came in

One table per reviewer, condensed from its report. `run` = reproduced or
measured, `read` = from the code alone.

## 28 Docs against code

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-28-1 | Med | run | `SECURITY.md:10-12` sends reporters to GitHub's private vulnerability reporting, which is off on the public repository: no private channel exists | Enable it in the repository's security settings, or name a contact |
| R2-28-2 | Med | read | `ARCHITECTURE.md:763` and `testing.md:79-80,87` say the release does not run `check.mjs --packaged`; `release.yml:46` does, and gap 31 says so | Delete the stale sentences |
| R2-28-3 | Med | run | `testing.md` counts drifted: hostile-server 24→26, desktop check 24→25 (`trim` missing), `rtc.rs` 6→7, server unit tests 126→127 | Update; see idea below |
| R2-28-4 | Med | read | `native/RELEASE.md:129,178`: `interop.sh` "20 checks", it makes 24 | 24 |
| R2-28-5 | Med | read | `native/RELEASE.md:22`, `LOOK.md:88`: "eight" themes, there are nine | nine |
| R2-28-6 | Low | read | `LOOK.md:32-34` says terms get a dotted line; `rich.rs:323` draws a solid one | Move to the differences |
| R2-28-7 | Low | run | Gap 31 says `msrv`, `native-lock`, `docker`, `audit.yml` had not run; all have run and passed | Drop the sentence |
| R2-28-8 | Low | read | CHANGELOG stops at 0.1.13; five shipped changes since are unlisted; 0.1.8's "an ability of their own" was replaced | An "Unreleased" section |
| R2-28-9 | Low | read | `native/RELEASE.md`: tag `native-v0.1.0-rc.2` (:236), `tests/loopback.rs` path (:216), "after 0.1.0" (:156) stale | Correct |
| R2-28-10 | Low | read | Components diagram: `auth.rs` described as holding the signed strings (they are in `proto/`); `lib.rs` line cut off; `main.rs` missing | Reword |
| R2-28-11 | Low | read | `desktop/memory.mjs` not in `testing.md`; `docs/readme/social.png` referenced nowhere; schrottdrift README "about 94 kB" is now 100 644 B | One line each |
| R2-28-12 | Low | read | Since 33c71eb the native window is see-through only where `icon::see_through()` holds; `ARCHITECTURE.md:1143-1153`, `LOOK.md:103-106` do not say so | Say so |

Ideas: a `docs.check.mjs` that holds each count in the docs against one made
from the source (or drop exact counts from prose); one place for "which
workflow runs which check"; a docs line in CONTRIBUTING.

Seen in passing: `audit` failed on main on 2026-12-14 (both cargo jobs); the
comment on migration 16 may not hold if `regular` shipped before v15.

## 34 Privacy and the life of data

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-34-1 | Med | run | Deleted and edited-away text stays readable in `schatter.db`: no `secure_delete` (`db.rs:529-531`). A deleted channel left 2928 of 3000 messages in free pages; with the pragma on, 0, at no measurable cost | `conn.pragma_update(None, "secure_delete", "ON")` in `init`; `wal_checkpoint(TRUNCATE)` after purges; a test that greps the file |
| R2-34-2 | Med | run | "Photos lose their location data" holds only for JPEG and PNG (`client/src/lib/files.ts:107`, `native/src/fetch.rs:491`); WebP and HEIC/AVIF go up with GPS | Strip RIFF `EXIF`/`XMP ` from WebP; drop the Exif item or warn for HEIC/AVIF/TIFF; README names the formats |
| R2-34-3 | Low | read | The web client's `schatter.inbox` and `schatter.mine` keep text that was purged, edited away, or deleted while offline (`server.svelte.ts:1321`, `:2043`, `inbox.svelte.ts`) | Clear on `purged`, update on `edited`, reconcile against history |
| R2-34-4 | Low | read | `.pre-vN` database copies (`db.rs:2590-2628`) are kept forever and hold everything since deleted; README silent | Document, log at start, or expire |
| R2-34-5 | Low | read | `presence_get` (`app.rs:572-601`, `ws.rs:1021`) gives any member exact `online_since`, device count, voice RTT, loss and byte rates of anyone | Round, restrict to self and moderators, or document |
| R2-34-6 | Low | read | Native `store.rs:535` keeps a removed server's address, name and key in `server.json` | "Forget this server", or document |
| R2-34-7 | Info | read | Nothing says what is kept after someone leaves; no way to erase a person | A "What a server keeps" section; `--forget-member` |
| R2-34-8 | Info | read | A file a moderator deleted is still named with size and hash in the message's signed `meta` | Note in gap 14 |

Seen in passing: `presence_get` answers about a member who has blocked the asker (area 08).
