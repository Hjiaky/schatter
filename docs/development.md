# Development

What a change is held to is in [CONTRIBUTING.md](../CONTRIBUTING.md). This page is how to run and test Schatter while you change it.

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
[Clients are not trusted](ARCHITECTURE.md#clients-are-not-trusted).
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
a theme, is in [docs/design/identity.md](design/identity.md). The client speaks English
and German and follows the browser's language unless the settings say otherwise; the same
check holds every text to its translations, and how to add a language is in
[Languages](ARCHITECTURE.md#languages).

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
into one, `node e2e/camera.mjs` through what a camera shows, and to whom. What each test covers, and what CI
runs, is in [docs/testing.md](testing.md).
