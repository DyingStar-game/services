# Build context = the `services/` directory (the weather service needs the celestial data file of
# resourcesDynamic, which is the single source of the system's physical parameters):
#   docker build -f weather/docker/Dockerfile -t weather:dev .
# `weather/docker/Dockerfile.dockerignore` keeps the other services out of the context.

# ─── Stage 1: build ────────────────────────────────────────────────────────
FROM rust:1.95-slim AS builder

WORKDIR /app

# Cache the dependencies: manifests first, stub sources, build, then the real sources.
COPY weather/Cargo.toml weather/Cargo.lock* ./
COPY weather/crates/weather-core/Cargo.toml crates/weather-core/Cargo.toml
COPY weather/crates/ds-weather-proto/Cargo.toml crates/ds-weather-proto/Cargo.toml
COPY weather/crates/weather-atmosphere/Cargo.toml crates/weather-atmosphere/Cargo.toml
COPY weather/crates/weather-service/Cargo.toml crates/weather-service/Cargo.toml
RUN mkdir -p crates/weather-core/src crates/ds-weather-proto/src crates/weather-atmosphere/src crates/weather-atmosphere/examples crates/weather-service/src \
    && echo 'pub fn stub() {}' > crates/weather-core/src/lib.rs \
    && echo 'pub fn stub() {}' > crates/ds-weather-proto/src/lib.rs \
    && echo 'pub fn stub() {}' > crates/weather-atmosphere/src/lib.rs \
    && echo 'fn main() {}' > crates/weather-atmosphere/examples/offline_run.rs \
    && echo 'fn main() {}' > crates/weather-service/src/main.rs \
    && cargo build --release -p weather-service \
    && rm -rf crates/*/src crates/*/examples

COPY weather/crates ./crates
RUN find crates -name '*.rs' -exec touch {} + && cargo build --release -p weather-service

# ─── Stage 2: minimal runtime ──────────────────────────────────────────────
FROM gcr.io/distroless/cc-debian13 AS runtime
# Distroless (glibc, libssl, libgcc, CA certificates; no shell, no package manager), on the
# same Debian release as the rust:*-slim builder (trixie) so the binary finds the libraries it
# was linked against. Same UID 1001 as before (the weather and monitoring charts pin it).

WORKDIR /app
COPY --from=builder --chown=1001:1001 /app/target/release/weather ./weather
# The system's physical parameters (one source, shared with resourcesDynamic) and the weather's own knobs.
COPY --chown=1001:1001 resourcesDynamic/data/system ./data/system
COPY --chown=1001:1001 weather/data/climate ./data/climate
# The atmosphere model's settings and rasters (used only when ATMOSPHERE_BODIES is set). Its
# checkpoints go to PostgreSQL (DATABASE_URL, the table is created at start) or, without it, to
# ATMOSPHERE_STATE_DIR (then a persistent volume); neither = the atmosphere mode does not start.
COPY --chown=1001:1001 weather/data/atmosphere ./data/atmosphere

USER 1001:1001

ENV PORT=9400 \
    SYSTEM_JSON=data/system/tarsis.json \
    CLIMATE_JSON=data/climate/tarsis.json \
    CELESTIAL_HTTP=http://service-resourcesdynamic:3001 \
    ATMOSPHERE_BODIES="" \
    ATMOSPHERE_DATA_DIR=data/atmosphere \
    RUST_LOG=weather=info

EXPOSE 9400
ENTRYPOINT ["./weather"]
