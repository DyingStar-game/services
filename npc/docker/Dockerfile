# ─── Stage 1: build ────────────────────────────────────────────────────────
FROM rust:1.95-slim AS builder

RUN apt-get update && apt-get install -y \
    pkg-config \
    libssl-dev \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

# Cache dependencies separately from source code.
COPY Cargo.toml Cargo.lock* ./
RUN mkdir -p src/bin && echo 'fn main() {}' | tee src/main.rs > src/bin/npc-client.rs && touch src/lib.rs
RUN cargo build --release && rm -rf src

# Copy real source and rebuild. The migrations are embedded at compile time
# (`sqlx::migrate!`).
COPY migrations ./migrations
COPY src ./src
RUN touch src/lib.rs src/main.rs src/bin/npc-client.rs && cargo build --release

# ─── Stage 2: minimal runtime ──────────────────────────────────────────────
FROM gcr.io/distroless/cc-debian13 AS runtime
# Distroless (glibc, libssl, libgcc, CA certificates; no shell, no package manager), on the
# same Debian release as the rust:*-slim builder (trixie) so the binary finds the libraries it
# was linked against. Same UID 1001 as before (the weather and monitoring charts pin it).

WORKDIR /app
COPY --from=builder --chown=1001:1001 /app/target/release/npc ./npc
COPY --chown=1001:1001 config ./config

USER 1001:1001

EXPOSE 9400

ENTRYPOINT ["./npc"]
