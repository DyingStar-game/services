/**
 * What this service does by itself: settling the offences that are due, and reading the powers and the zones again.
 */
import { env } from './config/env.js';
import { syncPowers } from './services/powers.service.js';
import { settleDue } from './services/offences.service.js';
import { syncZones } from './services/zones.service.js';

/** Runs `task` every `seconds`; one that lasts longer than that is not doubled. */
function every(seconds: number, what: string, task: () => Promise<unknown>): () => void {
  let running = false;
  const run = () => {
    if (running) return;
    running = true;
    task()
      .catch((err: unknown) => console.error(`[law] ${what} failed`, err))
      .finally(() => {
        running = false;
      });
  };
  setInterval(run, seconds * 1000).unref();
  return run;
}

/** Settles the offences that are due, every `LAW_SETTLE_INTERVAL_SECONDS`. */
export function startSettlement(): void {
  if (env.law.settleIntervalSeconds > 0) every(env.law.settleIntervalSeconds, 'settlement', settleDue);
}

const POWERS_SYNC_SECONDS = 300;

/** Reads the powers from Social now, then every few minutes: a country may join a federation. */
export function startPowersSync(): void {
  if (env.social.apiUrl) every(POWERS_SYNC_SECONDS, 'reading the powers', syncPowers)();
}

const ZONES_SYNC_SECONDS = 60;

/** Reads the zones from the inventory now, then every minute, as often as the game reads the laws. */
export function startZonesSync(): void {
  if (env.inventory.apiUrl) every(ZONES_SYNC_SECONDS, 'reading the zones', syncZones)();
}
