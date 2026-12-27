/**
 * The laws and who governs where: written, amended, repealed, and those that apply in a place.
 */
import { randomUUID } from 'node:crypto';
import { and, asc, count, desc, eq, gt, inArray, isNull, lte, notInArray, or, sql } from 'drizzle-orm';

import type { ActCode, Detection } from '../catalogue.js';
import { env } from '../config/env.js';
import { db } from '../db/connection.js';
import { jurisdictions, laws, type Law, type LocalizedText } from '../db/schema/index.js';
import { t } from '../i18n/index.js';
import { HttpError, notFound } from '../lib/httpError.js';
import { page, type Page, type PageParams } from '../lib/pagination.js';
import { appliesIn, problemsOf, type Condition, type Exemption, type Sanction, type Scope } from '../rules.js';

/** What a law says; the rest of its row is its history. */
export interface LawContent {
  authorityId: string;
  act: ActCode;
  scope: Scope;
  conditions: Condition[];
  exemptions: Exemption[];
  detections: Detection[];
  graceMinutes: number;
  steps: Sanction[][];
  memoryDays: number;
  enforced: boolean;
  title: LocalizedText;
  description: LocalizedText;
  endsAt: Date | null;
}

/** What an amendment may change: neither the power nor the act, which would make it another law. */
export type LawAmendment = Partial<Omit<LawContent, 'authorityId' | 'act'>> & { startsAt?: Date };

/** Who writes: only a lead touches a law that is, or would be, in force. */
export interface Author {
  id: string;
  lead: boolean;
}

function mayTouch(author: Author, law: { enforced: boolean }): void {
  if (law.enforced && !author.lead) throw new HttpError(403, 'LEAD_REQUIRED', t('law.lead_required'));
}

/** When a version starts: now, or later. A law never applies to the past. */
function startOf(asked: Date | undefined, now: Date): Date {
  if (!asked) return now;
  if (asked < now) throw new HttpError(422, 'LAW_STARTS_IN_PAST', t('law.starts_in_past'));
  return asked;
}

/** Refuses rules that do not hold together: a law nobody could break, or that costs too much. */
export function checkRules(content: Pick<LawContent, 'act' | 'conditions' | 'steps' | 'graceMinutes'>): void {
  const problems = problemsOf(content.act, content);
  if (problems.length > 0) throw new HttpError(422, 'LAW_INCOHERENT', problems.join('; '));
  for (const step of content.steps) {
    const fixed = step.reduce((sum, s) => (s.type === 'fine' ? sum + s.amount : sum), 0);
    if (fixed > env.law.maxFine) {
      throw new HttpError(422, 'LAW_FINE_TOO_HIGH', t('law.fine_too_high', { max: env.law.maxFine }));
    }
  }
}

function check(content: LawContent, startsAt: Date): void {
  checkRules(content);
  if (content.endsAt && content.endsAt <= startsAt) {
    throw new HttpError(422, 'LAW_ENDS_BEFORE_START', t('law.ends_before_start'));
  }
}

export async function createLaw(content: LawContent, author: Author, startsAt?: Date): Promise<Law> {
  mayTouch(author, content);
  const start = startOf(startsAt, new Date());
  check(content, start);
  const [law] = await db
    .insert(laws)
    .values({ ...content, lineId: randomUUID(), startsAt: start, createdBy: author.id })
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
 * @returns The new version.
 */
export async function amendLaw(id: string, change: LawAmendment, author: Author): Promise<Law> {
  const { startsAt, ...rules } = change;
  return db.transaction(async (tx) => {
    const now = new Date();
    const old = await lockCurrent(tx, id, now);
    mayTouch(author, old);
    const content: LawContent = {
      authorityId: old.authorityId,
      act: old.act,
      scope: old.scope,
      conditions: old.conditions,
      exemptions: old.exemptions,
      detections: old.detections,
      graceMinutes: old.graceMinutes,
      steps: old.steps,
      memoryDays: old.memoryDays,
      enforced: old.enforced,
      title: old.title,
      description: old.description,
      endsAt: old.endsAt,
      ...rules,
    };
    // A law announced for later stays so, unless told otherwise.
    const start = startsAt ? startOf(startsAt, now) : old.startsAt > now ? old.startsAt : now;
    check(content, start);
    mayTouch(author, content);
    const [next] = await tx
      .insert(laws)
      .values({ ...content, lineId: old.lineId, version: old.version + 1, startsAt: start, createdBy: author.id })
      .returning();
    await tx.update(laws).set({ endsAt: endedAt(old, start), supersededBy: next.id }).where(eq(laws.id, id));
    return next;
  });
}

/** Repeals a law now. What was done before stays punished. */
export async function repealLaw(id: string, author: Author): Promise<Law> {
  return db.transaction(async (tx) => {
    const now = new Date();
    const old = await lockCurrent(tx, id, now);
    mayTouch(author, old);
    const [law] = await tx
      .update(laws)
      .set({ endsAt: endedAt(old, now), repealedBy: author.id })
      .where(eq(laws.id, id))
      .returning();
    return law;
  });
}

/** The laws, the newest first: the last version of each, or every version of one (`lineId`). */
export async function listLaws(filter: { authorityId?: string; lineId?: string }, p: PageParams): Promise<Page<Law>> {
  const where = and(
    filter.authorityId ? eq(laws.authorityId, filter.authorityId) : undefined,
    filter.lineId ? eq(laws.lineId, filter.lineId) : isNull(laws.supersededBy),
  );
  const [[{ total }], items] = await Promise.all([
    db.select({ total: count() }).from(laws).where(where),
    db.select().from(laws).where(where).orderBy(desc(laws.createdAt), desc(laws.id)).limit(p.limit).offset(p.offset),
  ]);
  return page(items, total, p.limit, p.offset);
}

export async function getLaw(id: string): Promise<Law> {
  const [law] = await db.select().from(laws).where(eq(laws.id, id));
  if (!law) throw notFound(t('not_found.law', { id }));
  return law;
}

const notEndedAt = (at: Date) => or(isNull(laws.endsAt), gt(laws.endsAt, at));

/** The laws of a place, in force or announced. None where nobody governs. */
export async function lawsOfPlace(placeId: string): Promise<Law[]> {
  const place = await jurisdictionOf(placeId);
  if (!place) return [];
  const rows = await db
    .select()
    .from(laws)
    .where(
      and(
        eq(laws.authorityId, place.authorityId),
        notEndedAt(new Date()),
        sql`${laws.endsAt} is distinct from ${laws.startsAt}`,
      ),
    )
    .orderBy(asc(laws.startsAt), asc(laws.id));
  return rows.filter((law) => appliesIn(law.scope, placeId));
}

/** The laws of each of these places that are in force at `at`, on one act when asked. */
export async function lawsInForce(placeIds: string[], at: Date, act?: ActCode): Promise<Map<string, Law[]>> {
  const places = await db.select().from(jurisdictions).where(inArray(jurisdictions.placeId, placeIds));
  if (places.length === 0) return new Map();
  const rows = await db
    .select()
    .from(laws)
    .where(
      and(
        inArray(laws.authorityId, [...new Set(places.map((p) => p.authorityId))]),
        act ? eq(laws.act, act) : undefined,
        lte(laws.startsAt, at),
        notEndedAt(at),
      ),
    )
    .orderBy(asc(laws.startsAt), asc(laws.id));
  return new Map(
    places.map((p) => [p.placeId, rows.filter((l) => l.authorityId === p.authorityId && appliesIn(l.scope, p.placeId))]),
  );
}

export async function jurisdictionOf(placeId: string) {
  const [row] = await db.select().from(jurisdictions).where(eq(jurisdictions.placeId, placeId));
  return row ?? null;
}

/** Every governed place, by power then name. */
export function listJurisdictions() {
  return db.select().from(jurisdictions).orderBy(asc(jurisdictions.authorityName), asc(jurisdictions.name));
}

/** Says all the places a power governs: those it no longer names are nobody's. */
export async function setPlaces(authorityId: string, authorityName: string, places: { id: string; name: string }[]): Promise<void> {
  const ids = places.map((p) => p.id);
  await db.transaction(async (tx) => {
    await tx
      .delete(jurisdictions)
      .where(and(eq(jurisdictions.authorityId, authorityId), ids.length > 0 ? notInArray(jurisdictions.placeId, ids) : undefined));
    if (places.length === 0) return;
    await tx
      .insert(jurisdictions)
      .values(places.map((p) => ({ placeId: p.id, name: p.name, authorityId, authorityName })))
      .onConflictDoUpdate({
        target: jurisdictions.placeId,
        set: { name: sql`excluded.name`, authorityId, authorityName, updatedAt: new Date() },
      });
  });
}
