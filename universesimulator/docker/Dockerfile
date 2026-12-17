# ── Stage 1: build ────────────────────────────────────────────────────────────
FROM rust:1.95-slim AS builder

RUN apt-get update && apt-get install -y --no-install-recommends \
        pkg-config \
        libssl-dev \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

# Cache dependencies separately by building a stub binary first.
COPY Cargo.toml Cargo.lock* ./
RUN mkdir -p src && echo 'fn main() {}' > src/main.rs
RUN cargo build --release && rm -rf src

# Build the real binary (migrations and openapi.yaml are embedded).
COPY src ./src
COPY migrations ./migrations
COPY openapi.yaml ./openapi.yaml
RUN touch src/main.rs && cargo build --release

# ── Stage 2: runtime ──────────────────────────────────────────────────────────
FROM gcr.io/distroless/cc-debian13
# Distroless (glibc, libssl, libgcc, CA certificates; no shell, no package manager), on the
# same Debian release as the rust:*-slim builder (trixie) so the binary finds the libraries it
# was linked against. Same UID 1001 as before (the weather and monitoring charts pin it).

WORKDIR /app
COPY --from=builder --chown=1001:1001 /app/target/release/universesimulator ./universesimulator
COPY --chown=1001:1001 seeds ./seeds

USER 1001:1001

EXPOSE 9600

CMD ["./universesimulator"]
