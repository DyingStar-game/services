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

/** Whether an id is a simulated citizen's; somebody Social does not know is a player who just came. */
export async function isNpc(playerId: string): Promise<boolean> {
  return (await call<{ entityType: string } | null>('social', 'GET', `/players/${playerId}`))?.entityType === 'npc';
}

/** The powers a player belongs to, and the office they hold in each. */
export async function powersOf(playerId: string): Promise<{ id: string; office: string | null }[]> {
  const { items } = await call<{ items: { id: string; office?: { name: string } }[] }>('social', 'GET', `/players/${playerId}/politics?limit=100`);
  return items.map((p) => ({ id: p.id, office: p.office?.name ?? null }));
}

const PAGE = 100;

/** Every power, whatever its level. */
export async function listPowers(): Promise<{ id: string; name: string; level: string; parentId: string | null }[]> {
  type Entity = { id: string; name: string; type: string; parentId: string | null };
  const found: Entity[] = [];
  for (;;) {
    const { items, total } = await call<{ items: Entity[]; total: number }>('social', 'GET', `/politics?limit=${PAGE}&offset=${found.length}`);
    found.push(...items);
    if (items.length === 0 || found.length >= total) break;
  }
  return [...new Map(found.map(({ id, name, type, parentId }) => [id, { id, name, level: type, parentId }])).values()];
}

/** Tells a player something, if they are online. Never fails: a lost message must not undo a settlement. */
export async function notify(playerId: string, type: string, data: Record<string, unknown>): Promise<void> {
  try {
    await call('social', 'POST', `/players/${playerId}/notifications`, { type, data });
  } catch (err) {
    console.warn(`[law] notification ${type} lost for ${playerId}:`, err instanceof Error ? err.message : err);
  }
}
