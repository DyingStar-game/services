/**
 * Inventory: the points of interest of the powers, which laws name as zones.
 */
import type { Zone } from '../db/schema/index.js';
import { call } from './upstream.js';

interface Poi {
  id: string;
  ownerId: string;
  name: string;
  scene: string | null;
  x: number;
  y: number;
  z: number;
  radiusM: number | null;
  metadata: Record<string, unknown> | null;
}

/** What a law zone carries in its `metadata`: this service drew it. */
const DRAWN = { lawZone: true };

/** The zone a point of interest makes; null for a mere point, or one in open space. */
function zoneOf(p: Poi): Zone | null {
  if (!p.radiusM || !p.scene || p.scene === 'space') return null;
  const { id, ownerId, name, scene, x, y, z, radiusM } = p;
  const object = p.metadata?.persistence;
  return { id, ownerId, name, scene, x, y, z, radiusM, objectId: typeof object === 'string' ? object : null, drawn: p.metadata?.lawZone === true };
}

const PAGE = 100;

/** Every zone held by a power. */
export async function listZones(): Promise<Zone[]> {
  const found = new Map<string, Zone | null>();
  for (let offset = 0; ; offset += PAGE) {
    const { items, total } = await call<{ items: Poi[]; total: number }>('inventory', 'GET', `/pois?ownerType=political&limit=${PAGE}&offset=${offset}`);
    for (const p of items) found.set(p.id, zoneOf(p));
    if (items.length === 0 || offset + items.length >= total) break;
  }
  return [...found.values()].filter((z) => z !== null);
}

export type ZoneShape = Pick<Zone, 'name' | 'x' | 'y' | 'z' | 'radiusM'>;

/** Draws a zone for a power. Players see it on their map: a law must be known. */
export async function createZone(ownerId: string, scene: string, shape: ZoneShape): Promise<Zone> {
  const body = { owner: { type: 'political', id: ownerId }, scene, visibility: 'public', metadata: DRAWN, ...shape };
  return zoneOf(await call<Poi>('inventory', 'POST', '/pois', body)) as Zone;
}

export async function updateZone(id: string, shape: ZoneShape): Promise<Zone> {
  return zoneOf(await call<Poi>('inventory', 'PATCH', `/pois/${id}`, shape)) as Zone;
}

export async function deleteZone(id: string): Promise<void> {
  await call('inventory', 'DELETE', `/pois/${id}`);
}
