#!/bin/sh
set -e

echo "🔄 Running database migrations..."
node dist/scripts/db/migrate.mjs

echo "📥 Importing system data..."
node dist/scripts/import/import-system.mjs

echo "🚀 Starting application..."
exec node dist/index.mjs
