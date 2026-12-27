/**
 * The permits a power gives, and who a law spares.
 */
import { and, count, desc, eq, gt, inArray, isNull, lte, or } from 'drizzle-orm';

import { db } from '../db/connection.js';
import { permits, type Law, type Permit } from '../db/schema/index.js';
import { t } from '../i18n/index.js';
import { notFound } from '../lib/httpError.js';
import { page, type Page, type PageParams } from '../lib/pagination.js';
import type { Exemption } from '../rules.js';
import { corporationsOf, isMemberOf, standingOf } from './social.client.js';

export interface NewPermit {
  authorityId: string;
  code: string;
  holderType: 'player' | 'corporation';
  holderId: string;
  note: string;
  startsAt?: Date;
  endsAt: Date | null;
}

export async function grantPermit(permit: NewPermit, author: string): Promise<Permit> {
  const [row] = await db
    .insert(permits)
    .values({ ...permit, startsAt: permit.startsAt ?? new Date(), createdBy: author })
    .returning();
  return row;
}

/** Ends a permit now. */
export async function revokePermit(id: string, author: string): Promise<Permit> {
  const [row] = await db
    .update(permits)
    .set({ endsAt: new Date(), revokedBy: author })
    .where(and(eq(permits.id, id), isNull(permits.revokedBy)))
    .returning();
  if (!row) throw notFound(t('not_found.permit', { id }));
  return row;
}

const valid = (at: Date) => and(lte(permits.startsAt, at), or(isNull(permits.endsAt), gt(permits.endsAt, at)));

export async function listPermits(
  filter: { authorityId?: string; code?: string; holderIds?: string[]; current?: boolean },
  p: PageParams,
): Promise<Page<Permit>> {
  const where = and(
    filter.authorityId ? eq(permits.authorityId, filter.authorityId) : undefined,
    filter.code ? eq(permits.code, filter.code) : undefined,
    filter.holderIds ? inArray(permits.holderId, filter.holderIds) : undefined,
    filter.current ? valid(new Date()) : undefined,
  );
  const [[{ total }], items] = await Promise.all([
    db.select({ total: count() }).from(permits).where(where),
    db.select().from(permits).where(where).orderBy(desc(permits.createdAt), desc(permits.id)).limit(p.limit).offset(p.offset),
  ]);
  return page(items, total, p.limit, p.offset);
}

async function meetsExemption(e: Exemption, law: Law, playerId: string, at: Date): Promise<boolean> {
  switch (e.type) {
    case 'player':
      return e.id === playerId;
    case 'corporation':
      return (await corporationsOf(playerId)).includes(e.id);
    case 'member':
      return isMemberOf(playerId, law.authorityId);
    case 'standing':
      return ((await standingOf(playerId))[e.domain] ?? 0) >= e.min;
    case 'permit': {
      const held = await db
        .select({ holderId: permits.holderId, holderType: permits.holderType })
        .from(permits)
        .where(and(eq(permits.authorityId, law.authorityId), eq(permits.code, e.code), valid(at)));
      if (held.some((p) => p.holderId === playerId)) return true;
      const corporations = held.filter((p) => p.holderType === 'corporation').map((p) => p.holderId);
      if (corporations.length === 0) return false;
      const own = await corporationsOf(playerId);
      return corporations.some((c) => own.includes(c));
    }
  }
}

/** Whether `law` spares a player. The answers of Social are asked for only when needed. */
export async function isSpared(law: Law, playerId: string, at: Date): Promise<boolean> {
  for (const exemption of law.exemptions) if (await meetsExemption(exemption, law, playerId, at)) return true;
  return false;
}
