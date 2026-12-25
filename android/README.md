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
| `rust/` | the crate behind JNI, a workspace of its own. `engine.rs` runs a connection per server and gathers what changed; `chat.rs`, `voice.rs`, `media.rs` are an area each, with its commands and updates; `pure.rs` answers questions that need no server; `jni.rs` is the door |
| `app/…/core/` | the other side of the door: `Core.kt` keeps the state as flows and sends commands, `Wire.kt` the protocol's shapes, `State.kt` the app's |
| `app/…/platform/` | what only a phone has: storage and the Keystore, notifications, the service of a call, sound in and out |
| `app/…/ui/` | the screens. `Nav.kt` says where one is and lists everything that can open (`Place`), `Places.kt` what draws each; `parts/` the shared controls; `theme/` colours, spaces, type |
| `locales/` | words only this app needs |

Commands go down as JSON (`{"area": "chat", "t": "say", …}`) and updates come
up the same way. `core.ask` sends any unsigned request of the protocol and
`core.act` any signed action, so most of moderation, files and settings needs
no Rust. Sound and pictures of a shared screen have doors of their own.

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
- Everything one can press says what it does to a screen reader; motion stops
  where `LocalCalm` says so.
- Comments and commit messages as in the rest of the repository: plain
  sentences that say why.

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

## What a server can do to it

The core holds a server to bounds made for a computer. `rust/src/bounds.rs`
holds what is handed to Kotlin to what a phone can take in: an update is at
most 8 MB, 16 MB of them wait at most, a log is cut to its newest 4 MB (it
then says that there is more), numbers fit the types of `Wire.kt`, and a list
that is drawn by an id holds each id once. `rust/src/engine.rs` lets no server
hold up another: a connection has two events in the worker's queue, a server
whose changes take long to tell waits four times as long before the next, and
what a server does not take off its queue is refused, not waited for. A server
that names another id than the one it proved, or that removed someone, is not
gone to again by itself. `rust/tests/hostile.rs` tries each of these;
`HostileTest` goes on into Kotlin.

A field that is a new number or list in `Wire.kt` needs a line in `bounds.rs`
where Rust has a larger type for it.

Left open: a server that lists more than fits (some 10 000 members) is shown
with those who are online first, and the rest left out without a word.

## What it keeps

`platform/Store.kt` keeps everything in the preferences `schatter`, under the
names 0.2.0-rc1 used, so an update finds what that version left (`StoreTest`).
Identities are sealed with the Keystore's key `schatter-identity`. One that
does not open is said, never written over, and tried again at each start:
`identity.aside` holds those another one took the place of, and a file Android
cannot read is copied to `schatter.unreadable.<time>.xml` beside it.

There is no link the app opens by itself. A server's address is anyone's, and
Android hands links of a site only to the app that site names; so an invite is
shared to the app, pasted, or scanned.

## Releasing

`versionName` and `versionCode` in `app/build.gradle.kts`, and `version` in
`rust/Cargo.toml`, go up together. The key comes from the environment:

```bash
export SCHATTER_KEYSTORE=/path/to/keystore SCHATTER_KEYSTORE_PASSWORD=… \
       SCHATTER_KEY_ALIAS=… SCHATTER_KEY_PASSWORD=…
./gradlew --no-configuration-cache :app:assembleRelease
release/check.sh app/build/outputs/apk/release/*.apk
```

It has to be the key of 0.2.0-rc1, or the app does not install over that one.
Without it the APKs are signed with the debug key and named `-devkey`.
`check.sh` looks into what R8 left: the names Rust calls, the readers of the
JSON, the layout for pages of 16 kB, the signature and the sizes.

`.github/workflows/android.yml` does the same for a tag `android-v<version>`,
with the keystore as base64 in the secret `ANDROID_KEYSTORE_BASE64` and the
other three under their names above; without them it builds nothing and says
so. It publishes nothing: the APKs are the run's artifact.
