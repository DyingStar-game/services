# syntax=docker/dockerfile:1

# ============================================
# Stage 1: Base image with pnpm
# ============================================
FROM node:22-alpine AS base

# Enable corepack for pnpm (version pinned by `packageManager` in package.json)
RUN corepack enable

WORKDIR /app

# ============================================
# Stage 2: Install dependencies
# ============================================
FROM base AS deps

# Copy package files
COPY package.json pnpm-lock.yaml ./

# Install all dependencies (including dev for building)
RUN pnpm install --frozen-lockfile

# ============================================
# Stage 3: Build the application
# ============================================
FROM base AS builder

WORKDIR /app

# Copy dependencies from deps stage
COPY --from=deps /app/node_modules ./node_modules

# Copy source code
COPY . .

# Build the application
RUN pnpm build

# ============================================
# Stage 4: Production dependencies only
# ============================================
FROM base AS prod-deps

COPY package.json pnpm-lock.yaml ./

# Migrations run with drizzle-orm (dist/scripts/db/migrate.mjs): no dev dependency at runtime
RUN pnpm install --frozen-lockfile --prod

# ============================================
# Stage 5: Production image
# ============================================
FROM node:22-alpine AS production

# Pick up Alpine security fixes released after the base image, and drop the
# package managers (npm, corepack, yarn): the app runs with plain `node` and
# they carry most of the image's CVEs (bundled tar, cross-spawn, sigstore...).
RUN apk upgrade --no-cache \
 && rm -rf /usr/local/lib/node_modules/npm /usr/local/lib/node_modules/corepack \
    /usr/local/bin/npm /usr/local/bin/npx /usr/local/bin/corepack \
    /usr/local/bin/yarn /usr/local/bin/yarnpkg /opt/yarn-*

# Create non-root user for security
RUN addgroup -g 1001 nodejs && adduser -u 1001 -G nodejs -D nodejs

WORKDIR /app

# Copy production dependencies
COPY --from=prod-deps --chown=nodejs:nodejs /app/node_modules ./node_modules

# Copy built application
COPY --from=builder --chown=nodejs:nodejs /app/dist ./dist
COPY --from=builder --chown=nodejs:nodejs /app/package.json ./

# Copy drizzle migrations (applied at startup by dist/scripts/db/migrate.mjs)
COPY --from=builder --chown=nodejs:nodejs /app/drizzle ./drizzle

# Copy data files if needed
COPY --from=builder --chown=nodejs:nodejs /app/data ./data

# Copy entrypoint script
COPY --chown=nodejs:nodejs docker/entrypoint.sh ./entrypoint.sh
RUN chmod +x ./entrypoint.sh

# Switch to non-root user
USER nodejs

# Expose ports (WebSocket and API)
EXPOSE 9200 3001

# Health check
# HEALTHCHECK --interval=30s --timeout=10s --start-period=5s --retries=3 \
#     CMD node -e "fetch('http://localhost:3001/health').then(r => process.exit(r.ok ? 0 : 1)).catch(() => process.exit(1))"

# Start the application with entrypoint script
ENTRYPOINT ["./entrypoint.sh"]
