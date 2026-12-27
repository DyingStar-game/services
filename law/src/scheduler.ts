/**
 * Settles the offences that are due, every `LAW_SETTLE_INTERVAL_SECONDS`.
 */
import { env } from './config/env.js';
import { settleDue } from './services/offences.service.js';

/** Starts the sweep; one that lasts longer than the interval is not doubled. */
export function startSettlement(): void {
  if (env.law.settleIntervalSeconds === 0) return;
  let running = false;
  setInterval(() => {
    if (running) return;
    running = true;
    settleDue()
      .catch((err: unknown) => console.error('[law] settlement failed', err))
      .finally(() => {
        running = false;
      });
  }, env.law.settleIntervalSeconds * 1000).unref();
}
