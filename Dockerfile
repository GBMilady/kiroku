# Multi-stage Dockerfile for Kiroku (記録)
# Builds the native Rust binary and runs the shared local Unix-socket daemon inside a slim runtime container.

FROM rust:1.92-bookworm AS builder

WORKDIR /src
COPY rust/Cargo.toml rust/Cargo.lock ./rust/
COPY rust/src ./rust/src
COPY rust/tests ./rust/tests
COPY plugins ./plugins
COPY skills ./skills
COPY README.md ./README.md

RUN cd rust && cargo build --release --locked

FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd -m -u 1000 -s /bin/sh kiroku \
    && mkdir -p /data \
    && chown -R kiroku:kiroku /data

COPY --from=builder /src/rust/target/release/kiroku /usr/local/bin/kiroku
COPY skills/kiroku/SKILL.md /usr/local/share/kiroku/SKILL.md

USER kiroku
ENV KIROKU_DATA_DIR=/data
ENV KIROKU_AGENT_ID=default
VOLUME ["/data"]

ENTRYPOINT ["kiroku"]
CMD ["daemon"]
