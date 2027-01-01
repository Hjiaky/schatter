<p align="center">
  <img src="docs/readme/head.png" width="880" alt="Schatter. Voice and text chat for the people you know, on a server you run yourself. Below that, the app: a text channel with a short conversation, and three people in a voice channel next to it.">
</p>

<p align="center">
  <a href="https://github.com/Hjiaky/schatter/wiki">Wiki</a> ·
  <a href="docs/wiki/Run-a-server.md">Run a server</a> ·
  <a href="https://github.com/Hjiaky/schatter/releases">Downloads</a> ·
  <a href="CHANGELOG.md">What is new</a> ·
  <a href="docs/README.md">How it works</a>
</p>

Schatter is voice and text chat for communities: self-hosted, free software,
and nothing phones home. One binary holds the server, the voice engine and the
web client, and there are no accounts: your identity is a key made on your own
device.

It takes the good parts of TeamSpeak (your own server, an identity you own,
voice rooms that are simply there and fast) and of Discord (text channels with
history, many communities in one client, join by link) and puts them in one
small program.

<p align="center">
  <img src="docs/readme/share.gif" width="800" alt="A film shared in a voice channel, with someone watching it">
  <br><sub>Share a screen. Nobody receives it until they click watch. Film: Big Buck Bunny, © Blender Foundation, <a href="https://creativecommons.org/licenses/by/3.0/">CC BY 3.0</a></sub>
</p>

**Status: early.** What a community needs every day works end to end. Direct
messages are end-to-end encrypted; channels and voice are not yet. Not built:
search, an app for iPhones, federation. See the
[roadmap](docs/ARCHITECTURE.md#roadmap).

## What it does

- **Voice** rooms you drop into, with push to talk, a volume for each person
  and a soundboard. Audio is forwarded, never mixed or stored.
- **Screens and cameras**, up to 60 fps, sharp for text or smooth for games.
  Everyone gets the size their window and their connection have use for.
- **Text channels** with history, replies, reactions, mentions and files. Every
  message is signed by its author, so a server cannot forge one.
- **Direct messages**, end-to-end encrypted, and **ephemeral messages** that
  nobody keeps.
- **For whoever looks after it:** invites, roles, a guest mode with a lobby,
  private channels, time-outs, kicks and bans, and a signed audit log.
- **Bots** with commands as buttons, **games** at tables (pool, and artillery on
  islands of scrap), and a card for everyone.
- **In the browser, on Linux, on Windows and on Android.** Nine themes, in
  English and German.

<table>
  <tr>
    <td width="50%"><img src="docs/readme/pool.png" alt="A game of pool at a table in a text channel"></td>
    <td width="50%"><img src="docs/readme/themes.png" alt="The nine themes in the settings"></td>
  </tr>
</table>

What is encrypted, what is not, and who can read what:
[Privacy and security](docs/wiki/Privacy-and-security.md).

## Try it

You need Rust (1.89+), a C compiler, Node.js (22.18+) and pnpm.

```bash
pnpm --dir client install && pnpm --dir client build
```

```bash
cargo run --release
```

Open the claim link it prints to become the owner, then invite your friends
from the server's menu. For anything but `localhost` it needs HTTPS, which it
sets up by itself:

```bash
cargo run --release -- --domain chat.example.org
```

The certificate then comes from Let's Encrypt, the one third party there can
be: it learns your domain and never sees what is said. You can bring your own
certificate instead. Ports, Docker, back-ups and every setting:
[Run a server](docs/wiki/Run-a-server.md).

## Work on it

[CONTRIBUTING.md](CONTRIBUTING.md) says what a change is held to,
[docs/development.md](docs/development.md) how to run and test it, and
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) how it works and why. A security
hole is reported in private first: [SECURITY.md](SECURITY.md).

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
