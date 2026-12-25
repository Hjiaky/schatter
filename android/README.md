# Schatter for Android

A native app in Kotlin (Jetpack Compose) on the Rust core that `native/` uses
too (`core/`). It takes the place of the app 0.2.0-rc1, keeps its
application id, its key and what it stored, and is told apart from it by its
version (0.3.0).

**There are no games in it for now.** Where a game is announced, the app says
in one line that it is played on a computer.

## How it is put together

| Path | What it is |
|---|---|
| `rust/` | the crate behind JNI, a workspace of its own. `engine.rs` runs a connection per server and gathers what changed; `chat.rs`, `voice.rs`, `media.rs` (what is fetched), `upload.rs` (what is sent), `ephemeral.rs` are an area each, with its commands and updates; `skin.rs` draws the pictures out of cases with the native client's crate (`native/crates/skin`); `pure.rs` answers questions that need no server; `jni.rs` is the door |
| `app/…/core/` | the other side of the door: `Core.kt` keeps the state as flows and sends commands, `Wire.kt` the protocol's shapes, `State.kt` the app's, `Lookups.kt` asks for what a message on the screen needs and does not bring |
| `app/…/platform/` | what only a phone has: storage and the Keystore, notifications, the service of a call, sound in and out |
| `app/…/ui/` | the screens. `Nav.kt` says where one is and lists everything that can open (`Place`), `Places.kt` what draws each; `parts/` the shared controls; `theme/` colours, spaces, type |
| `locales/` | words only this app needs; `emoji.mjs` makes the German names of the emoji |

Commands go down as JSON (`{"area": "chat", "t": "say", …}`) and updates come
up the same way. An open channel is told whole once and then only as what
changed in it, and what was said and is not confirmed is kept on the Rust
side (`chat.rs`). `core.ask` sends any unsigned request of the protocol and
`core.act` any signed action, so most of moderation, files and settings needs
no Rust. Sound and pictures of a shared screen have doors of their own. So
have the files of ephemeral messages, which are held in memory and written
nowhere: what draws one also draws `Secret`, which keeps the window out of the
system's list of recent apps.

What the web client already has is not written again: the build reads its
words, themes, icons and emoji (`FromClient` in `app/build.gradle.kts`), and
the core reads messages with `native/`'s parser. So they cannot fall behind.

## Rules

- **The core trusts no server, and neither does this app** (CLAUDE.md, "The
  core trusts no server"). What comes in is a server's word: it may be too
  long, wrong, turned around or a lie. It has an end, never crashes the app,
  and what nobody signed is shown as that.
- **The same words and the same behaviour as the web client.** Look up in
  `client/src` how a thing behaves before building it. New words only where a
  phone needs its own, in both `locales/`.
- **Made for a thumb.** What is a menu or a dialog on a desk is a `Sheet`; a
  long press is the right click; nothing one presses is lower than `Touch`.
- Only the names of `ui/theme` and the parts of `ui/parts`: no colour, size or
  text style of a screen's own, and no Material.
- The bar of a screen in the middle starts with `MenuButton()` (`ui/shell`): it
  opens the list, and is not there where a wide window has the list in view.
  Whatever moves sideways inside takes the finger from the drawers by itself.
- Everything one can press says what it does to a screen reader; motion stops
  where `LocalCalm` says so.
- Comments and commit messages as in the rest of the repository: plain
  sentences that say why.

## Notifications without a push service

Schatter has no push server and uses nobody else's, so a phone hears of a
message only while it is connected. The person chooses (behind the bell, and
told once when they come back to something that was said to them meanwhile):

- **off**, as it is at first: Android pauses the app soon after it is left,
  and what was written shows when it is opened again;
- **staying connected**: `ConnectedService` keeps the app running, with a
  quiet notification, also after the phone was started again. Its type is
  `specialUse`, because no other one would be true (`platform/Connected.kt`).

What is told is decided as in the web client (`platform/Attention.kt`, the
list in `platform/InboxList.kt`) and shown by `platform/Notifier.kt`. One
thing is the phone's own: connected again after a gap while nobody looks, it
reads up on what is unread and puts it through the same rules.

## Building and testing

Needs the Android SDK (platform 37), a JDK 21, Rust 1.95 and, for an APK, the
NDK 29.0.14206865 (`sdkmanager 'ndk;29.0.14206865'`) and the Rust targets
`aarch64-linux-android`, `armv7-linux-androideabi`, `x86_64-linux-android`.

```bash
(cd rust && cargo fmt && cargo clippy --all-targets && cargo test)
./gradlew :app:testDebugUnitTest -Pabi=x86_64
./gradlew :app:assembleRelease -Pabi=arm64-v8a
```

The unit tests need no phone: they load the core built for this computer.
`ServerTest` goes the whole way to a real server; `Screenshots` draws the
screens into `app/screenshots/`, for a person to look at. `Script.kt` has a
server with people in it for tests of a screen, and records what the app sends.
