# Schatter

Voice and text chat for communities — self-hosted, free software, no third
party involved anywhere.

Schatter takes the good parts of TeamSpeak (your own server, an identity you
own, voice rooms that are simply there and fast) and of Discord (text channels
with history, many communities in one client, join by link) and puts them in
one small program.

**Status: early.** What a community needs every day works end to end: text with
files, direct messages, voice, screen sharing, moderation, a desktop app. Not
built: camera video, search, end-to-end encryption, mobile apps, federation.
See the [roadmap](docs/ARCHITECTURE.md#roadmap).

## What it does today

- **One binary.** Server, voice engine and web client in a single executable.
  One data directory: a SQLite file, and next to it the files people attach.
  One port number (TCP for the app, UDP for voice).
- **No accounts.** Your identity is a key pair created on your device. No
  e-mail, no password, nothing to register. The same identity works on every
  server, and you can back it up as a file.
- **Many servers, one client.** Connect to as many servers as you like at
  once.
- **Drop-in voice.** Double-click a voice channel and you are talking. Opus audio is
  forwarded packet by packet, never mixed or buffered on the server. Voice
  activity or push-to-talk, per-person volume, mute and deafen.
- **Screen sharing** inside voice channels, with the screen's sound in stereo
  where the browser can capture it. Share as text (kept sharp) or as a game
  (kept smooth, 60 fps); resolution, frame rate and bitrate are your choice.
  Nobody receives a stream they did not click on.
- **Text channels** with history, unread markers that follow you to your
  other devices, and signed messages: every message carries its author's
  signature, so a server cannot forge them. Edit and delete, reply, react
  with emoji, mention people. Bold, italic, code, quotes and spoilers.
- **Files.** Attach files and pictures to a message, up to the size and the
  quota the operator sets. Photos lose their location data before they are
  sent, unless you switch that off. Moderators sort a channel's files into
  folders, rename and delete them.
- **Direct messages** between two members of a server. No other member sees
  them, whatever their role; they are stored in plain text, so whoever runs
  the server could read them, and the app says so.
- **Invites, roles and moderation.** Join by link. Owner, admins, moderators,
  members. Time out, kick, ban; each such step is signed by whoever took it
  and kept in an audit log.
- **Private channels.** For each channel, who may see it, write, react,
  attach, speak or share: everyone, or exactly the people, groups and roles
  on its list. Admins see every channel.
- **Pictures and a soundboard.** A picture for each member and for the
  server; sounds that play into the voice channel you are in.
- **Games.** Two small ones to play with the people in a channel: eight-ball
  pool, and Schrottdrift, turn-based artillery on islands of scrap. Each is a
  module of a few dozen kilobytes that every player's client runs itself; the
  server only passes the moves on.
- **Cards and cases.** Every member has a card. Time in a voice channel earns
  cases, a case holds an item, and one item can be worn on the card. The
  owner can switch cases off.
- **A desktop app** for Linux and Windows around the same client: a tray
  icon, keys for mute and deafen that work in other programs, notifications.
  A server can hand it out; see [below](#desktop-app-releases).
- **English and German.**
- **Nothing phones home.** No telemetry, CDN, external fonts or external
  STUN/TURN servers.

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
| `--max-upload-mb` | `SCHATTER_MAX_UPLOAD_MB` | `25` | Largest file one upload may carry |
| `--upload-daily-mb` | `SCHATTER_UPLOAD_DAILY_MB` | `500` | Most one member may start uploading per day (UTC) |
| `--storage-quota-gb` | `SCHATTER_STORAGE_QUOTA_GB` | `5` | Room for all uploaded files together |
| `--no-uploads` | `SCHATTER_NO_UPLOADS` | off | Refuse all file uploads |
| `--text-daily-kb` | `SCHATTER_TEXT_DAILY_KB` | `5000` | Most text one member may write per day (UTC), in kB: messages and edits (`0` = no limit) |
| `--max-bans` | `SCHATTER_MAX_BANS` | `10000` | Most bans in force at one time (`0` = no limit) |

These limits are set where the server is started and nowhere else: nothing
in the app shows or changes them, and no role can.

### Docker

```bash
docker build -t schatter .
```

```bash
docker run -d --name schatter -p 443:443/tcp -p 443:443/udp -v schatter-data:/data -e SCHATTER_DOMAIN=chat.example.org -e SCHATTER_VOICE_IP=YOUR.PUBLIC.IP schatter
```

`SCHATTER_VOICE_IP` is required in a container, because the server cannot see
the host's address from inside.

## Desktop app: releases

The desktop app (`desktop/`) is released as an AppImage and a Windows
installer. To cut a release:

1. Bump `version` in `desktop/package.json` and commit.
2. Tag it `v<version>` (it must match, or the workflow fails) and push the tag.

`.github/workflows/release.yml` builds both packages, runs the app's checks on
Linux, and publishes `Schatter-<version>.AppImage`,
`Schatter-<version>-setup.exe` and `SHA256SUMS` as a GitHub release. The
packages are not signed.

To verify a download: `sha256sum -c --ignore-missing SHA256SUMS`.

The app updates itself when its user asks it to: a server that offers a
newer version (below) is named in a notice with an Update button. It needs
HTTPS, and on Linux an AppImage in a directory the user may write to.

A server offers the app to its users when the two files are in
`data/desktop/` next to its database, under exactly these names. The server
reads that directory at start only: restart it after copying new files.

The native client (`native/`) is offered the same way: its workflow
(`native.yml`, on a tag `native-v<version>`) makes
`schatter-native-<version>-x86_64.AppImage` and
`schatter-native-<version>-windows-x86_64-setup.exe`; put them in the same
directory. Only releases (`n.n.n`) are offered, not release candidates.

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
`pnpm --dir client test` runs the checks of the client that need no browser:
how messages are formatted, file names and what is taken out of a photo, the
offer of the desktop app, the patch notes, and the voice gate with made-up sound. Three of them
import TypeScript files as they are, which Node does without a flag from 22.18
on; that is where the Node version above comes from.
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

## How it works

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) covers the identity model, the
protocol, the voice engine, the security properties and the plan for
end-to-end encryption, federation and **scatter mode** — keeping communities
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
