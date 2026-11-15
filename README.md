# Schatter

Voice and text chat for communities — self-hosted, free software, no third
party involved anywhere.

Schatter takes the good parts of TeamSpeak (your own server, an identity you
own, voice rooms that are simply there and fast) and of Discord (text channels
with history, many communities in one client, join by link) and puts them in
one small program.

**Status: early.** The core works end to end — identity, invites, text, voice —
but many everyday features are still missing. See the
[roadmap](docs/ARCHITECTURE.md#roadmap).

## What it does today

- **One binary.** Server, voice engine and web client in a single executable.
  One SQLite file for data. One port number (TCP for the app, UDP for voice).
- **No accounts.** Your identity is a key pair created on your device. No
  e-mail, no password, nothing to register. The same identity works on every
  server, and you can back it up as a file.
- **Many servers, one client.** Connect to as many servers as you like at
  once.
- **Drop-in voice.** Click a voice channel and you are talking. Opus audio is
  forwarded packet by packet, never mixed or buffered on the server. Voice
  activity or push-to-talk, per-person volume, mute and deafen.
- **Text channels** with history, unread markers and signed messages: every
  message carries its author's signature, so a server cannot forge them.
- **Invites and roles.** Join by link. Owner, admins, members.
- **Nothing phones home.** No telemetry, CDN, external fonts or external
  STUN/TURN servers.

## Run it

You need Rust (1.85+), Node.js (20+) and pnpm.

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
then create an invite from the server menu and send it to your friends.

Open TCP and UDP port 4747 on your firewall.

### HTTPS

Browsers only allow microphone access on HTTPS (or `localhost`). Put a
reverse proxy that handles certificates in front of the HTTP port, for example
[Caddy](https://caddyserver.com):

```
chat.example.org {
    reverse_proxy localhost:4747
}
```

and start the server with `--public-url https://chat.example.org`. Voice does
not go through the proxy; it uses the UDP port directly.

### Configuration

| Flag | Environment | Default | |
|---|---|---|---|
| `--listen` | `SCHATTER_LISTEN` | `0.0.0.0:4747` | HTTP and WebSocket address |
| `--data-dir` | `SCHATTER_DATA` | `data` | Where the database lives |
| `--name` | `SCHATTER_NAME` | `Schatter` | Server name on first start |
| `--public-url` | `SCHATTER_PUBLIC_URL` | | Public base URL, e.g. `https://chat.example.org` |
| `--voice-port` | `SCHATTER_VOICE_PORT` | same as HTTP port | UDP port for voice |
| `--voice-ip` | `SCHATTER_VOICE_IP` | all local IPv4 addresses | Address(es) clients reach voice on; set to your public IP behind NAT |
| `--open` | `SCHATTER_OPEN` | off | Let anyone join without an invite |

### Docker

```bash
docker build -t schatter .
```

```bash
docker run -d --name schatter -p 4747:4747/tcp -p 4747:4747/udp -v schatter-data:/data -e SCHATTER_VOICE_IP=YOUR.PUBLIC.IP schatter
```

`SCHATTER_VOICE_IP` is required in a container, because the server cannot see
the host's address from inside.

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
node e2e/smoke.mjs
```

`cargo test` covers the protocol with real WebSocket clients. The end-to-end
script drives two Chromium instances through claiming a server, inviting,
chatting and a voice call, and checks that audio actually arrives (needs
Playwright and a release or debug build of the server).

## How it works

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) covers the identity model, the
protocol, the voice engine, the security properties and the plan for
end-to-end encryption, federation and **scatter mode** — keeping communities
reachable through relays and mesh networks when servers or the internet are
blocked.

## License

[AGPL-3.0-or-later](LICENSE). If you run a modified Schatter for others, you
share your changes with them.
