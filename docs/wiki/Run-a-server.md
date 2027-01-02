# Run a server

A server is one program and one directory. It needs a machine that others can reach on one port, and a domain name if people are to talk from their browsers.

There is no ready-made build of the server yet: build it, or use [Docker](#docker).

## Build and try it

You need Rust (1.89+), a C compiler, Node.js (22.18+) and pnpm.

```bash
git clone https://github.com/Hjiaky/schatter.git && cd schatter
```

```bash
pnpm --dir client install && pnpm --dir client build
```

```bash
cargo run --release
```

The server prints a **claim link**. Open it in a browser to become the owner. It works for a day; started again later, the server prints a new one. Then create an invite from the server's menu and send it to your friends.

That is enough on `localhost`. For anyone else, turn on HTTPS and open the port in your firewall, **TCP and UDP**: 443 with HTTPS, 4747 without.

## HTTPS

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

- `--tls-self-signed` generates a certificate on first start, and needs neither
  a domain nor an authority. The apps (native, Android, desktop) take it
  because the server's own key vouches for it, by whatever name or address the
  server is reached: on the first visit they show the server's id, to be
  compared with the `server id` in the server's log, and from then on accept no
  other. Browsers cannot check that and show a warning.
- `--tls-cert chain.pem --tls-key key.pem` uses your own certificate, for
  example from a private certificate authority. One that the visitor's computer
  does not trust is treated like a self-signed one.
- A reverse proxy in front of plain HTTP still works: start the server with
  `--public-url https://chat.example.org` and proxy to port 4747. Voice does
  not go through the proxy; it uses the UDP port directly.

The TLS key exchange prefers the hybrid post-quantum group X25519MLKEM768.
See [what is and is not quantum-resistant](https://github.com/Hjiaky/schatter/blob/main/docs/ARCHITECTURE.md#encryption).

## Docker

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

## Back up and restore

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

## Update

1. Stop the server and [back up](#back-up-and-restore) its directory.
2. Get the new version and build it as above, or build the image again. If you gave the program the right to use port 443 with `setcap`, do that again: a new build does not have it.
3. Start it. It brings its database up to date by itself.

There is no way back without the back-up: an older server does not open the database of a newer one.

## The owner lost their key

`--reset-owner` prints a new claim link and exits. Run it on the server's own data directory. The previous owner becomes an admin, and everyone who is online is told.

## Offer the apps to your members

Put the packages and their `.sig` files into `desktop/` in the data directory and restart the server. Which files, and under which names, is in [Releasing](https://github.com/Hjiaky/schatter/blob/main/docs/releasing.md#offer-the-apps-from-a-server).
