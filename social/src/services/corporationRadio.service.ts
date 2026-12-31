/**
 * The radio channels a corporation makes for itself: which ranks hear each, which speak on it. Read by its
 * members, changed by its CEO and the ranks holding `manage_radio`. Who is on them: radio.service.
 */
import { and, asc, count, eq, inArray } from 'drizzle-orm';

import { db, type Db } from '../db/connection.js';
import { corporationRadioChannelRanks, corporationRadioChannels, corporationRanks } from '../db/schema/index.js';
import { t } from '../i18n/index.js';
import { conflict, notFound } from '../lib/httpError.js';
import { recordCorporationActivity } from './corporationActivity.service.js';
import { hasCorporationPermission, requireCorporationMember, requireCorporationPermission } from './corporations.service.js';

/** Channels a corporation can have: the client offers them all in one list. */
export const RADIO_CHANNELS_MAX = 20;

/** A rank on a channel. */
export interface RadioChannelRank {
  rankId: number;
  canSpeak: boolean;
}

export interface RadioChannelInput {
  name: string;
  ranks: RadioChannelRank[];
}

export interface RadioChannelView extends RadioChannelInput {
  id: string;
}

type Tx = Parameters<Parameters<Db['transaction']>[0]>[0];

function isUniqueViolation(err: unknown): boolean {
  const pgError = (err as { cause?: unknown })?.cause ?? err;
  return (pgError as { code?: string } | undefined)?.code === '23505';
}

/** The channels of a corporation, by name. */
async function channelsOf(corporationId: string): Promise<RadioChannelView[]> {
  const rows = await db
    .select({
      id: corporationRadioChannels.id,
      name: corporationRadioChannels.name,
      rankId: corporationRadioChannelRanks.rankId,
      canSpeak: corporationRadioChannelRanks.canSpeak,
    })
    .from(corporationRadioChannels)
    .leftJoin(corporationRadioChannelRanks, eq(corporationRadioChannelRanks.channelId, corporationRadioChannels.id))
    .where(eq(corporationRadioChannels.corporationId, corporationId))
    .orderBy(asc(corporationRadioChannels.name), asc(corporationRadioChannelRanks.rankId));
  const channels = new Map<string, RadioChannelView>();
  for (const { id, name, rankId, canSpeak } of rows) {
    const channel = channels.get(id) ?? { id, name, ranks: [] };
    if (rankId !== null) channel.ranks.push({ rankId, canSpeak: canSpeak ?? false });
    channels.set(id, channel);
  }
  return [...channels.values()];
}

/** Puts these ranks on a channel, in place of those it had. */
async function setRanks(tx: Tx, corporationId: string, channelId: string, wanted: RadioChannelRank[]): Promise<void> {
  await tx.delete(corporationRadioChannelRanks).where(eq(corporationRadioChannelRanks.channelId, channelId));
  const byId = new Map(wanted.map((rank) => [rank.rankId, rank.canSpeak]));
  if (byId.size === 0) return;
  const known = await tx
    .select({ id: corporationRanks.id })
    .from(corporationRanks)
    .where(and(eq(corporationRanks.corporationId, corporationId), inArray(corporationRanks.id, [...byId.keys()])));
  for (const rankId of byId.keys()) {
    if (!known.some((rank) => rank.id === rankId)) throw notFound(t('not_found.rank', { id: rankId }));
  }
  await tx
    .insert(corporationRadioChannelRanks)
    .values([...byId].map(([rankId, canSpeak]) => ({ channelId, rankId, canSpeak })));
}

/**
 * The channels of a corporation, for one of its members.
 * @param corporationId - Corporation id.
 * @param playerId - Reading player.
 * @returns The channels, and whether this player may change them.
 */
export async function listRadioChannels(
  corporationId: string,
  playerId: string,
): Promise<{ items: RadioChannelView[]; canManage: boolean }> {
  const { rank } = await requireCorporationMember(corporationId, playerId);
  return { items: await channelsOf(corporationId), canManage: hasCorporationPermission(rank, 'manage_radio') };
}

/**
 * Creates a channel.
 * @param corporationId - Corporation id.
 * @param actorId - Acting player.
 * @param input - Its name and ranks.
 * @returns Created channel.
 */
export async function createRadioChannel(corporationId: string, actorId: string, input: RadioChannelInput): Promise<RadioChannelView> {
  await requireCorporationPermission(corporationId, actorId, 'manage_radio');
  const [{ total }] = await db
    .select({ total: count() })
    .from(corporationRadioChannels)
    .where(eq(corporationRadioChannels.corporationId, corporationId));
  if (total >= RADIO_CHANNELS_MAX) throw conflict(t('conflict.radio_channels_full', { max: RADIO_CHANNELS_MAX }));
  try {
    return await db.transaction(async (tx) => {
      const [{ id }] = await tx.insert(corporationRadioChannels).values({ corporationId, name: input.name }).returning();
      await setRanks(tx, corporationId, id, input.ranks);
      await recordCorporationActivity(corporationId, actorId, 'radio_channel_created', { channel: input.name }, tx);
      return { id, ...input };
    });
  } catch (err) {
    if (isUniqueViolation(err)) throw conflict(t('conflict.radio_channel_exists', { name: input.name }));
    throw err;
  }
}

/**
 * Changes the name of a channel, its ranks, or both.
 * @param corporationId - Corporation id.
 * @param actorId - Acting player.
 * @param channelId - Channel id.
 * @param patch - What changes; `ranks` replaces them all.
 * @returns Updated channel.
 */
export async function updateRadioChannel(
  corporationId: string,
  actorId: string,
  channelId: string,
  patch: Partial<RadioChannelInput>,
): Promise<RadioChannelView> {
  await requireCorporationPermission(corporationId, actorId, 'manage_radio');
  const channel = (await channelsOf(corporationId)).find((c) => c.id === channelId);
  if (!channel) throw notFound(t('not_found.radio_channel', { id: channelId }));
  const updated = { ...channel, ...patch };
  try {
    await db.transaction(async (tx) => {
      await tx.update(corporationRadioChannels).set({ name: updated.name }).where(eq(corporationRadioChannels.id, channelId));
      if (patch.ranks) await setRanks(tx, corporationId, channelId, patch.ranks);
      await recordCorporationActivity(corporationId, actorId, 'radio_channel_updated', { channel: updated.name, fields: Object.keys(patch) }, tx);
    });
  } catch (err) {
    if (isUniqueViolation(err)) throw conflict(t('conflict.radio_channel_exists', { name: updated.name }));
    throw err;
  }
  return updated;
}

/**
 * Deletes a channel.
 * @param corporationId - Corporation id.
 * @param actorId - Acting player.
 * @param channelId - Channel id.
 */
export async function deleteRadioChannel(corporationId: string, actorId: string, channelId: string): Promise<void> {
  await requireCorporationPermission(corporationId, actorId, 'manage_radio');
  await db.transaction(async (tx) => {
    const [gone] = await tx
      .delete(corporationRadioChannels)
      .where(and(eq(corporationRadioChannels.id, channelId), eq(corporationRadioChannels.corporationId, corporationId)))
      .returning();
    if (!gone) throw notFound(t('not_found.radio_channel', { id: channelId }));
    await recordCorporationActivity(corporationId, actorId, 'radio_channel_deleted', { channel: gone.name }, tx);
  });
}
