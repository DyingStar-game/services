/**
 * The authorizations a power gives, and who a law spares.
 */
import { and, asc, count, desc, eq, gt, inArray, isNull, lte, or } from 'drizzle-orm';

import { db } from '../db/connection.js';
import { authorizations, type Authorization, type HolderType, type Law } from '../db/schema/index.js';
import { t } from '../i18n/index.js';
import { notFound } from '../lib/httpError.js';
import { page, type Page, type PageParams } from '../lib/pagination.js';
import type { Exemption } from '../rules.js';
import { KnownPlayer } from './player.service.js';
import { territory } from './powers.service.js';
import { notify } from './social.client.js';

export interface NewAuthorization {
  authorityId: string;
  code: string;
  holderType: HolderType;
  holderId: string | null;
  holderName: string | null;
  note: string;
  startsAt?: Date;
  endsAt: Date | null;
}

export async function grantAuthorization(authorization: NewAuthorization, author: string): Promise<Authorization> {
  const [row] = await db
    .insert(authorizations)
    .values({ ...authorization, startsAt: authorization.startsAt ?? new Date(), createdBy: author })
    .returning();
  await tell(row, 'law.authorization');
  return row;
}

/** Tells its holder, when it is one person: a category is not written to. */
async function tell(given: Authorization, type: 'law.authorization' | 'law.authorization_ended'): Promise<void> {
  if (given.holderType !== 'player' || !given.holderId) return;
  const power = (await territory()).powers.find((p) => p.id === given.authorityId)?.name ?? '';
  await notify(given.holderId, type, { code: given.code, power, endsAt: given.endsAt });
}

/** Ends an authorization now. */
export async function revokeAuthorization(id: string, author: string): Promise<Authorization> {
  const [row] = await db
    .update(authorizations)
    .set({ endsAt: new Date(), revokedBy: author })
    .where(and(eq(authorizations.id, id), isNull(authorizations.revokedBy)))
    .returning();
  if (!row) throw notFound(t('not_found.authorization', { id }));
  await tell(row, 'law.authorization_ended');
  return row;
}

const valid = (at: Date) => and(lte(authorizations.startsAt, at), or(isNull(authorizations.endsAt), gt(authorizations.endsAt, at)));

export async function listAuthorizations(
  filter: { authorityId?: string; code?: string; holderIds?: string[]; current?: boolean },
  p: PageParams,
): Promise<Page<Authorization>> {
  const where = and(
    filter.authorityId ? eq(authorizations.authorityId, filter.authorityId) : undefined,
    filter.code ? eq(authorizations.code, filter.code) : undefined,
    filter.holderIds ? inArray(authorizations.holderId, filter.holderIds) : undefined,
    filter.current ? valid(new Date()) : undefined,
  );
  const [[{ total }], items] = await Promise.all([
    db.select({ total: count() }).from(authorizations).where(where),
    db.select().from(authorizations).where(where).orderBy(desc(authorizations.createdAt), desc(authorizations.id)).limit(p.limit).offset(p.offset),
  ]);
  return page(items, total, p.limit, p.offset);
}

/** Whether an authorisation is worth something to somebody: theirs, or that of a category they are in. */
async function covers(given: Authorization, player: KnownPlayer): Promise<boolean> {
  const { holderType, holderId, holderName, authorityId } = given;
  switch (holderType) {
    case 'player':
      return holderId === player.id;
    case 'corporation':
      return holderId !== null && (await player.corporations()).includes(holderId);
    case 'power':
      return holderId !== null && player.belongsTo(holderId);
    case 'office':
      return holderName !== null && player.holds(holderName, authorityId);
    case 'npcs':
      return player.npc();
  }
}

/** Every authorisation somebody has now, in person or by a category. */
export async function authorizationsOf(playerId: string): Promise<Authorization[]> {
  const player = new KnownPlayer(playerId);
  const current = await db.select().from(authorizations).where(valid(new Date())).orderBy(asc(authorizations.code), asc(authorizations.id));
  const out: Authorization[] = [];
  for (const given of current) if (await covers(given, player)) out.push(given);
  return out;
}

async function meetsExemption(e: Exemption, law: Law, player: KnownPlayer, at: Date): Promise<boolean> {
  switch (e.type) {
    case 'player':
      return e.id === player.id;
    case 'corporation':
      return (await player.corporations()).includes(e.id);
    case 'member':
      return player.belongsTo(law.authorityId);
    case 'standing':
      return ((await player.standing())[e.domain] ?? 0) >= e.min;
    case 'authorization': {
      const given = await db
        .select()
        .from(authorizations)
        .where(and(eq(authorizations.authorityId, law.authorityId), eq(authorizations.code, e.code), valid(at)));
      // In person first: it is known without asking anybody.
      given.sort((a, b) => Number(b.holderType === 'player') - Number(a.holderType === 'player'));
      for (const one of given) if (await covers(one, player)) return true;
      return false;
    }
  }
}

/** Whether `law` spares a player. The answers of Social are asked for only when needed. */
export async function isSpared(law: Law, player: KnownPlayer, at: Date): Promise<boolean> {
  for (const exemption of law.exemptions) if (await meetsExemption(exemption, law, player, at)) return true;
  return false;
}
