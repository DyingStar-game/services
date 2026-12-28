/**
 * The people whose name a player knows.
 */
import { desc, eq } from 'drizzle-orm';

import { db } from '../db/connection.js';
import { playerAcquaintances } from '../db/schema/index.js';

/** The game loads the whole list once: the latest met, past which the oldest are strangers again. */
const MOST = 5000;

/** Someone whose name a player knows. */
export interface Acquaintance {
  person: string;
  name: string;
  metAt: Date;
}

/**
 * Keeps the name `person` gave to a player (a new name replaces the former).
 * @param playerId - Who was told; must have a profile.
 * @param person - Game id of the person met.
 * @param name - The name they gave.
 */
export async function rememberAcquaintance(playerId: string, person: string, name: string): Promise<void> {
  await db
    .insert(playerAcquaintances)
    .values({ playerId, person, name })
    .onConflictDoUpdate({ target: [playerAcquaintances.playerId, playerAcquaintances.person], set: { name } });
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
    .orderBy(desc(playerAcquaintances.metAt))
    .limit(MOST);
}
