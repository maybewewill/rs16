# syntax=docker/dockerfile:1.7

ARG RUST_IMAGE=rust:1.100-slim-bookworm
ARG DEBIAN_IMAGE=debian:bookworm-slim

FROM ${RUST_IMAGE} AS builder

RUN apt-get update \
    && apt-get install -y --no-install-recommends cmake make g++ pkg-config \
    && rm -rf /var/lib/apt/lists/* \
    && rustup target add wasm32-unknown-unknown

WORKDIR /src

# Install locked wasm-bindgen-cli before copying sources so doc/web edits keep this layer cached.
COPY Cargo.toml Cargo.lock ./
COPY .cargo ./.cargo
RUN WBG_VER="$(awk '/^name = "wasm-bindgen"$/{getline; gsub(/"/, "", $3); print $3; exit}' Cargo.lock)" \
    && cargo install --locked wasm-bindgen-cli --version "${WBG_VER}"

# Copy workspace sources for cs-server + headless xtask web-build (no wgpu/ALSA needed).
COPY crates ./crates
COPY xtask ./xtask
COPY web ./web
COPY mods ./mods
COPY configs ./configs
COPY docs ./docs
COPY sdk ./sdk

RUN cargo build --locked --release -p cs-server --features mod-py --bin cs-server \
    && strip /src/target/release/cs-server \
    && cargo run --locked --release -p xtask -- build-web --release --out /src/dist/web

FROM ${DEBIAN_IMAGE} AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --create-home --home-dir /home/cs16 --shell /usr/sbin/nologin cs16 \
    && mkdir -p /app/web /app/mods /app/configs /app/data /app/logs /gamedir \
    && chown -R cs16:cs16 /app

COPY --from=builder /src/target/release/cs-server /usr/local/bin/cs-server
COPY --from=builder --chown=cs16:cs16 /src/dist/web /app/web
COPY --from=builder --chown=cs16:cs16 /src/mods /app/mods
COPY --from=builder --chown=cs16:cs16 /src/configs /app/configs

ENV CS16_GAMEDIR=/gamedir \
    RUST_LOG=info

WORKDIR /app
USER cs16

EXPOSE 27015/udp
EXPOSE 27016/tcp
EXPOSE 27017/udp

HEALTHCHECK --interval=30s --timeout=5s --start-period=15s --retries=3 \
    CMD ["bash", "-c", "exec 3<>/dev/tcp/127.0.0.1/27016 && printf 'GET /api/server-info HTTP/1.0\\r\\nHost: localhost\\r\\n\\r\\n' >&3 && head -n 1 <&3 | grep -q '200'"]

ENTRYPOINT ["/usr/local/bin/cs-server"]
CMD [ \
    "--proto48", \
    "--gamedir", "/gamedir", \
    "--port", "27015", \
    "--web-port", "27016", \
    "--webtransport-port", "27017", \
    "--web-dir", "/app/web", \
    "--plugins-toml", "/app/configs/plugins.toml", \
    "--map", "de_dust2" \
]
