FROM oven/bun:1.5.0-slim AS web
WORKDIR /web
COPY web/package.json web/bun.lock ./
RUN bun install --frozen-lockfile
COPY web/ ./
COPY crates/zenha-core/third_party/dpdfnet /crates/zenha-core/third_party/dpdfnet
RUN bun run build

FROM rust:1.100-slim AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked --package zenha-server

FROM debian:stable-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system --gid 10001 zenha \
    && useradd --system --uid 10001 --gid 10001 --no-create-home --shell /usr/sbin/nologin zenha \
    && install -d -m 0750 -o zenha -g zenha /var/lib/zenha
COPY --from=build /src/target/release/zenha-server /usr/local/bin/zenha-server
COPY --from=web /web/dist /usr/local/share/zenha-web
ENV ZENHA_WEB_DIR=/usr/local/share/zenha-web
USER zenha:zenha
EXPOSE 8787
ENTRYPOINT ["zenha-server"]
