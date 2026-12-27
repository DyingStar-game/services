/**
 * The laws: written, amended, repealed, and the one that applies to a fact.
 */
import { randomUUID } from 'node:crypto';
import { and, asc, count, desc, eq, gt, isNull, lte, or, sql } from 'drizzle-orm';

import { env } from '../config/env.js';
import { db } from '../db/connection.js';
import { jurisdictions, laws, type Law, type LocalizedText } from '../db/schema/index.js';
import { t } from '../i18n/index.js';
import type { Detection, LawKind, Sanction } from '../kinds.js';
import { HttpError, notFound } from '../lib/httpError.js';
import { page, type Page, type PageParams } from '../lib/pagination.js';

/** What a law says; the rest of its row is its history. */
export interface LawContent {
  authorityId: string;
  placeId: string | null;
  kind: LawKind;
  detections: Detection[];
  graceMinutes: number;
  sanctions: Sanction[];
  title: LocalizedText;
  description: LocalizedText;
  endsAt: Date | null;
}

/** What an amendment may change: neither the power nor the act, which would make it another law. */
export type LawAmendment = Partial<Omit<LawContent, 'authorityId' | 'kind'>> & { startsAt?: Date };

/** When a version starts: now, or later. A law never applies to the past. */
function startOf(asked: Date | undefined, now: Date): Date {
  if (!asked) return now;
  if (asked < now) throw new HttpError(422, 'LAW_STARTS_IN_PAST', t('law.starts_in_past'));
  return asked;
}

function check(content: LawContent, startsAt: Date): void {
  if (content.endsAt && content.endsAt <= startsAt) {
    throw new HttpError(422, 'LAW_ENDS_BEFORE_START', t('law.ends_before_start'));
  }
  const fixed = content.sanctions.reduce((sum, s) => (s.type === 'fine' && s.amount !== 'cost' ? sum + s.amount : sum), 0);
  if (fixed > env.law.maxFine) {
    throw new HttpError(422, 'LAW_FINE_TOO_HIGH', t('law.fine_too_high', { max: env.law.maxFine }));
  }
}

export async function createLaw(content: LawContent, author: string, startsAt?: Date): Promise<Law> {
  const start = startOf(startsAt, new Date());
  check(content, start);
  const [law] = await db
    .insert(laws)
    .values({ ...content, lineId: randomUUID(), startsAt: start, createdBy: author })
    .returning();
  return law;
}

type Tx = Parameters<Parameters<typeof db.transaction>[0]>[0];

/** The current version of a law, locked. An amended, repealed or ended one is history. */
async function lockCurrent(tx: Tx, id: string, now: Date): Promise<Law> {
  const [law] = await tx.select().from(laws).where(eq(laws.id, id)).for('update');
  if (!law) throw notFound(t('not_found.law', { id }));
  if (law.supersededBy || law.repealedBy || (law.endsAt && law.endsAt <= now)) {
    throw new HttpError(409, 'LAW_SUPERSEDED', t('law.superseded', { id }));
  }
  return law;
}

/** Ends `law` at `end`. One that had not started yet never applies: it ends where it starts. */
const endedAt = (law: Law, end: Date): Date => (end < law.startsAt ? law.startsAt : end);

/**
 * Amends a law: its version ends when the new one starts.
 * @param id - Its current version.
 * @param change - What changes; the rest is kept.
 * @param author - Who amends it.
 * @returns The new version.
 */
export async function amendLaw(id: string, change: LawAmendment, author: string): Promise<Law> {
  const { startsAt, ...rules } = change;
  return db.transaction(async (tx) => {
    const now = new Date();
    const old = await lockCurrent(tx, id, now);
    const content: LawContent = {
      authorityId: old.authorityId,
      placeId: old.placeId,
      kind: old.kind,
      detections: old.detections,
      graceMinutes: old.graceMinutes,
      sanctions: old.sanctions,
      title: old.title,
      description: old.description,
      endsAt: old.endsAt,
      ...rules,
    };
    // A law announced for later stays so, unless told otherwise.
    const start = startsAt ? startOf(startsAt, now) : old.startsAt > now ? old.startsAt : now;
    check(content, start);
    const [next] = await tx
      .insert(laws)
      .values({ ...content, lineId: old.lineId, version: old.version + 1, startsAt: start, createdBy: author })
      .returning();
    await tx.update(laws).set({ endsAt: endedAt(old, start), supersededBy: next.id }).where(eq(laws.id, id));
    return next;
  });
}

/** Repeals a law now. What was done before stays punished. */
export async function repealLaw(id: string, author: string): Promise<Law> {
  return db.transaction(async (tx) => {
    const now = new Date();
    const old = await lockCurrent(tx, id, now);
    const [law] = await tx
      .update(laws)
      .set({ endsAt: endedAt(old, now), repealedBy: author })
      .where(eq(laws.id, id))
      .returning();
    return law;
  });
}

/** Every version of every law, the newest first; of one power, or one law, when asked. */
export async function listLaws(filter: { authorityId?: string; lineId?: string }, p: PageParams): Promise<Page<Law>> {
  const where = and(
    filter.authorityId ? eq(laws.authorityId, filter.authorityId) : undefined,
    filter.lineId ? eq(laws.lineId, filter.lineId) : undefined,
  );
  const [[{ total }], items] = await Promise.all([
    db.select({ total: count() }).from(laws).where(where),
    db.select().from(laws).where(where).orderBy(desc(laws.createdAt), desc(laws.id)).limit(p.limit).offset(p.offset),
  ]);
  return page(items, total, p.limit, p.offset);
}

const governs = (authorityId: string, placeId: string) =>
  and(eq(laws.authorityId, authorityId), or(isNull(laws.placeId), eq(laws.placeId, placeId)));

const notEndedAt = (at: Date) => or(isNull(laws.endsAt), gt(laws.endsAt, at));

/** The laws of a place, in force or announced. None where nobody governs. */
export async function lawsOfPlace(placeId: string): Promise<Law[]> {
  const place = await jurisdictionOf(placeId);
  if (!place) return [];
  return db
    .select()
    .from(laws)
    .where(and(governs(place.authorityId, placeId), notEndedAt(new Date()), sql`${laws.endsAt} is distinct from ${laws.startsAt}`))
    .orderBy(asc(laws.startsAt), asc(laws.id));
}

/** The law on `kind` that applied in a place at `at`: the place's own first, then the newest. */
export async function lawFor(authorityId: string, placeId: string, kind: LawKind, at: Date): Promise<Law | null> {
  const [law] = await db
    .select()
    .from(laws)
    .where(and(governs(authorityId, placeId), eq(laws.kind, kind), lte(laws.startsAt, at), notEndedAt(at)))
    .orderBy(sql`${laws.placeId} is null`, desc(laws.startsAt), desc(laws.id))
    .limit(1);
  return law ?? null;
}

export async function jurisdictionOf(placeId: string) {
  const [row] = await db.select().from(jurisdictions).where(eq(jurisdictions.placeId, placeId));
  return row ?? null;
}

export async function setJurisdiction(placeId: string, authorityId: string, name: string) {
  const values = { authorityId, name, updatedAt: new Date() };
  const [row] = await db
    .insert(jurisdictions)
    .values({ placeId, ...values })
    .onConflictDoUpdate({ target: jurisdictions.placeId, set: values })
    .returning();
  return row;
}
