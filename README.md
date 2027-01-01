<p align="center">
  <img src="docs/readme/head.png" width="880" alt="Schatter. Voice and text chat for the people you know, on a server you run yourself. Below that, the app: a text channel with a short conversation, and three people in a voice channel next to it.">
</p>

Schatter is voice and text chat for communities: self-hosted, free software,
no third party involved anywhere, unless the operator and you both ask for
notifications through your browser's push service. One binary holds the server, the voice
engine and the web client, and there are no accounts: your identity is a key
made on your own device.

It takes the good parts of TeamSpeak (your own server, an identity you own,
voice rooms that are simply there and fast) and of Discord (text channels
with history, many communities in one client, join by link) and puts them in
one small program.

<table>
  <tr>
    <td width="33%"><img src="docs/readme/share.png" alt="A shared screen in a voice channel, with one person watching"></td>
    <td width="33%"><img src="docs/readme/pool.png" alt="A game of pool at a table in a text channel"></td>
    <td width="33%"><img src="docs/readme/themes.png" alt="The nine themes in the settings"></td>
  </tr>
  <tr>
    <td>Share a screen. Nobody receives it until they click watch.</td>
    <td>Play a round of pool with a channel.</td>
    <td>Nine themes, and an accent colour of your own.</td>
  </tr>
</table>

**Status: early.** What a community needs every day works end to end: text with
files, direct messages, voice, screen sharing, moderation, a desktop app, an
app for Android. Direct messages are end-to-end encrypted; channels and voice
are not yet. Not built: search, an app for iPhones, federation.
See the [roadmap](docs/ARCHITECTURE.md#roadmap).

## What it does today

- **One binary.** Server, voice engine and web client in a single executable.
  One data directory: a SQLite file, and next to it the files people attach.
  One port number (TCP for the app, UDP for voice).
- **No accounts.** Your identity is a key pair created on your device. No
  e-mail, no password, nothing to register. The desktop programs and the
  Android app keep it sealed by the system's keyring, and the file you take
  it along in can have a password on it. The same identity works on every
  server, and you can back it up as a file.
- **Many servers, one client.** Connect to as many servers as you like at
  once.
- **Drop-in voice.** Double-click a voice channel and you are talking. Opus audio is
  forwarded packet by packet, never mixed or buffered on the server. Voice
  activity or push-to-talk, per-person volume, mute and deafen. Every voice
  channel has a chat of its own as well.
- **Screen sharing** inside voice channels, with the screen's sound in stereo
  where the browser can capture it. Share as text (kept sharp) or as a game
  (kept smooth, 60 fps); resolution, frame rate and bitrate are your choice.
  Nobody receives a stream they did not click on. A share can say what it
  shows ("Oxo is showing: Factorio"): the desktop app offers the window's
  title, which you see, change or remove, or switch off for good.
- **Cameras.** You see your picture before anyone else does. While your camera is
  on, the others in the call see a still of it, renewed every half minute;
  whoever clicks it sees you live. It never turns itself on.
- **A picture for each connection.** Screens and cameras are sent in more than
  one size, and everyone gets the one their window has use for. On a slow
  connection yours gets smaller, says why, and nobody else's does.
- **Text channels** with history, unread markers that follow you to your
  other devices, and signed messages: every message carries its author's
  signature, so a server cannot forge them. Edit and delete, reply, react
  with emoji, mention people. Bold, italic, code, quotes and spoilers.
- **Files.** Attach files and pictures to a message, up to the size and the
  quota the operator sets, for good or for an hour, a day or a week. Photos lose their location data before they are
  sent, unless you switch that off. Moderators sort a channel's files into
  folders, rename and delete them.
- **Direct messages** between two members of a server, end-to-end encrypted.
  They are sealed on the one device and opened on the other, with a key that
  follows from your two identities; whoever runs the server sees who writes
  to whom and when, and roughly how much, but not what. If the other person's
  Schatter is too old for it, or the server is, the conversation says that it
  is not encrypted. Once it is, a device that knows so never goes back: what
  cannot be encrypted then is not sent.
  What it does not give you: there is no forward secrecy, so whoever gets
  hold of one of the two identities can read everything written before as
  well. And in a browser the page itself comes from the server, so against
  the person who runs it the apps protect better.
- **Ephemeral messages**, with files, for what should not lie around: they go
  to whoever is connected at that moment and are kept by nobody, not by the
  server and not in the browser. Between two people they are encrypted like
  direct messages, files included.
- **Pokes**, to ask one person for their attention.
- **Bots.** A program can join with a key of its own, like a person. An admin
  marks it as a bot, and everyone sees a robot. It can put commands under its
  messages as buttons; a press says exactly what is on the button, in your
  name.
- **Invites, roles and moderation.** Join by link. Owner, admins, moderators,
  members someone vouched for, and guests. Time out, kick, ban; each such
  step is signed by whoever took it and kept in an audit log.
- **Guest mode.** Whoever joins sees the lobby and other channels opened to
  guests, from the moment they joined, and cannot upload, share a screen or
  start conversations. The rest opens once a moderator makes them a member.
- **Private channels.** For each channel, who may see it, write, react,
  attach, speak or share: everyone, or exactly the people, groups and roles
  on its list. Admins see every channel.
- **Pictures and a soundboard.** A picture for each member and for the
  server; sounds that play into the voice channel you are in.
- **Games** at tables: Pool for two and Schrottdrift (artillery on islands
  of scrap) for two to eight, at one window or with a channel. The server
  only passes the moves on; an admin switches tables on.
- **Cards and cases.** Everyone has a card with a background of their own.
  Members someone vouched for, and everyone above them, earn cases by time
  in voice and open them for backgrounds to wear; ten of one tier can be fused into one of the
  next. Opening a case is a game of chance, so a new server has them off; the
  owner switches them on in the server's settings, and can give cases.
- **A desktop app** for Linux and Windows around the same client: a tray
  icon, keys for mute, deafen and push to talk that work in other programs, notifications.
  A server can hand it out; see [below](#desktop-app-releases).
- **A native client** in Rust, without a browser inside, with the same look and
  nearly everything the web client does. Its first release is new, and nobody
  has used it on a Windows desktop yet; see
  [native/RELEASE.md](native/RELEASE.md).
- **An app for Android** in Kotlin on the same Rust core as the native client,
  with the web client's themes and words. It has no games and cannot share its
  own screen. It is new, and has been tested without a phone only; see
  [android/README.md](android/README.md).
- **English and German.**
- **Nothing phones home.** No telemetry, CDN, external fonts or external
  STUN/TURN servers. One exception, off by default: a server started with
  `--web-push` lets each person have their browser notified while no Schatter
  is open. A browser takes that only from its maker's push service (Google,
  Mozilla, Apple, Microsoft), which learns that it was sent something and
  when, and by which server, never what or from whom.

## Run it

You need Rust (1.89+), a C compiler, Node.js (22.18+) and pnpm.

```bash
pnpm --dir client install
```

```bash
pnpm --dir client build
```

```bash
cargo run --release
```

The server prints a claim link. Open it in a browser to become the owner,
then create an invite from the server menu and send it to your friends. The
link works for a day; started again later, the server prints a new one.

Open TCP and UDP port 4747 on your firewall. That is enough to try it on
`localhost`; for anything else, turn on HTTPS.

### HTTPS

Browsers only allow microphone access on HTTPS (or `localhost`), so a real
server needs a certificate. Schatter gets one by itself. Point a domain at the
machine and start it with:

```bash
cargo run --release -- --domain chat.example.org
```

It then listens on port 443 (TCP for the app, UDP for voice), obtains a
certificate from Let's Encrypt and renews it. The domain is proven over port
443 itself, so port 80 can stay closed. Binding port 443 needs privileges; on
Linux you can grant just that with
`sudo setcap cap_net_bind_service=+ep target/release/schatter`.

Other ways to get HTTPS:

- `--tls-self-signed` generates a certificate on first start. Browsers show a
  warning once. Good for a LAN or for trying things out.
- `--tls-cert chain.pem --tls-key key.pem` uses your own certificate, for
  example from a private certificate authority.
- A reverse proxy in front of plain HTTP still works: start the server with
  `--public-url https://chat.example.org` and proxy to port 4747. Voice does
  not go through the proxy; it uses the UDP port directly.

The TLS key exchange prefers the hybrid post-quantum group X25519MLKEM768.
See [what is and is not quantum-resistant](docs/ARCHITECTURE.md#encryption).

### Configuration

| Flag | Environment | Default | |
|---|---|---|---|
| `--listen` | `SCHATTER_LISTEN` | `0.0.0.0:4747`, or `:443` with HTTPS | HTTP(S) and WebSocket address |
| `--domain` | `SCHATTER_DOMAIN` | | Domain name, or several with commas between them; turns on HTTPS with an automatic certificate. People can log in through each |
| `--acme-email` | `SCHATTER_ACME_EMAIL` | | Contact address given to the certificate authority |
| `--acme-staging` | `SCHATTER_ACME_STAGING` | off | Use Let's Encrypt's test environment |
| `--tls-self-signed` | `SCHATTER_TLS_SELF_SIGNED` | off | HTTPS with a generated self-signed certificate |
| `--tls-cert`, `--tls-key` | `SCHATTER_TLS_CERT`, `SCHATTER_TLS_KEY` | | HTTPS with your own certificate (PEM) |
| `--data-dir` | `SCHATTER_DATA` | `data` | Where the database and certificates live |
| `--name` | `SCHATTER_NAME` | `Schatter` | Server name on first start |
| `--guest-mode` | `SCHATTER_GUEST_MODE` | `on` | Whether a new server starts with [guest mode](#guest-mode) and a lobby (`on` or `off`). Read on first start only |
| `--public-url` | `SCHATTER_PUBLIC_URL` | derived from the first `--domain` | Public base URL, e.g. `https://chat.example.org` |
| `--voice-port` | `SCHATTER_VOICE_PORT` | same as the HTTP(S) port | UDP port for voice |
| `--voice-ip` | `SCHATTER_VOICE_IP` | all local IPv4 addresses | Address(es) clients reach voice on; set to your public IP behind NAT |
| `--open` | `SCHATTER_OPEN` | off | Let anyone join without an invite |
| `--max-connections` | `SCHATTER_MAX_CONNECTIONS` | `4096` | Most simultaneous connections |
| `--max-connections-per-ip` | `SCHATTER_MAX_CONNECTIONS_PER_IP` | `64`; unlimited behind a proxy | Most simultaneous connections from one address (`0` = no limit) |
| `--max-connects-per-minute` | `SCHATTER_MAX_CONNECTS_PER_MINUTE` | `120` | Most new connections one address may open per minute (`0` = no limit). An IPv6 address counts as its /64 network. Behind a proxy only with `--trust-proxy`, and then for logins |
| `--max-joins-per-hour` | `SCHATTER_MAX_JOINS_PER_HOUR` | `30` | On an `--open` server: most new people admitted per hour (and three per address) |
| `--reset-owner` | | | Print a new claim link and exit, for a server whose owner lost their key. The previous owner becomes an admin |
| `--trust-proxy` | `SCHATTER_TRUST_PROXY` | off | Behind a reverse proxy that sets `X-Forwarded-For`: take client addresses from it, which brings the per-address limit back. Never without such a proxy: the header is then whatever the client sends |
| `--screen-max-mbit` | `SCHATTER_SCREEN_MAX_MBIT` | `20` | Highest bitrate accepted for one screen share |
| `--camera-max-mbit` | `SCHATTER_CAMERA_MAX_MBIT` | `2.5` | Highest bitrate accepted for one camera |
| `--max-video-publishers` | `SCHATTER_MAX_VIDEO_PUBLISHERS` | `16` | Most screens and cameras shown at once in one voice channel, together |
| `--max-upload-mb` | `SCHATTER_MAX_UPLOAD_MB` | `25` | Largest file one upload may carry |
| `--upload-daily-mb` | `SCHATTER_UPLOAD_DAILY_MB` | `500` | Most one member may start uploading per day (UTC) |
| `--storage-quota-gb` | `SCHATTER_STORAGE_QUOTA_GB` | `5` | Room for all uploaded files together |
| `--storage-member-mb` | `SCHATTER_STORAGE_MEMBER_MB` | a tenth of `--storage-quota-gb`, at least `--max-upload-mb` | Room for the files of one member: what they uploaded and attached, and what they are uploading (`0` = no share, so one member can fill the room for everyone) |
| `--no-uploads` | `SCHATTER_NO_UPLOADS` | off | Refuse all file uploads |
| `--no-tables` | `SCHATTER_NO_TABLES` | off | Keep tables (the games) off whatever the server's setting says; nobody can switch them on while it is given |
| `--web-push` | `SCHATTER_WEB_PUSH` | off | Let members switch on notifications that reach their browser while no Schatter is open, through the push service of the browser's maker. Needs HTTPS, and the server must be able to reach these services |
| `--text-daily-kb` | `SCHATTER_TEXT_DAILY_KB` | `5000` | Most text one member may write per day (UTC), in kB: messages and edits (`0` = no limit) |
| `--max-bans` | `SCHATTER_MAX_BANS` | `10000` | Most bans in force at one time (`0` = no limit) |

The limits among these are set where the server is started and nowhere
else: nothing in the app shows or changes them, and no role can.

### Guest mode

Everyone who joins is a guest until a moderator makes them a member. With
guest mode on, a guest sees only the channels opened to guests (**Visible
to: everyone, guests included** in a channel's settings), and in them only
what was written since they joined. A new server starts with it on and with
such a channel, "Lobby", in which guests can talk and write.

A server from before guest mode keeps it off until its owner switches it on
in the server settings. Until now nobody had to be made a member, so
everyone who never was would become a guest, however long they have been
there. The switch therefore offers to make everyone there a member first:
leave that ticked, unless you want to go through the list yourself. It also
offers to make the lobby; without a channel open to guests, a guest sees
none at all. Channels without a list of their own are for members and up
from then on.

### Docker

```bash
docker build -t schatter .
```

```bash
docker run -d --name schatter -p 443:443/tcp -p 443:443/udp -v schatter-data:/data -e SCHATTER_DOMAIN=chat.example.org -e SCHATTER_VOICE_IP=YOUR.PUBLIC.IP schatter
```

`SCHATTER_VOICE_IP` is required in a container, because the server cannot see
the host's address from inside.

The image runs as UID and GID 10001. For a directory on the host instead of a
volume, prepare it with
`sudo install -d -o 10001 -g 10001 -m 700 /srv/schatter`. Its health check
asks `/api/info` and reads the same variables as the server
(`SCHATTER_LISTEN`, `SCHATTER_DOMAIN`, `SCHATTER_TLS_SELF_SIGNED`,
`SCHATTER_TLS_CERT`); a server configured by command-line flags instead needs
a `--health-cmd` of its own, or `--no-healthcheck`. Under `--domain` it is
unhealthy until the first certificate is there. The base images are pinned
by digest; the Dockerfile says how to move them.

### Back up and restore

Everything a server is lives in its data directory: `schatter.db` (the
server's key, every message), SQLite's journal beside it (`schatter.db-wal`,
`schatter.db-shm`) and `files/` (what people attached).

- Stop the server, then copy the whole directory. That is the back-up.
- Do not copy `schatter.db` alone while the server runs: what was written
  last is in `schatter.db-wal`, and the copy can be an empty database.
- To restore, put the whole directory back and start the server.

The server looks after two mistakes here. One data directory is one
server's: a second one started on it stops with a message, before it touches
the database. And a server that finds an empty database next to stored files
does not start: it would be a new server, with a new key, and the files
would belong to nothing. It says so and removes nothing.

## Desktop app: releases

The desktop app (`desktop/`) is released as an AppImage and a Windows
installer. It and the native client (`native/`) update themselves only to
packages signed with the release key, one key for both. Make that key once, on a computer you trust, before the first release:

```bash
node desktop/sign.mjs keygen schatter-release.pem
```

Commit the line it prints as `RELEASE_KEY` in `desktop/update.js` and in
`native/src/offer.rs`: until then no app updates itself, and the release
workflow refuses to build. Keep
`schatter-release.pem` out of the repository and keep a copy of it: without it
no installed app can be updated, and whoever has it can hand every user a
program. Either store its text as the repository secret `SCHATTER_RELEASE_KEY`,
and the workflow signs whatever it built, so everyone who can push to the
repository, and every package the build uses, is trusted with it; or keep it
offline (safer), download the packages of a release you know to be
yours, sign them, and add the `.sig` files to the release:

```bash
SCHATTER_RELEASE_KEY_FILE=schatter-release.pem node desktop/sign.mjs sign Schatter-*.AppImage Schatter-*-setup.exe
```

The key can also live on a hardware token that holds an Ed25519 key for
OpenPGP (a Nitrokey 3 or Start, a YubiKey from firmware 5.2.3). No
`schatter-release.pem` exists then. Put an Ed25519 *authentication* key on it
(`gpg --card-edit`, `admin`, `key-attr` with Curve 25519, `generate`), write
`enable-ssh-support` into `~/.gnupg/gpg-agent.conf`, and let the agent show it:

```bash
export SSH_AUTH_SOCK=$(gpgconf --list-dirs agent-ssh-socket)
```

```bash
node desktop/sign.mjs agent
```

The 64 digits in front of the token's name are the `RELEASE_KEY`. Packages are
then signed with

```bash
node desktop/sign.mjs sign --agent Schatter-*.AppImage Schatter-*-setup.exe
```

The same command signs the native client's AppImage and installer
(`schatter-native-<version>-x86_64.AppImage`,
`schatter-native-<version>-windows-x86_64-setup.exe`), with the token or the
file: it tells the two apps apart by the name of the package.

A key made on the token cannot be copied off it: if the token is lost,
installed apps take no more updates and have to be installed anew. To keep a
copy, make the key with `gpg` on a computer that is offline, back it up, and
move it to the token with `keytocard`.

To cut a release:

1. Bump `version` in `desktop/package.json` and commit.
2. Tag it `v<version>` (it must match, or the workflow fails) and push the tag.

`.github/workflows/release.yml` first runs every check of
`.github/workflows/ci.yml`. Then it builds both packages, runs the app's
checks on Linux, starts the AppImage and the installed Windows app once each,
and publishes `Schatter-<version>.AppImage`, `Schatter-<version>-setup.exe`
and `SHA256SUMS` as a GitHub release. With the key as a secret it adds a `.sig`
for each package. The Windows installer carries no certificate, so Windows
warns about it.

To verify a download: `sha256sum -c --ignore-missing SHA256SUMS`. That shows a
broken download, not a replaced one: the sums lie next to what they sum. While
the repository is public, the release also carries GitHub's build provenance:
`gh attestation verify <file> --repo <owner>/<repo>` says that the file was
built by the workflow from the tagged commit. GitHub does not offer this to a
private repository, so there it is left out.

The app updates itself when its user asks it to: a server that offers a
newer version (below), signed with the release key, is named in a notice with
an Update button. It needs
HTTPS, and on Linux an AppImage in a directory the user may write to.

A server offers the app to its users when the two files are in
`data/desktop/` next to its database, under exactly these names. Put the `.sig`
of each beside it: without it browsers still get the download, but no app is
told of the version. A server from before the signatures does not pass them on:
update the server too. The server
reads that directory at start only: restart it after copying new files.

The native client (`native/`) is offered the same way: its workflow
(`native.yml`, on a tag `native-v<version>` that must match
`native/Cargo.toml`) runs its checks, makes
`schatter-native-<version>-x86_64.AppImage` and
`schatter-native-<version>-windows-x86_64-setup.exe`, and publishes them as a
GitHub release with `SHA256SUMS` (and provenance, as above). Sign the two as
above, whether or not the key is a secret of the repository: this workflow
does not. Then put them in the same directory, each with its `.sig`. Only releases (`n.n.n`) are offered, not release candidates.
The release also has a tarball, a deb and an rpm for Linux and the Windows
program alone (`native/README.md` → "Packages"); a server lists none of
those.

With the packages of both there, the web client lets people choose, in the
settings under "About": the Rust client or the app with the web client. With
one of them there, it offers that one.

Distributions that forbid unprivileged user namespaces (Ubuntu 24.04 and
later) may refuse to start the AppImage, because Electron's sandbox needs
them. Allow it for this one program (an AppArmor profile for the AppImage) or
set `kernel.apparmor_restrict_unprivileged_userns=0`; the app does not turn
its sandbox off.

## Development

```bash
cargo run
```

```bash
pnpm --dir client dev
```

The Vite dev server proxies `/ws` and `/api` to the Rust server on port 4747.

```bash
cargo test
```

```bash
pnpm --dir client check
```

```bash
pnpm --dir client test
```

`cargo test` covers the protocol with real WebSocket clients, a real TLS
handshake, and thousands of malformed inputs to the voice engine. The server
is written for clients that do not behave, since anyone can write one: the
rules a change to it is held to are in
[Clients are not trusted](docs/ARCHITECTURE.md#clients-are-not-trusted).
`pnpm --dir client test` runs the 19 checks of the client that need no browser
(`client/scripts/*.check.mjs`, listed in `client/package.json`): among them how
messages are formatted, names, file names and what is taken out of a photo,
the offer of the desktop app, the voice gate with made-up sound, the game
host, the patch notes, cases and cards, and the connection against a server
that lies. Seventeen of them import TypeScript files as they are, which Node
does without a flag from 22.18 on; that is where the Node version above comes
from. Run `pnpm --dir client install` first.
`pnpm --dir client check` checks the types and holds the stylesheets to the design
tokens and every theme to readable contrast; how the client looks, and how to add
a theme, is in [docs/design/identity.md](docs/design/identity.md). The client speaks English
and German and follows the browser's language unless the settings say otherwise; the same
check holds every text to its translations, and how to add a language is in
[Languages](docs/ARCHITECTURE.md#languages).

The browser test starts a server and drives Chromium through claiming it,
inviting, chatting and a three-person voice call, and checks that audio
actually arrives. It needs Playwright, in the version `e2e/package.json`
names, and the Chromium that belongs to it. Once:

```bash
pnpm --dir e2e install --frozen-lockfile
```

```bash
pnpm --dir e2e exec playwright install chromium
```

(`playwright install --with-deps chromium` also installs the system libraries
that Chromium needs.) Then, with the client and the server built:

```bash
pnpm --dir client build
```

```bash
cargo build
```

```bash
node e2e/smoke.mjs
```

The test runs `target/release/schatter` if there is one and the debug build
otherwise; `SCHATTER_BIN` names another binary.

A second, short browser test runs the same client against a server that
lists fewer features, as an older server would, and checks that the client
offers and asks for nothing such a server does not list:

```bash
node e2e/older.mjs
```

Three more, with the same needs, put the client in front of a server that
lies: `node e2e/hostile.mjs` (what nobody signed is not used),
`node e2e/render.mjs` (what a server's colours, links and marks can make the
page draw) and `node e2e/voice-local.mjs` (what the browser's voice keeps
running, and what it takes from a server). `node e2e/bots.mjs` goes through
what bots can and cannot do, `node e2e/fuse.mjs` through fusing ten items
into one, `node e2e/camera.mjs` through what a camera shows, and to whom,
`node e2e/push.mjs` through notifications with no client open. What each test covers, and what CI
runs, is in [docs/testing.md](docs/testing.md).

## How it works

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) covers the identity model, the
protocol, the voice engine, the security properties and the plan for
end-to-end encryption of channels and voice, federation and **scatter mode** — keeping communities
reachable through relays and mesh networks when servers or the internet are
blocked.

## Security and contributing

A hole in Schatter is reported in private first:
[SECURITY.md](SECURITY.md). What a change has to hold to, and how to check
it, is in [CONTRIBUTING.md](CONTRIBUTING.md).

## License

Copyright © 2026 the Schatter authors.

[AGPL-3.0-or-later](LICENSE). If you run a modified Schatter for others, you
share your changes with them. The client names where its source is under
Settings → About; a changed one is built with the address of its own:
`SCHATTER_SOURCE=https://… pnpm --dir client build`.

The web client contains RNNoise (BSD-3-Clause) as built by Jitsi (Apache-2.0)
for the voice gate; both licences are in
[client/public/rnnoise-license.txt](client/public/rnnoise-license.txt) and are
served with the client.
