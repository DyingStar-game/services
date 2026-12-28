/**
 * Sanctions: issue (manual or automatic), revoke, and query active ones.
 */
import { and, count, desc, eq, gt, inArray, isNull, or } from 'drizzle-orm';
import { t } from '../i18n/index.js';

import { db } from '../db/connection.js';
import { sanctions, type Sanction, type SanctionType } from '../db/schema/index.js';
import { notFound } from '../lib/httpError.js';
import { page, type Page } from '../lib/pagination.js';
import { recordActivity } from './activity.service.js';
import { logModeration } from './moderationLog.service.js';
import { requireNotNpc, requireProfile } from './profiles.service.js';

/** Sanction types that close the social API for the player. */
const BLOCKING: SanctionType[] = ['suspension', 'ban'];

/** Sanction types that take the player's voice away: a mute, and all that closes more than it. */
const SILENCING: SanctionType[] = ['mute', ...BLOCKING];

function activeCondition(playerId: string) {
  return and(
    eq(sanctions.playerId, playerId),
    isNull(sanctions.revokedAt),
    or(isNull(sanctions.expiresAt), gt(sanctions.expiresAt, new Date())),
  );
}

/** A player shut out of the game, and the sanction that keeps them out the longest. */
export interface BarredPlayer {
  playerId: string;
  type: SanctionType;
  reason: string;
  /** Null when it has no end. */
  expiresAt: Date | null;
}

/**
 * What the active sanctions of these players take from them in game, in one query.
 * @param playerIds - Players to look at.
 * @returns `silenced`: may not speak (a mute, a suspension, a ban), sorted; `barred`: may not play.
 */
export async function listRestrictions(playerIds: string[]): Promise<{ silenced: string[]; barred: BarredPlayer[] }> {
  if (playerIds.length === 0) return { silenced: [], barred: [] };
  const rows = await db
    .select()
    .from(sanctions)
    .where(
      and(
        inArray(sanctions.playerId, playerIds),
        inArray(sanctions.type, SILENCING),
        isNull(sanctions.revokedAt),
        or(isNull(sanctions.expiresAt), gt(sanctions.expiresAt, new Date())),
      ),
    );
  const end = (expiresAt: Date | null) => expiresAt?.getTime() ?? Infinity;
  const barred = new Map<string, BarredPlayer>();
  for (const { playerId, type, reason, expiresAt } of rows) {
    if (!BLOCKING.includes(type)) continue;
    const known = barred.get(playerId);
    if (!known || end(expiresAt) > end(known.expiresAt)) barred.set(playerId, { playerId, type, reason, expiresAt });
  }
  return { silenced: [...new Set(rows.map((row) => row.playerId))].sort(), barred: [...barred.values()] };
}

/**
 * Active (not revoked, not expired) sanctions of a player.
 * @param playerId - Player id.
 * @returns Active sanctions, newest first.
 */
export async function listActiveSanctions(playerId: string): Promise<Sanction[]> {
  return db.select().from(sanctions).where(activeCondition(playerId)).orderBy(desc(sanctions.createdAt));
}

/**
 * Full sanction history of a player.
 * @param playerId - Player id.
 * @param limit - Max rows.
 * @returns Sanctions, newest first.
 */
export async function listSanctionHistory(playerId: string, limit: number): Promise<Sanction[]> {
  return db.select().from(sanctions).where(eq(sanctions.playerId, playerId)).orderBy(desc(sanctions.createdAt)).limit(limit);
}

/**
 * Active suspension or ban, if any.
 * @param playerId - Player id.
 * @returns The blocking sanction, or null.
 */
export async function getBlockingSanction(playerId: string): Promise<Sanction | null> {
  const active = await listActiveSanctions(playerId);
  return active.find((s) => BLOCKING.includes(s.type)) ?? null;
}

/**
 * Whether the player already has an active sanction of this type.
 * @param playerId - Player id.
 * @param type - Sanction type.
 * @returns True if one is active.
 */
export async function hasActiveSanction(playerId: string, type: SanctionType): Promise<boolean> {
  const active = await listActiveSanctions(playerId);
  return active.some((s) => s.type === type);
}

/**
 * Issues a sanction.
 * @param playerId - Target player.
 * @param input - Type, reason, optional duration in hours (null/undefined = permanent).
 * @param issuedBy - Moderator id, or null for automatic sanctions.
 * @returns Created sanction.
 */
export async function issueSanction(
  playerId: string,
  input: { type: SanctionType; reason: string; durationHours?: number | null },
  issuedBy: string | null,
): Promise<Sanction> {
  await requireProfile(playerId);
  await requireNotNpc(playerId);
  const expiresAt =
    input.type === 'warning'
      ? new Date()
      : input.durationHours
        ? new Date(Date.now() + input.durationHours * 3_600_000)
        : null;
  const [sanction] = await db
    .insert(sanctions)
    .values({ playerId, type: input.type, reason: input.reason, automatic: issuedBy === null, issuedBy, expiresAt })
    .returning();
  await recordActivity(playerId, 'sanction_received', { sanctionId: sanction.id, type: sanction.type, expiresAt });
  await logModeration(issuedBy, 'sanction_issued', playerId, { sanctionId: sanction.id, type: sanction.type, reason: input.reason });
  return sanction;
}

/**
 * Revokes an active sanction.
 * @param sanctionId - Sanction id.
 * @param actorId - Moderator id.
 * @returns Updated sanction.
 */
export async function revokeSanction(sanctionId: number, actorId: string): Promise<Sanction> {
  const [existing] = await db.select().from(sanctions).where(eq(sanctions.id, sanctionId)).limit(1);
  if (!existing || existing.revokedAt) throw notFound(t('not_found.sanction', { id: sanctionId }));
  const [updated] = await db
    .update(sanctions)
    .set({ revokedAt: new Date(), revokedBy: actorId })
    .where(eq(sanctions.id, sanctionId))
    .returning();
  await recordActivity(existing.playerId, 'sanction_revoked', { sanctionId, type: existing.type });
  await logModeration(actorId, 'sanction_revoked', existing.playerId, { sanctionId, type: existing.type });
  return updated;
}

/**
 * Sanctions listing for the moderation dashboard.
 * @param filter - Optional player filter and active-only flag.
 * @param limit - Page size.
 * @param offset - Rows to skip.
 * @returns Page of sanctions, newest first.
 */
export async function listSanctions(
  filter: { playerId?: string; activeOnly: boolean },
  limit: number,
  offset: number,
): Promise<Page<Sanction>> {
  const conditions = [];
  if (filter.playerId) conditions.push(eq(sanctions.playerId, filter.playerId));
  if (filter.activeOnly) {
    conditions.push(isNull(sanctions.revokedAt), or(isNull(sanctions.expiresAt), gt(sanctions.expiresAt, new Date())));
  }
  const condition = conditions.length ? and(...conditions) : undefined;
  const [totalRow, rows] = await Promise.all([
    db.select({ total: count() }).from(sanctions).where(condition),
    db
      .select()
      .from(sanctions)
      .where(condition)
      .orderBy(desc(sanctions.createdAt), desc(sanctions.id))
      .limit(limit)
      .offset(offset),
  ]);
  return page(rows, totalRow[0].total, limit, offset);
}
