/**
 * DyingStar Law API entrypoint: migrations, HTTP listener and settlement of the offences.
 */
import { createApp } from './app.js';
import { env } from './config/env.js';
import { testConnection } from './db/connection.js';
import { runMigrations } from './db/migrate.js';
import { startMetricsServer } from './lib/metrics.js';
import { startSettlement, startPowersSync, startZonesSync } from './scheduler.js';

async function start(): Promise<void> {
  if (env.nodeEnv === 'production' && (process.env.INTERNAL_DEV_BYPASS === 'true' || process.env.AUTH_DEV_BYPASS === 'true')) {
    throw new Error('INTERNAL_DEV_BYPASS and AUTH_DEV_BYPASS must never be enabled in production');
  }
  if (!(await testConnection())) throw new Error('Failed to connect to the database');
  await runMigrations();

  if (env.authDevBypass) console.warn('AUTH_DEV_BYPASS is enabled: X-Player-Id headers are trusted without a JWT');
  if (env.internalDevBypass) console.warn('INTERNAL_DEV_BYPASS is enabled: X-Internal-Key is accepted on /api/internal/*');
  if (!env.serviceClient.secret && !env.economy.internalApiKey) {
    console.warn('No credentials for Economy: no fine will be settled until SERVICE_CLIENT_SECRET is set');
  }

  startMetricsServer();
  createApp().listen(env.port, () => console.log(`DyingStar Law API listening on http://localhost:${env.port}`));
  startSettlement();
  startPowersSync();
  startZonesSync();
}

process.on('SIGINT', () => process.exit(0));
process.on('SIGTERM', () => process.exit(0));

start().catch((err) => {
  console.error(err);
  process.exit(1);
});
