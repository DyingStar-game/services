# Auth adapter for the text-chat MQTT broker (validates Keycloak JWTs for go-auth).
FROM node:22-alpine AS prod-deps
RUN corepack enable && corepack prepare pnpm@10 --activate
WORKDIR /app
COPY package.json pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile --prod

FROM node:22-alpine
# Pick up Alpine security fixes released after the base image, and drop the
# package managers (npm, corepack, yarn): the app runs with plain `node` and
# they carry most of the image's CVEs (bundled tar, cross-spawn, sigstore...).
RUN apk upgrade --no-cache \
 && rm -rf /usr/local/lib/node_modules/npm /usr/local/lib/node_modules/corepack \
    /usr/local/bin/npm /usr/local/bin/npx /usr/local/bin/corepack \
    /usr/local/bin/yarn /usr/local/bin/yarnpkg /opt/yarn-*
WORKDIR /app
RUN addgroup -g 1001 nodejs && adduser -u 1001 -G nodejs -D nodejs
COPY --from=prod-deps --chown=nodejs:nodejs /app/node_modules ./node_modules
COPY --chown=nodejs:nodejs package.json ./
COPY --chown=nodejs:nodejs src ./src
USER nodejs
ENV NODE_ENV=production
ENV PORT=3000
EXPOSE 3000
CMD ["node", "src/index.js"]
