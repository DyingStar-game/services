/**
 * Social: the standing of the players, and what they are told.
 */
import { call } from './upstream.js';

export async function loseStanding(playerId: string, domain: string, points: number): Promise<void> {
  await call('social', 'PATCH', `/players/${playerId}/standing`, { domain, amount: -points });
}

/** Tells a player something, if they are online. Never fails: a lost message must not undo a settlement. */
export async function notify(playerId: string, type: string, data: Record<string, unknown>): Promise<void> {
  try {
    await call('social', 'POST', `/players/${playerId}/notifications`, { type, data });
  } catch (err) {
    console.warn(`[law] notification ${type} lost for ${playerId}:`, err instanceof Error ? err.message : err);
  }
}
