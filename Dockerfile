# syntax=docker/dockerfile:1

# Every base is pinned by digest and all three are Debian 13 (trixie), so the
# glibc the server is linked against is the one it runs with. To move them:
# look up the new digests of the same tags (`docker buildx imagetools inspect
# debian:trixie-slim`) and change all three at once.

FROM node:22-trixie-slim@sha256:f0960f8dc047f358e3fb428f36ccba21732194fa5f0cac849f401e63e62fb9e6 AS client
WORKDIR /src/client
# pnpm at one version, the same as in .github/workflows.
RUN corepack enable && corepack prepare pnpm@10.28.0 --activate
COPY client/package.json client/pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile
COPY client/ ./
# The patch notes in Settings → About are bundled from the top of the repository.
COPY CHANGELOG.md /src/CHANGELOG.md
RUN pnpm build

FROM rust:1-slim-trixie@sha256:391b75c3f92c9be38199a8c5b93a4e05394f1b33e288aac99f327706f918a578 AS server
RUN apt-get update \
    && apt-get install -y --no-install-recommends cmake make g++ \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY proto/ proto/
COPY core/ core/
COPY server/ server/
# A member of the workspace, which Cargo reads even when it builds only the server.
COPY bots/ bots/
COPY --from=client /src/client/dist client/dist
RUN cargo build --release --locked -p schatter-server

FROM debian:trixie-slim@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0
# curl and its certificates for the health check alone.
RUN apt-get update \
    && apt-get install -y --no-install-recommends curl ca-certificates \
    && rm -rf /var/lib/apt/lists/*
# The data directory holds the server's key: for its user alone. A fixed
# UID and GID (10001), so that a directory mounted at /data can be given to
# it beforehand: `chown 10001:10001 /srv/schatter && chmod 700 /srv/schatter`.
RUN groupadd --system --gid 10001 schatter \
    && useradd --system --uid 10001 --gid 10001 --home /data --create-home schatter \
    && chmod 700 /data
# Healthy while the server answers /api/info where it listens. It reads the
# variables the server reads (README → Docker); a server configured by
# command-line flags instead needs a --health-cmd of its own.
COPY --chmod=755 <<'EOF' /usr/local/bin/schatter-health
#!/bin/sh
set -eu
on() { case "${1:-}" in '' | 0 | n | no | f | false | off) return 1 ;; *) return 0 ;; esac }
port=${SCHATTER_LISTEN:+${SCHATTER_LISTEN##*:}}
host=${SCHATTER_DOMAIN:-}
host=${host%%,*}
if [ -n "$host" ] || on "${SCHATTER_TLS_SELF_SIGNED:-}" || [ -n "${SCHATTER_TLS_CERT:-}" ]; then
  host=${host:-localhost}
  port=${port:-443}
  exec curl -fsSk --max-time 5 -o /dev/null --resolve "$host:$port:127.0.0.1" "https://$host:$port/api/info"
fi
exec curl -fsS --max-time 5 -o /dev/null "http://127.0.0.1:${port:-4747}/api/info"
EOF
COPY --from=server /src/target/release/schatter /usr/local/bin/schatter
USER 10001:10001
ENV SCHATTER_DATA=/data
VOLUME /data
EXPOSE 443/tcp 443/udp 4747/tcp 4747/udp
HEALTHCHECK --interval=30s --timeout=10s --start-period=60s --retries=3 CMD ["schatter-health"]
ENTRYPOINT ["schatter"]
