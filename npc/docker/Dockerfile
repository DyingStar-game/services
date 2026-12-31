# ─── Stage 0: the studio, the client's page (npc/studio) ──────────────────
# Embedded in npc-client at compile time (`client::api`, rust-embed).
FROM node:24-slim AS studio
# Laid out as in the repository: the build checks its API types against
# ../client-openapi.yaml (`npm run api:check`).
WORKDIR /npc/studio
COPY studio/package.json studio/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY client-openapi.yaml /npc/
COPY studio ./
RUN npm run build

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
# (`sqlx::migrate!`), and so are the docs the client's MCP server serves
# (`include_str!` in src/client/api/mcp.rs) and the shipped bench cases the studio
# replays (`include_str!` in src/client/api.rs).
COPY migrations ./migrations
COPY docs ./docs
COPY config/eval/cases.yaml ./config/eval/cases.yaml
COPY src ./src
COPY --from=studio /npc/studio/dist ./studio/dist
RUN touch src/lib.rs src/main.rs src/bin/npc-client.rs && cargo build --release

# ─── Stage 2: minimal runtime, shared ───────────────────────────────────────
FROM gcr.io/distroless/cc-debian13 AS base
# Distroless (glibc, libssl, libgcc, CA certificates; no shell, no package manager), on the
# same Debian release as the rust:*-slim builder (trixie) so the binary finds the libraries it
# was linked against. Same UID 1001 as before (the weather and monitoring charts pin it).

WORKDIR /app
COPY --chown=1001:1001 config ./config

USER 1001:1001

# ─── `--target client`: a remote NPC's brain ────────────────────────────────
FROM base AS client
COPY --from=builder --chown=1001:1001 /app/target/release/npc-client ./npc-client
ENTRYPOINT ["./npc-client"]
CMD ["run", "config/client/villager.yaml"]

# ─── Default: the service ───────────────────────────────────────────────────
FROM base AS runtime
COPY --from=builder --chown=1001:1001 /app/target/release/npc ./npc

EXPOSE 9400 9443/udp

ENTRYPOINT ["./npc"]
