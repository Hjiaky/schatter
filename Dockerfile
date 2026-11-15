# syntax=docker/dockerfile:1

FROM node:22-slim AS client
WORKDIR /src/client
RUN corepack enable
COPY client/package.json client/pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile
COPY client/ ./
RUN pnpm build

FROM rust:1-slim AS server
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY server/ server/
COPY --from=client /src/client/dist client/dist
RUN cargo build --release --locked

FROM debian:stable-slim
RUN useradd --system --home /data --create-home schatter
COPY --from=server /src/target/release/schatter /usr/local/bin/schatter
USER schatter
ENV SCHATTER_DATA=/data
VOLUME /data
EXPOSE 4747/tcp 4747/udp
ENTRYPOINT ["schatter"]
