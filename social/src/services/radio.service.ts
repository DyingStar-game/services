/**
 * The radio channels a player can tune to, and who is on each: their squad's, the command of their
 * corporation (its CEO, the ranks that manage members, its squad leaders), and those the corporation made
 * for itself (corporationRadio.service). The game client asks; the voice itself never comes through here.
 *
 * `members` is who hears a channel. Somebody listening in one day would be one more of them.
 */
import { and, asc, eq, or, sql } from 'drizzle-orm';

import { db } from '../db/connection.js';
import {
  corporationMembers,
  corporationRadioChannelRanks,
  corporationRadioChannels,
  corporationRanks,
  groupMembers,
  groups,
} from '../db/schema/index.js';
import { getCorporationMembership, listCorporationMemberships } from './corporations.service.js';
import { getPlayerGroup } from './groups.service.js';

/** One channel the player is on. */
export interface RadioChannel {
  id: string;
  /** Where it comes from. */
  kind: 'squad' | 'command' | 'corporation';
  /** The squad's name, the corporation's, or the one the channel was given. */
  name: string;
  /** Who hears it, and who may speak on it: the caller included. */
  members: string[];
  speakers: string[];
}

/** The command of a corporation, its CEO included. */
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

/** Every channel a corporation made, by name, in one query. The CEO is on all of them, whatever their ranks. */
async function madeBy(corporationId: string): Promise<RadioChannel[]> {
  const rows = await db
    .select({
      id: corporationRadioChannels.id,
      name: corporationRadioChannels.name,
      playerId: corporationMembers.playerId,
      isCeo: corporationRanks.isCeo,
      canSpeak: corporationRadioChannelRanks.canSpeak,
    })
    .from(corporationRadioChannels)
    .innerJoin(corporationMembers, eq(corporationMembers.corporationId, corporationRadioChannels.corporationId))
    .innerJoin(corporationRanks, eq(corporationRanks.id, corporationMembers.rankId))
    .leftJoin(
      corporationRadioChannelRanks,
      and(
        eq(corporationRadioChannelRanks.channelId, corporationRadioChannels.id),
        eq(corporationRadioChannelRanks.rankId, corporationMembers.rankId),
      ),
    )
    .where(
      and(
        eq(corporationRadioChannels.corporationId, corporationId),
        or(eq(corporationRanks.isCeo, true), sql`${corporationRadioChannelRanks.rankId} is not null`),
      ),
    )
    .orderBy(asc(corporationRadioChannels.name), asc(corporationMembers.playerId));
  const channels = new Map<string, RadioChannel>();
  for (const { id, name, playerId, isCeo, canSpeak } of rows) {
    const channel = channels.get(id) ?? { id, kind: 'corporation' as const, name, members: [], speakers: [] };
    channel.members.push(playerId);
    if (isCeo || canSpeak) channel.speakers.push(playerId);
    channels.set(id, channel);
  }
  return [...channels.values()];
}

/**
 * The radio channels a player is on: the squad's, the command's, then those of the corporation by name.
 * @param playerId - Player id.
 * @param corporationId - Which corporation, for a player of several; the first by name when not given or
 *   when they do not belong to it.
 * @returns Channels.
 */
export async function getRadioChannels(playerId: string, corporationId?: string): Promise<RadioChannel[]> {
  const [membership, chosen] = await Promise.all([
    getPlayerGroup(playerId),
    corporationId ? getCorporationMembership(corporationId, playerId) : null,
  ]);
  const channels: RadioChannel[] = [];
  if (membership) {
    const { id, name } = membership.group;
    const rows = await db.select({ playerId: groupMembers.playerId }).from(groupMembers).where(eq(groupMembers.groupId, id));
    const members = rows.map((row) => row.playerId).sort();
    channels.push({ id, kind: 'squad', name, members, speakers: members });
  }
  const corporation = (chosen ?? (await listCorporationMemberships(playerId, 1, 0)).items[0])?.corporation;
  if (corporation) {
    const [members, made] = await Promise.all([commandOf(corporation.id), madeBy(corporation.id)]);
    channels.push({ id: corporation.id, kind: 'command', name: corporation.name, members, speakers: members }, ...made);
  }
  return channels.filter((channel) => channel.members.includes(playerId));
}
