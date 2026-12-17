# ─── Stage 1: build ────────────────────────────────────────────────────────
FROM rust:1.95-slim AS builder

# System dependencies needed by the scylla driver (openssl, pkg-config)
RUN apt-get update && apt-get install -y \
    pkg-config \
    libssl-dev \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

# Cache dependencies separately from source code.
COPY Cargo.toml Cargo.lock* ./
# Create a stub main so `cargo build --release` caches deps without source.
RUN mkdir -p src && echo 'fn main() {}' > src/main.rs
RUN cargo build --release && rm -rf src

# Copy real source and rebuild (only changed crates compile again).
COPY src ./src
RUN touch src/main.rs && cargo build --release

# ─── Stage 2: minimal runtime ──────────────────────────────────────────────
FROM gcr.io/distroless/cc-debian13 AS runtime
# Distroless (glibc, libssl, libgcc, CA certificates; no shell, no package manager), on the
# same Debian release as the rust:*-slim builder (trixie) so the binary finds the libraries it
# was linked against. Same UID 1001 as before (the weather and monitoring charts pin it).

WORKDIR /app
COPY --from=builder --chown=1001:1001 /app/target/release/persistence ./persistence

USER 1001:1001

EXPOSE 9100

ENTRYPOINT ["./persistence"]
