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
| `rust/` | the crate behind JNI, a workspace of its own. `engine.rs` runs a connection per server and gathers what changed; `chat.rs`, `voice.rs`, `media.rs` (what is fetched), `upload.rs` (what is sent), `ephemeral.rs`, `encrypted.rs`, `sounds.rs` are an area each, with its commands and updates; `sound/` reads sound files, with the native client's reader; `skin.rs` draws the pictures out of cases with the native client's crate (`native/crates/skin`); `pure.rs` answers questions that need no server; `jni.rs` is the door |
| `app/…/core/` | the other side of the door: `Core.kt` keeps the state as flows and sends commands, `Wire.kt` the protocol's shapes, `State.kt` the app's, `Lookups.kt` asks for what a message on the screen needs and does not bring |
| `app/…/platform/` | what only a phone has: storage and the Keystore, notifications, the service of a call, sound in and out |
| `app/…/ui/` | the screens. `Nav.kt` says where one is and lists everything that can open (`Place`), `Places.kt` what draws each; `parts/` the shared controls; `theme/` colours, spaces, type |
| `locales/` | words only this app needs; `emoji.mjs` makes the German names of the emoji |

Commands go down as JSON (`{"area": "chat", "t": "say", …}`) and updates come
up the same way. An open channel is told whole once and then only as what
changed in it, and what was said and is not confirmed is kept on the Rust
side (`chat.rs`). `core.ask` sends any unsigned request of the protocol and
`core.act` any signed action, so most of moderation, files and settings needs
no Rust. Sound and pictures of a watched screen or camera have doors of their own. So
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

## Encrypted channels

The core does them (docs/ARCHITECTURE.md, "Encrypted channels"); the app shows how they stand, in the web
client's words (`ui/Encrypted.kt` has all of them). `rust/src/encrypted.rs` hands over what is known of them,
whole whenever it changed, and gives each press the id Kotlin knows. A channel is one by its **id**
(`isEncrypted`, 32 hex digits), whatever a server says of it, so a test's ordinary channel needs an id of 24.

**Nothing takes the place of one that went.** `AppState.channelOf` keeps naming it, also after the app was
ended and started again; then `Vanished` (`ui/shell/Shell.kt`) stands in the middle, without a field, until
the person picks a channel. Whoever adds a way to open a channel, or something that falls back to another
one, goes through `channelOf`. `EncryptedTest` tries the ways one can go, and `NotifierTest` the answer
written into a notification, which goes to that channel at once or nowhere.

**What the phone keeps of them** lies in `no_backup/devices`, which Android takes into no backup and to no
other phone, sealed by the core with 32 bytes. Those are in the preferences, sealed with a key of the
Keystore's of their own (`schatter-devices`), and go to the core as bytes and in no text (`Store.deviceKey`).

- The Keystore **lost** the key: the folder is emptied and a new key made. The phone is a new device then,
  says so (`DeviceNews`), and comes back in by itself if another device of its person is in the channel, else
  a keeper lets it in again.
- The Keystore **does not answer** now: nothing is touched, there are no encrypted channels until the next
  start, and it is said. Never is the core given a folder without a key: it would write there openly.

A phone that is no device any more, taken back from another one or copied twice within a day, is listed no such
channels when the app starts. So that is said in their place, on top of the list and in the settings, with the way
to have it used again; a copy is told apart, in its own words. Copied once, it comes back by
itself as after any lost connection.

A server that is taken off the list leaves what was read there; who leaves the server takes it along, and so
does removing the identity from the phone.
What is written in such a channel is in no list on the phone in the clear: the bell's list is kept without
the words, and drafts are in memory alone.

Notifications are made after opening, by the rules every channel has. After a gap a channel is read up on
once it has caught up (`Notifier.missedSealed`).

`rust/tests/encrypted.rs` goes through all this with the real server, and ends the app with SIGKILL in the
middle of its work; `EncryptedScreens` draws the screens into `app/screenshots/encrypted-*.png`.

Left open: that one's identity is used on a new device is said in the app and not by a notification. What was
written while a channel waited for its key is in memory until it goes out or the core gives it up after two
minutes, and lost if the system ends the app before.

## Cameras

The cameras of others are shown as in the web client: a still of everyone
whose camera is on, for who is in the call (`Cameras` in `ui/voice/Stage.kt`),
and live on the page a watched screen has too (`ScreenPage`), one at a time.
A camera goes through the same door as a screen, under `camera:` and the id
(`voice::camera`, `VoiceState.cameraKey`).

Where a screen or a camera comes in several sizes, the app asks for the one
it draws, smaller in the small window beside other apps and where the phone's
line needs it, by the rules of the core (`schatter_core::layers`, which the
native client goes by too). The button beside the volume chooses otherwise.
The app sends no picture, so there is none it could send in several sizes.

The phone's own camera is not sent. The app encodes no video at all yet, not
its screen either, so it would be the first: Camera2, an encoder of the
phone's (`MediaCodec`, which differs from maker to maker in the H.264 it
writes, while the core sends constrained baseline and has to switch to VP8 for
a viewer without it), turning the picture with the phone, a foreground service
of the type `camera` for when the app is left, and a permission that must not
be asked before the press. None of that can be tried without phones, and what
is wrong there is a picture that others see. Until it is built, whoever wants
to be seen from a phone opens the server in its browser.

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
`rust/tests/sealed.rs` writes encrypted messages with a second person over a
real server and looks for their words in its directory; `SealedTest` draws
such a conversation.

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
where Rust has a larger type for it. What the worker sends goes through
`engine::at_once`, which never waits: a `Handle` awaited in the worker holds
up every server, and a task made for each request is a pile a server can grow.

Left open: a server that lists more than fits (some 10 000 members) is shown
with those who are online first, and the rest left out without a word. In a
channel of very long messages (more than 4 MB of them held, above 2 kB each on
average) one cannot read further back than that.

## What it keeps

`platform/Store.kt` keeps everything in the preferences `schatter`, under the
names 0.2.0-rc1 used, so an update finds what that version left (`StoreTest`).
Identities are sealed with the Keystore's key `schatter-identity`. One that
does not open is said, never written over, and tried again at each start:
`identity.aside` holds those another one took the place of, and a file Android
cannot read is copied to `schatter.unreadable.<time>.xml` beside it.

An identity goes into a file with a password on it or without
(`ui/setup/IdentityFile.kt`; the form of it is the core's, `core/src/idfile.rs`),
and the password is asked for at the first start and in the settings. A file with
one costs the phone 64 MiB of memory and a moment to open, and never more than
one is worked out at a time. A password is held as
long as its sheet is up. It cannot be wiped as in Rust: Java's texts stay in
memory until the garbage collector takes them.

Direct messages are encrypted and opened by the core
(`docs/design/dm-encryption.md`): what comes to Kotlin is the text, with
`seal` beside it, also while the app is in the background and a notification
is made of it. Whom nothing is written to in the clear any more is in the file
`sealed-dms` in the app's own folder, written by the core
(`Config.keep`). It holds the starts of people's ids and of conversations', and names nobody else; it is no
secret and goes with the app.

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
