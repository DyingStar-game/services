/**
 * The people whose name a player knows.
 */
import { and, asc, desc, eq, inArray } from 'drizzle-orm';

import { db } from '../db/connection.js';
import { playerAcquaintances } from '../db/schema/index.js';

/** The most names kept for a player, whom the game loads at once: past it, the oldest met are strangers again. */
export const MOST = 5000;

/** `person` settles a tie: what is listed is what is kept. */
const LATEST_FIRST = [desc(playerAcquaintances.metAt), asc(playerAcquaintances.person)];

/** Someone whose name a player knows. */
export interface Acquaintance {
  person: string;
  name: string;
  metAt: Date;
}

/**
 * Keeps the name `person` gave to a player (a new name replaces the former), and forgets the oldest past {@link MOST}.
 * @param playerId - Who was told; must have a profile.
 * @param person - Game id of the person met.
 * @param name - The name they gave.
 */
export async function rememberAcquaintance(playerId: string, person: string, name: string): Promise<void> {
  await db
    .insert(playerAcquaintances)
    .values({ playerId, person, name })
    .onConflictDoUpdate({ target: [playerAcquaintances.playerId, playerAcquaintances.person], set: { name } });
  const forgotten = db
    .select({ person: playerAcquaintances.person })
    .from(playerAcquaintances)
    .where(eq(playerAcquaintances.playerId, playerId))
    .orderBy(...LATEST_FIRST)
    .offset(MOST);
  await db
    .delete(playerAcquaintances)
    .where(and(eq(playerAcquaintances.playerId, playerId), inArray(playerAcquaintances.person, forgotten)));
}

/**
 * Whom a player knows by name, the latest met first.
 * @param playerId - Player id.
 */
export async function listAcquaintances(playerId: string): Promise<Acquaintance[]> {
  return db
    .select({ person: playerAcquaintances.person, name: playerAcquaintances.name, metAt: playerAcquaintances.metAt })
    .from(playerAcquaintances)
    .where(eq(playerAcquaintances.playerId, playerId))
    .orderBy(...LATEST_FIRST)
    .limit(MOST);
}
