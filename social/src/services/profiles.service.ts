/**
 * Player profiles: creation on first contact, updates, search and game-server stats.
 */
import { and, count, eq, ilike, inArray } from 'drizzle-orm';
import { t } from '../i18n/index.js';

import { db } from '../db/connection.js';
import { playerProfiles, type EntityType, type PlayerProfile, type RpSheet } from '../db/schema/index.js';
import { HttpError, conflict, notFound } from '../lib/httpError.js';
import { page, type Page } from '../lib/pagination.js';
import { recordActivity } from './activity.service.js';
import { addPlaytimeDelta, withLivePlaytime } from './playtime.service.js';

/** Fields a player may edit on their own profile. */
export interface ProfilePatch {
  displayName?: string;
  avatarUrl?: string | null;
  faction?: string | null;
  biography?: string | null;
  rpSheet?: RpSheet | null;
}

/** Fields accepted when creating/updating an NPC profile via the internal API. */
export interface NpcProfileInput {
  displayName: string;
  avatarUrl?: string | null;
  faction?: string | null;
  biography?: string | null;
  role?: string | null;
}

/** Stat deltas / values reported by the game server (reputation goes through `reputation.service`). */
export interface StatsUpdate {
  playtimeSecondsDelta?: number;
  role?: string | null;
}

const PG_UNIQUE_VIOLATION = '23505';

function isUniqueViolation(err: unknown): boolean {
  // drizzle wraps driver errors in DrizzleQueryError; the pg error sits in `cause`.
  const pgError = (err as { cause?: unknown })?.cause ?? err;
  return (pgError as { code?: string } | undefined)?.code === PG_UNIQUE_VIOLATION;
}

/**
 * Fetches a profile by player id.
 * @param playerId - Player id.
 * @returns Profile, or null if none.
 */
export async function getProfile(playerId: string): Promise<PlayerProfile | null> {
  const rows = await db.select().from(playerProfiles).where(eq(playerProfiles.playerId, playerId)).limit(1);
  return rows[0] ?? null;
}

/**
 * Fetches a profile or throws 404.
 * @param playerId - Player id.
 * @returns Profile.
 */
export async function requireProfile(playerId: string): Promise<PlayerProfile> {
  const profile = await getProfile(playerId);
  if (!profile) throw notFound(t('not_found.player', { id: playerId }));
  return profile;
}

/**
 * Whether the profile is a server-managed NPC.
 * @param playerId - Profile id.
 * @returns True when the profile exists and is an NPC.
 */
export async function isNpc(playerId: string): Promise<boolean> {
  const profile = await getProfile(playerId);
  return profile !== null && profile.entityType === 'npc';
}

/**
 * Rejects the call when the target profile is not an NPC (the game server acts only for its NPCs).
 * @param playerId - Profile id.
 * @param message - i18n key of the refusal (`npc.add_only`, `npc.remove_only`).
 */
export async function requireNpc(playerId: string, message: 'npc.add_only' | 'npc.remove_only'): Promise<void> {
  if (!(await isNpc(playerId))) throw new HttpError(400, 'NOT_AN_NPC', t(message));
}

/**
 * Rejects the call when the target profile is an NPC.
 * @param playerId - Profile id.
 */
export async function requireNotNpc(playerId: string): Promise<void> {
  if (await isNpc(playerId)) {
    throw new HttpError(400, 'NPC_NOT_APPLICABLE', 'This action does not apply to NPC profiles');
  }
}

/**
 * What the holder of a verified token is: the game's NPCs have accounts of their own, with the realm role `npc`.
 * @param roles - Realm roles of the token.
 * @returns The entity type of its profile.
 */
export function entityTypeOf(roles: string[]): EntityType {
  return roles.includes('npc') ? 'npc' : 'player';
}

/**
 * Returns the existing profile or creates one from the token identity.
 * On display-name collision a short suffix is appended.
 * @param playerId - Player id.
 * @param username - Preferred display name.
 * @param entityType - `npc` when the caller's verified token has the realm role `npc` (`entityTypeOf`): an NPC
 *   first met as a player becomes one. Never the other way round.
 * @returns Existing or freshly created profile.
 */
export async function ensureProfile(
  playerId: string,
  username: string,
  entityType: EntityType = 'player',
): Promise<PlayerProfile> {
  const existing = await getProfile(playerId);
  if (existing) {
    if (entityType !== 'npc' || existing.entityType === 'npc') return existing;
    const [updated] = await db
      .update(playerProfiles)
      .set({ entityType, updatedAt: new Date() })
      .where(eq(playerProfiles.playerId, playerId))
      .returning();
    return updated;
  }

  for (let attempt = 0; attempt < 5; attempt++) {
    const displayName = attempt === 0 ? username : `${username}#${playerId.slice(0, 4 + attempt)}`;
    try {
      const [created] = await db.insert(playerProfiles).values({ playerId, displayName, entityType }).returning();
      await recordActivity(playerId, entityType === 'npc' ? 'npc_profile_created' : 'profile_created');
      return created;
    } catch (err) {
      if (!isUniqueViolation(err)) throw err;
      // Concurrent creation of the same player wins; name collision retries with a suffix.
      const raced = await getProfile(playerId);
      if (raced) return raced;
    }
  }
  throw conflict(t('conflict.name_alloc', { username }));
}

/**
 * Creates an NPC profile (idempotent). Unlike players, a taken NPC name is an error:
 * a collision must not be silently renamed, since the shared unique `display_name`
 * protects real players from impersonation.
 * @param playerId - NPC id (UUID, assigned by the game server).
 * @param input - NPC profile fields.
 * @returns Existing or freshly created NPC profile.
 */
export async function ensureNpcProfile(playerId: string, input: NpcProfileInput): Promise<PlayerProfile> {
  const existing = await getProfile(playerId);
  if (existing) {
    if (existing.entityType === 'player') throw conflict(t('conflict.id_taken'));
    if (existing.displayName !== input.displayName) {
      throw conflict(t('conflict.npc_name_conflict', { name: input.displayName }));
    }
    const patch: Partial<Omit<NpcProfileInput, 'displayName'>> = {
      ...(input.avatarUrl !== undefined ? { avatarUrl: input.avatarUrl } : {}),
      ...(input.faction !== undefined ? { faction: input.faction } : {}),
      ...(input.biography !== undefined ? { biography: input.biography } : {}),
      ...(input.role !== undefined ? { role: input.role } : {}),
    };
    if (Object.keys(patch).length === 0) return existing;
    const [updated] = await db
      .update(playerProfiles)
      .set({ ...patch, updatedAt: new Date() })
      .where(eq(playerProfiles.playerId, playerId))
      .returning();
    return updated;
  }
  try {
    const [created] = await db
      .insert(playerProfiles)
      .values({ playerId, entityType: 'npc', ...input })
      .returning();
    await recordActivity(playerId, 'npc_profile_created');
    return created;
  } catch (err) {
    if (!isUniqueViolation(err)) throw err;
    const raced = await getProfile(playerId);
    if (raced && raced.entityType === 'npc') return raced;
    throw conflict(t('conflict.name_taken', { name: input.displayName }));
  }
}

/**
 * Applies a player-initiated patch to their profile.
 * @param playerId - Player id.
 * @param patch - Editable fields.
 * @returns Updated profile.
 */
export async function updateProfile(playerId: string, patch: ProfilePatch): Promise<PlayerProfile> {
  await requireProfile(playerId);
  try {
    const [updated] = await db
      .update(playerProfiles)
      .set({ ...patch, updatedAt: new Date() })
      .where(eq(playerProfiles.playerId, playerId))
      .returning();
    await recordActivity(playerId, 'profile_updated', { fields: Object.keys(patch) });
    return updated;
  } catch (err) {
    if (isUniqueViolation(err)) throw conflict(t('conflict.name_taken', { name: patch.displayName ?? '' }));
    throw err;
  }
}

/**
 * Searches profiles by display name (case-insensitive substring).
 * @param search - Substring to match; empty lists the most recent profiles.
 * @param limit - Page size.
 * @param offset - Rows to skip.
 * @param entityType - Optional profile-kind filter (default: all).
 * @returns Page of matching profiles.
 */
export async function searchProfiles(
  search: string,
  limit: number,
  offset: number,
  entityType?: EntityType,
): Promise<Page<PlayerProfile>> {
  const conditions = [];
  if (search) conditions.push(ilike(playerProfiles.displayName, `%${search}%`));
  if (entityType) conditions.push(eq(playerProfiles.entityType, entityType));
  const condition = conditions.length ? and(...conditions) : undefined;
  const [totalRow, rows] = await Promise.all([
    db.select({ total: count() }).from(playerProfiles).where(condition),
    db
      .select()
      .from(playerProfiles)
      .where(condition)
      .orderBy(playerProfiles.displayName, playerProfiles.playerId)
      .limit(limit)
      .offset(offset),
  ]);
  return page(rows, totalRow[0].total, limit, offset);
}

/** Minimal profile identity returned to trusted services (name resolution). */
export interface ProfileIdentity {
  playerId: string;
  displayName: string;
  entityType: EntityType;
}

/**
 * Resolves several profiles at once (id → display name), for trusted services that only
 * store opaque player ids (e.g. the Economy admin dashboard).
 * @param playerIds - Player ids to resolve.
 * @param limit - Page size.
 * @param offset - Rows to skip.
 * @returns Page of the known profiles among the given ids.
 */
export async function getProfilesByIds(playerIds: string[], limit: number, offset: number): Promise<Page<ProfileIdentity>> {
  if (playerIds.length === 0) return page([], 0, limit, offset);
  const condition = inArray(playerProfiles.playerId, playerIds);
  const [totalRow, rows] = await Promise.all([
    db
      .select({ total: count() })
      .from(playerProfiles)
      .where(condition),
    db
      .select({
        playerId: playerProfiles.playerId,
        displayName: playerProfiles.displayName,
        entityType: playerProfiles.entityType,
      })
      .from(playerProfiles)
      .where(condition)
      .orderBy(playerProfiles.displayName, playerProfiles.playerId)
      .limit(limit)
      .offset(offset),
  ]);
  return page(rows, totalRow[0].total, limit, offset);
}

/**
 * Applies game-server reported stats (playtime delta and absolute role).
 * The playtime delta goes through the cache (`playtime:{id}`) and reaches the database
 * on the next flush pass; the returned profile carries the live value.
 * @param playerId - Player id.
 * @param stats - Stats update.
 * @returns Updated profile.
 */
export async function applyStats(playerId: string, stats: StatsUpdate): Promise<PlayerProfile> {
  await requireProfile(playerId);
  if (stats.playtimeSecondsDelta) {
    await addPlaytimeDelta(playerId, stats.playtimeSecondsDelta);
  }
  const [row] = await db
    .update(playerProfiles)
    .set({ role: stats.role, updatedAt: new Date() })
    .where(eq(playerProfiles.playerId, playerId))
    .returning();
  return withLivePlaytime(row);
}
