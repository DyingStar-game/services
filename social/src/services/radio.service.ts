/**
 * Radio channels of a player, as a chain of command: the squad's, where every member speaks, and the
 * command's, where the leaders of a corporation's squads speak with its officers. The game client asks
 * who is on them; the voice itself never comes through here.
 */
import { and, eq, or, sql } from 'drizzle-orm';

import { db } from '../db/connection.js';
import { corporationMembers, corporationRanks, groupMembers, groups } from '../db/schema/index.js';
import { getCorporationMembership, listCorporationMemberships } from './corporations.service.js';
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
 * The radio channels of a player.
 * @param playerId - Player id.
 * @param corporationId - Whose command, for a player of several corporations; the first by name when not given or
 *   when they do not belong to it.
 * @returns Each channel, or null when the player is not on it.
 */
export async function getRadioChannels(playerId: string, corporationId?: string): Promise<RadioChannels> {
  const [membership, chosen] = await Promise.all([
    getPlayerGroup(playerId),
    corporationId ? getCorporationMembership(corporationId, playerId) : null,
  ]);
  let squad: RadioChannel | null = null;
  if (membership) {
    const { id, name } = membership.group;
    const rows = await db.select({ playerId: groupMembers.playerId }).from(groupMembers).where(eq(groupMembers.groupId, id));
    squad = { id, name, members: rows.map((row) => row.playerId).sort() };
  }
  let command: RadioChannel | null = null;
  const corporation = (chosen ?? (await listCorporationMemberships(playerId, 1, 0)).items[0])?.corporation;
  if (corporation) {
    const members = await commandOf(corporation.id);
    if (members.includes(playerId)) command = { id: corporation.id, name: corporation.name, members };
  }
  return { squad, command };
}
