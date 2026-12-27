/**
 * Social: the standing of the players, and what they are told.
 */
import { call } from './upstream.js';

/** Moves a player's standing in a domain, up or down. */
export async function moveStanding(playerId: string, domain: string, amount: number): Promise<void> {
  await call('social', 'PATCH', `/players/${playerId}/standing`, { domain, amount });
}

export async function standingOf(playerId: string): Promise<Record<string, number>> {
  return (await call<{ standing: Record<string, number> }>('social', 'GET', `/players/${playerId}/standing`)).standing;
}

/** The ids of the corporations a player belongs to. */
export async function corporationsOf(playerId: string): Promise<string[]> {
  const { items } = await call<{ items: { id: string }[] }>('social', 'GET', `/players/${playerId}/corporation?limit=100`);
  return items.map((c) => c.id);
}

/** Whether a player belongs to a power. */
export async function isMemberOf(playerId: string, authorityId: string): Promise<boolean> {
  return (await call<unknown>('social', 'GET', `/players/${playerId}/politics?entityId=${authorityId}`)) !== null;
}

/** Tells a player something, if they are online. Never fails: a lost message must not undo a settlement. */
export async function notify(playerId: string, type: string, data: Record<string, unknown>): Promise<void> {
  try {
    await call('social', 'POST', `/players/${playerId}/notifications`, { type, data });
  } catch (err) {
    console.warn(`[law] notification ${type} lost for ${playerId}:`, err instanceof Error ? err.message : err);
  }
}
