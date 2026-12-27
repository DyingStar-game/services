/**
 * The zones laws can name: the points of interest of the powers, each in the place it stands in.
 *
 * The inventory holds them; a copy is kept here so that judging, reviewing and answering the game never wait
 * for it.
 */
import { and, asc, eq, gt, isNull, notInArray, or, sql } from 'drizzle-orm';

import { db } from '../db/connection.js';
import { laws, zones, type Zone } from '../db/schema/index.js';
import { t } from '../i18n/index.js';
import { HttpError, notFound } from '../lib/httpError.js';
import { geometryOf, type Circle } from '../review.js';
import { POI_PREFIX, poisIn, type Condition } from '../rules.js';
import { createZone, deleteZone, listZones as readZones, updateZone, type ZoneShape } from './inventory.client.js';
import { territory, type Place } from './powers.service.js';
import { UpstreamError } from './upstream.js';

/** Reads the zones again from the inventory. */
export async function syncZones(): Promise<number> {
  const found = await readZones();
  // An empty inventory is one that was just wiped: what is known is worth more.
  if (found.length === 0) return 0;
  await db.transaction(async (tx) => {
    await tx.delete(zones).where(notInArray(zones.id, found.map((z) => z.id)));
    await tx.insert(zones).values(found).onConflictDoUpdate({
      target: zones.id,
      set: {
        ownerId: sql`excluded.owner_id`,
        name: sql`excluded.name`,
        scene: sql`excluded.scene`,
        x: sql`excluded.x`,
        y: sql`excluded.y`,
        z: sql`excluded.z`,
        radiusM: sql`excluded.radius_m`,
        objectId: sql`excluded.object_id`,
        drawn: sql`excluded.drawn`,
      },
    });
  });
  return found.length;
}

// ── On the ground ────────────────────────────────────────────────────────────

type Vector = [number, number, number];
const dot = (a: Vector, b: Vector) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const scaled = (a: Vector, k: number): Vector => [a[0] * k, a[1] * k, a[2] * k];
const plus = (a: Vector, b: Vector): Vector => [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
const unit = (a: Vector): Vector => scaled(a, 1 / Math.hypot(...a));
const cross = (a: Vector, b: Vector): Vector => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const at = (z: Pick<Zone, 'x' | 'y' | 'z'>): Vector => [z.x, z.y, z.z];

/** East and north on the ground there; the pole of a body is its +Y, as on the maps of the admin panel. */
function compass(point: Vector): { east: Vector; north: Vector } {
  const up = unit(point);
  const pole: Vector = Math.abs(up[1]) > 0.999_999 ? [1, 0, 0] : [0, 1, 0];
  const north = unit(plus(pole, scaled(up, -dot(pole, up))));
  return { east: cross(north, up), north };
}

/** Metres to the east and the north of `center`. */
function offsetFrom(center: Vector, point: Vector): { eastM: number; northM: number } {
  const { east, north } = compass(center);
  const d = plus(point, scaled(center, -1));
  return { eastM: dot(d, east), northM: dot(d, north) };
}

/** The reverse, at the height of `center`. */
function pointAt(center: Vector, eastM: number, northM: number): Pick<Zone, 'x' | 'y' | 'z'> {
  const { east, north } = compass(center);
  const [x, y, z] = scaled(unit(plus(center, plus(scaled(east, eastM), scaled(north, northM)))), Math.hypot(...center));
  return { x, y, z };
}

const distance = (a: Zone, b: Zone) => Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z);

/** A zone, and the place it stands in. */
export interface PlacedZone extends Zone {
  code: string;
  placeId: string;
}

/** The zones, read once and put in their places. */
export class ZoneMap {
  readonly placed: PlacedZone[];
  private readonly middles: Map<string, Zone>;

  constructor(places: Place[], all: Zone[]) {
    const byObject = new Map(all.flatMap((z) => (z.objectId ? [[z.objectId, z] as const] : [])));
    this.middles = new Map(places.flatMap((p) => {
      const middle = byObject.get(p.placeId);
      return middle ? [[p.placeId, middle] as const] : [];
    }));
    // The zone of a village is the village itself: a law names it as a place.
    const villages = new Set([...this.middles.values()].map((m) => m.id));
    this.placed = [...this.middles].flatMap(([placeId, middle]) =>
      all
        .filter((z) => !villages.has(z.id) && z.scene === middle.scene && distance(z, middle) <= middle.radiusM)
        .map((z) => ({ ...z, code: `${POI_PREFIX}${z.id}`, placeId })),
    );
  }

  /** The circle of a place itself; undefined when the inventory does not know it. */
  middleOf(placeId: string): Zone | undefined {
    return this.middles.get(placeId);
  }

  /** The circles these conditions name. */
  named(...conditions: Condition[][]): PlacedZone[] {
    const ids = new Set(conditions.flatMap(poisIn));
    return this.placed.filter((z) => ids.has(z.id));
  }

  /** What the map says of the zones these conditions name, for a review. */
  geometry(...conditions: Condition[][]): Condition[] {
    return geometryOf(this.named(...conditions));
  }
}

export async function zoneMap(places: Place[]): Promise<ZoneMap> {
  return new ZoneMap(places, await db.select().from(zones).orderBy(asc(zones.name)));
}

/** The circles the laws of a place name there, for the game to measure. */
export const circlesIn = (map: ZoneMap, placeId: string, conditions: Condition[][]): Circle[] =>
  map
    .named(...conditions)
    .filter((z) => z.placeId === placeId)
    .map(({ code, x, y, z, radiusM }) => ({ code, x, y, z, radiusM }));

// ── Drawing them ─────────────────────────────────────────────────────────────

/** A zone as a form draws it, on the ground of its place. */
export interface DrawnZone {
  id: string;
  code: string;
  name: string;
  placeId: string;
  ownerId: string;
  eastM: number;
  northM: number;
  radiusM: number;
  drawn: boolean;
}

function toDrawn(zone: PlacedZone, middle: Zone): DrawnZone {
  const { id, code, name, placeId, ownerId, radiusM, drawn } = zone;
  return { id, code, name, placeId, ownerId, ...offsetFrom(at(middle), at(zone)), radiusM, drawn };
}

/** Every zone, and the places zones can be drawn in with their radius. */
export async function listZones(): Promise<{ items: DrawnZone[]; places: { placeId: string; radiusM: number }[] }> {
  const { places } = await territory();
  const map = await zoneMap(places);
  return {
    items: map.placed.map((z) => toDrawn(z, map.middleOf(z.placeId) as Zone)),
    places: places.flatMap(({ placeId }) => {
      const middle = map.middleOf(placeId);
      return middle ? [{ placeId, radiusM: middle.radiusM }] : [];
    }),
  };
}

/** Where a zone is drawn: in the bounds of its place, beyond which its laws do not apply. */
function shapeIn(middle: Zone, z: { name: string; eastM: number; northM: number; radiusM: number }): ZoneShape {
  if (Math.hypot(z.eastM, z.northM) > middle.radiusM || z.radiusM > middle.radiusM) {
    throw new HttpError(422, 'ZONE_OUT_OF_PLACE', t('zone.out_of_place'));
  }
  return { name: z.name, radiusM: z.radiusM, ...pointAt(at(middle), z.eastM, z.northM) };
}

export async function drawZone(z: { authorityId: string; placeId: string; name: string; eastM: number; northM: number; radiusM: number }): Promise<DrawnZone> {
  const land = await territory();
  const place = land.places.find((p) => p.placeId === z.placeId);
  const middle = (await zoneMap(land.places)).middleOf(z.placeId);
  if (!place || !middle || !land.over(place).includes(z.authorityId)) throw new HttpError(422, 'ZONE_OUT_OF_PLACE', t('zone.not_governed'));
  const zone = await createZone(z.authorityId, middle.scene, shapeIn(middle, z));
  await db.insert(zones).values(zone).onConflictDoNothing();
  return toDrawn({ ...zone, code: `${POI_PREFIX}${zone.id}`, placeId: z.placeId }, middle);
}

/** The laws, in force, on trial or announced, that name a zone. */
async function lawsNaming(id: string) {
  const standing = await db.select().from(laws).where(and(isNull(laws.supersededBy), or(isNull(laws.endsAt), gt(laws.endsAt, new Date()))));
  return standing.filter((l) => poisIn(l.conditions).includes(id));
}

/** A zone drawn here, with where it stands. The others belong to the game: they are not moved from here. */
async function drawnZone(id: string): Promise<{ zone: PlacedZone; middle: Zone }> {
  const map = await zoneMap((await territory()).places);
  const zone = map.placed.find((z) => z.id === id);
  if (!zone) throw notFound(t('not_found.zone', { id }));
  if (!zone.drawn) throw new HttpError(409, 'ZONE_NOT_DRAWN', t('zone.not_drawn'));
  return { zone, middle: map.middleOf(zone.placeId) as Zone };
}

/** Moves, widens or renames a zone. Under a law in force it changes the law: a lead's doing. */
export async function moveZone(id: string, change: Partial<Pick<DrawnZone, 'name' | 'eastM' | 'northM' | 'radiusM'>>, lead: boolean): Promise<DrawnZone> {
  const { zone, middle } = await drawnZone(id);
  if (!lead && (await lawsNaming(id)).some((l) => l.enforced)) throw new HttpError(403, 'LEAD_REQUIRED', t('law.lead_required'));
  const moved = await updateZone(id, shapeIn(middle, { ...toDrawn(zone, middle), ...change }));
  await db.update(zones).set(moved).where(eq(zones.id, id));
  return toDrawn({ ...zone, ...moved }, middle);
}

/** Removes a zone no law names any more. */
export async function removeZone(id: string): Promise<void> {
  await drawnZone(id);
  if ((await lawsNaming(id)).length > 0) throw new HttpError(409, 'ZONE_IN_USE', t('zone.in_use'));
  await deleteZone(id).catch((err: unknown) => {
    // Already gone over there: only the copy is left.
    if (!(err instanceof UpstreamError && err.upstreamStatus === 404)) throw err;
  });
  await db.delete(zones).where(eq(zones.id, id));
}
