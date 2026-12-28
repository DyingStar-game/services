/**
 * Radio channels of a player, as a chain of command: the squad's, where every member speaks, and the
 * command's, where the leaders of a corporation's squads speak with its officers. The game client asks
 * who is on them; the voice itself never comes through here.
 */
import { and, eq, or, sql } from 'drizzle-orm';

import { db } from '../db/connection.js';
import { corporationMembers, corporationRanks, groupMembers, groups } from '../db/schema/index.js';
import { listCorporationMemberships } from './corporations.service.js';
import { getPlayerGroup } from './groups.service.js';

/** One channel: what it belongs to, and the players on it (the caller included). */
export interface RadioChannel {
  id: string;
  name: string;
  members: string[];
}

export interface RadioChannels {
  squad: RadioChannel | null;
  command: RadioChannel | null;
}

/** Who is on the command channel of a corporation: its CEO, the ranks that manage members, the squad leaders. */
async function commandOf(corporationId: string): Promise<string[]> {
  const rows = await db
    .selectDistinct({ playerId: corporationMembers.playerId })
    .from(corporationMembers)
    .innerJoin(corporationRanks, eq(corporationRanks.id, corporationMembers.rankId))
    .leftJoin(groups, eq(groups.ownerId, corporationMembers.playerId))
    .where(
      and(
        eq(corporationMembers.corporationId, corporationId),
        or(
          eq(corporationRanks.isCeo, true),
          sql`'manage_members' = any(${corporationRanks.permissions})`,
          sql`${groups.id} is not null`,
        ),
      ),
    );
  return rows.map((row) => row.playerId).sort();
}

/**
 * The radio channels of a player. With several corporations, the first by name, as in the chat.
 * @param playerId - Player id.
 * @returns Each channel, or null when the player is not on it.
 */
export async function getRadioChannels(playerId: string): Promise<RadioChannels> {
  const [membership, corporations] = await Promise.all([
    getPlayerGroup(playerId),
    listCorporationMemberships(playerId, 1, 0),
  ]);
  let squad: RadioChannel | null = null;
  if (membership) {
    const { id, name } = membership.group;
    const rows = await db.select({ playerId: groupMembers.playerId }).from(groupMembers).where(eq(groupMembers.groupId, id));
    squad = { id, name, members: rows.map((row) => row.playerId).sort() };
  }
  let command: RadioChannel | null = null;
  const corporation = corporations.items[0]?.corporation;
  if (corporation) {
    const members = await commandOf(corporation.id);
    if (members.includes(playerId)) command = { id: corporation.id, name: corporation.name, members };
  }
  return { squad, command };
}
