# syntax=docker/dockerfile:1

FROM node:22-slim AS client
WORKDIR /src/client
RUN corepack enable
COPY client/package.json client/pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile
COPY client/ ./
# The patch notes in Settings → About are bundled from the top of the repository.
COPY CHANGELOG.md /src/CHANGELOG.md
RUN pnpm build

FROM rust:1-slim AS server
RUN apt-get update \
    && apt-get install -y --no-install-recommends cmake make g++ \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY proto/ proto/
COPY core/ core/
COPY server/ server/
COPY --from=client /src/client/dist client/dist
RUN cargo build --release --locked -p schatter-server

FROM debian:stable-slim
# The data directory holds the server's key: for its user alone.
RUN useradd --system --home /data --create-home schatter && chmod 700 /data
COPY --from=server /src/target/release/schatter /usr/local/bin/schatter
USER schatter
ENV SCHATTER_DATA=/data
VOLUME /data
EXPOSE 443/tcp 443/udp 4747/tcp 4747/udp
ENTRYPOINT ["schatter"]
