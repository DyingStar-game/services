/**
 * The levels: which powers are above which, and so whose laws apply in a place.
 */
import { asc, notInArray, sql } from 'drizzle-orm';

import { db } from '../db/connection.js';
import { jurisdictions, powers, type Power } from '../db/schema/index.js';
import { listPowers as readPowers } from './social.client.js';

export type Place = typeof jurisdictions.$inferSelect;

/** Reads the powers again from Social. One that no longer exists is forgotten; its laws apply nowhere. */
export async function syncPowers(): Promise<number> {
  const found = await readPowers();
  // An empty Social is a Social that was just wiped: what is known is worth more.
  if (found.length === 0) return 0;
  await db.transaction(async (tx) => {
    await tx.delete(powers).where(notInArray(powers.id, found.map((p) => p.id)));
    await tx
      .insert(powers)
      .values(found)
      .onConflictDoUpdate({
        target: powers.id,
        set: { name: sql`excluded.name`, level: sql`excluded.level`, parentId: sql`excluded.parent_id` },
      });
  });
  return found.length;
}

/** The powers and the places, read once. */
export class Territory {
  private readonly byId: Map<string, Power>;

  constructor(
    public readonly places: Place[],
    public readonly powers: Power[],
  ) {
    this.byId = new Map(powers.map((p) => [p.id, p]));
  }

  /** A power and those above it, the nearest first. */
  upFrom(id: string): string[] {
    const chain: string[] = [];
    for (let at: string | null = id; at && !chain.includes(at); at = this.byId.get(at)?.parentId ?? null) chain.push(at);
    return chain;
  }

  /** The powers whose laws apply in a place, the nearest first. */
  over(place: Place): string[] {
    return [...new Set([...(place.localId ? this.upFrom(place.localId) : []), ...this.upFrom(place.authorityId)])];
  }

  /** The places a power governs, itself or through those below it. */
  placesUnder(id: string): Place[] {
    return this.places.filter((p) => this.over(p).includes(id));
  }

  /** Whether an id names a power below another, or itself. */
  isUnder(id: string, above: string): boolean {
    return this.upFrom(id).includes(above);
  }
}

export async function territory(): Promise<Territory> {
  const [places, known] = await Promise.all([
    db.select().from(jurisdictions).orderBy(asc(jurisdictions.authorityName), asc(jurisdictions.name)),
    db.select().from(powers).orderBy(asc(powers.name)),
  ]);
  // A power Social has not told yet still governs the places it was given.
  const missing = new Map(
    places.filter((p) => !known.some((k) => k.id === p.authorityId)).map((p) => [p.authorityId, p.authorityName]),
  );
  return new Territory(places, [...known, ...[...missing].map(([id, name]) => ({ id, name, level: 'unknown', parentId: null }))]);
}

/** Every power, with how many places its laws can reach. */
export async function listPowers(): Promise<(Power & { places: number })[]> {
  const land = await territory();
  const reach = new Map<string, number>();
  for (const place of land.places) for (const id of land.over(place)) reach.set(id, (reach.get(id) ?? 0) + 1);
  return land.powers.map((p) => ({ ...p, places: reach.get(p.id) ?? 0 }));
}
