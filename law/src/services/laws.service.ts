/**
 * The laws and who governs where: written, amended, repealed, and those that apply in a place.
 */
import { randomUUID } from 'node:crypto';
import { and, asc, count, desc, eq, gt, inArray, isNull, lte, notInArray, or, sql } from 'drizzle-orm';

import type { ActCode, Detection, Subject } from '../catalogue.js';
import { env } from '../config/env.js';
import { db } from '../db/connection.js';
import { jurisdictions, laws, type Law, type LocalizedText, type Power } from '../db/schema/index.js';
import { t } from '../i18n/index.js';
import { HttpError, notFound } from '../lib/httpError.js';
import { page, type Page, type PageParams } from '../lib/pagination.js';
import { reviewAlone, reviewTogether, type Finding } from '../review.js';
import { appliesIn, poisIn, problemsOf, type Condition, type Exemption, type Sanction, type Scope } from '../rules.js';
import { syncPowers, territory, type Territory } from './powers.service.js';
import { zoneMap, type ZoneMap } from './zones.service.js';

/** What a law says; the rest of its row is its history. */
export interface LawContent {
  authorityId: string;
  act: ActCode;
  subjects: Subject[];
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

/** Refuses rules that do not hold together: a law nobody could break, or everybody would, or that costs too much. */
export function checkRules(content: Pick<LawContent, 'act' | 'conditions' | 'steps' | 'graceMinutes'>): void {
  const problems = problemsOf(content.act, content);
  if (problems.length > 0) throw new HttpError(422, 'LAW_INCOHERENT', problems.join('; '));
  const refused = reviewAlone({ exemptions: [], detections: ['auto'], subjects: ['player'], ...content }).find((f) => f.severity === 'error');
  if (refused) throw new HttpError(422, 'LAW_INCOHERENT', t(refused.code === 'never_met' ? 'law.never_met' : 'law.everybody_guilty'));
  for (const step of content.steps) {
    const fixed = step.reduce((sum, s) => (s.type === 'fine' || s.type === 'reward' ? sum + s.amount : sum), 0);
    if (fixed > env.law.maxFine) {
      throw new HttpError(422, 'LAW_FINE_TOO_HIGH', t('law.fine_too_high', { max: env.law.maxFine }));
    }
  }
}

async function check(content: LawContent, startsAt: Date): Promise<void> {
  checkRules(content);
  if (poisIn(content.conditions).length > 0) {
    const land = await territory();
    const map = await zoneMap(land.places);
    if (reviewZones(content, reached(content, land), land, map).some((f) => f.severity === 'error')) {
      throw new HttpError(422, 'LAW_INCOHERENT', t('law.unknown_zone'));
    }
    // Zones apart, or one within another, may leave nothing to break.
    if (reviewAlone(content, map.geometry(content.conditions)).some((f) => f.code === 'never_met')) {
      throw new HttpError(422, 'LAW_INCOHERENT', t('law.never_met'));
    }
  }
  if (content.endsAt && content.endsAt <= startsAt) {
    throw new HttpError(422, 'LAW_ENDS_BEFORE_START', t('law.ends_before_start'));
  }
}

export async function createLaw(content: LawContent, author: Author, startsAt?: Date): Promise<Law> {
  mayTouch(author, content);
  const start = startOf(startsAt, new Date());
  await check(content, start);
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
      subjects: old.subjects,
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
    await check(content, start);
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

/** Written, and not over at `at`: in force, on trial or announced. */
const standing = (at: Date) => and(notEndedAt(at), sql`${laws.endsAt} is distinct from ${laws.startsAt}`);

/**
 * The laws of a place, in force or announced, of every power over it: the highest first. None where nobody
 * governs.
 */
export async function lawsOfPlace(placeId: string): Promise<{ law: Law; power: Power }[]> {
  const land = await territory();
  const place = land.places.find((p) => p.placeId === placeId);
  if (!place) return [];
  const chain = land.over(place);
  const rows = await db
    .select()
    .from(laws)
    .where(and(inArray(laws.authorityId, chain), standing(new Date())))
    .orderBy(asc(laws.startsAt), asc(laws.id));
  const powersById = new Map(land.powers.map((p) => [p.id, p]));
  return [...chain]
    .reverse()
    .flatMap((id) => rows.filter((l) => l.authorityId === id && appliesIn(l.scope, placeId, chain)))
    .map((law) => ({ law, power: powersById.get(law.authorityId) as Power }));
}

/** The laws of each of these places that are in force at `at`, of every power over it, on one act when asked. */
export async function lawsInForce(placeIds: string[], at: Date, act?: ActCode): Promise<Map<string, Law[]>> {
  const land = await territory();
  const chains = new Map(land.places.filter((p) => placeIds.includes(p.placeId)).map((p) => [p.placeId, land.over(p)]));
  if (chains.size === 0) return new Map();
  const rows = await db
    .select()
    .from(laws)
    .where(
      and(
        inArray(laws.authorityId, [...new Set([...chains.values()].flat())]),
        act ? eq(laws.act, act) : undefined,
        lte(laws.startsAt, at),
        notEndedAt(at),
      ),
    )
    .orderBy(asc(laws.startsAt), asc(laws.id));
  return new Map(
    [...chains].map(([placeId, chain]) => [
      placeId,
      rows.filter((l) => chain.includes(l.authorityId) && appliesIn(l.scope, placeId, chain)),
    ]),
  );
}

export async function jurisdictionOf(placeId: string) {
  const [row] = await db.select().from(jurisdictions).where(eq(jurisdictions.placeId, placeId));
  return row ?? null;
}

// ── Do the laws hold together? ───────────────────────────────────────────────

/** What a review needs of a law, written or not yet. */
export type Reviewable = Pick<
  LawContent,
  'authorityId' | 'act' | 'subjects' | 'scope' | 'conditions' | 'exemptions' | 'detections' | 'graceMinutes' | 'steps' | 'endsAt'
> & { startsAt: Date; lineId?: string };

/** What another law looks like in a finding. */
export type LawFinding = Omit<Finding, 'otherId'> & {
  other?: { id: string; title: LocalizedText; authorityId: string; powerName: string; enforced: boolean };
};

const reached = (law: Pick<Reviewable, 'authorityId' | 'scope'>, land: Territory): Set<string> =>
  new Set(
    land.placesUnder(law.authorityId).filter((p) => appliesIn(law.scope, p.placeId, land.over(p))).map((p) => p.placeId),
  );

/** Where a law reaches: names that are not below its power, or nowhere at all. */
function reviewScope(law: Reviewable, places: Set<string>, land: Territory): LawFinding[] {
  const found: LawFinding[] = [];
  if (law.scope.type !== 'all') {
    const under = new Set(land.placesUnder(law.authorityId).map((p) => p.placeId));
    const unknown = law.scope.ids.filter((id) => !under.has(id) && !land.isUnder(id, law.authorityId));
    if (unknown.length > 0) found.push({ code: 'unknown_place', severity: 'warning', path: 'scope', detail: unknown.join(', ') });
  }
  if (places.size === 0) found.push({ code: 'applies_nowhere', severity: 'warning', path: 'scope' });
  return found;
}

/** The zones a law names: gone, out of its power's reach, or in a place it does not apply in. */
function reviewZones(law: Pick<Reviewable, 'authorityId' | 'conditions'>, places: Set<string>, land: Territory, map: ZoneMap): LawFinding[] {
  const under = new Set(land.placesUnder(law.authorityId).map((p) => p.placeId));
  return poisIn(law.conditions).flatMap((id): LawFinding[] => {
    const zone = map.placed.find((z) => z.id === id && under.has(z.placeId));
    if (!zone) return [{ code: 'unknown_zone', severity: 'error', path: 'conditions', detail: id }];
    return places.has(zone.placeId) ? [] : [{ code: 'zone_elsewhere', severity: 'warning', path: 'conditions', detail: id }];
  });
}

const overlap = (a: Pick<Reviewable, 'startsAt' | 'endsAt'>, b: Pick<Reviewable, 'startsAt' | 'endsAt'>): boolean =>
  (!a.endsAt || a.endsAt > b.startsAt) && (!b.endsAt || b.endsAt > a.startsAt);

function reviewIn(law: Reviewable, others: Law[], land: Territory, map: ZoneMap, reach: Map<string, Set<string>>): LawFinding[] {
  const places = reached(law, land);
  const found: LawFinding[] = [
    ...reviewAlone(law, map.geometry(law.conditions)),
    ...reviewScope(law, places, land),
    ...reviewZones(law, places, land, map),
  ];
  for (const other of others) {
    if (other.act !== law.act || other.lineId === law.lineId || !overlap(law, other)) continue;
    let theirs = reach.get(other.id);
    if (!theirs) reach.set(other.id, (theirs = reached(other, land)));
    if (![...places].some((id) => theirs.has(id))) continue;
    const { id, title, authorityId, enforced } = other;
    const powerName = land.powers.find((p) => p.id === authorityId)?.name ?? '';
    for (const { otherId: _, ...finding } of reviewTogether(law, other, map.geometry(law.conditions, other.conditions))) {
      found.push({ ...finding, other: { id, title, authorityId, powerName, enforced } });
    }
  }
  return found;
}

const standingLaws = () => db.select().from(laws).where(standing(new Date())).orderBy(asc(laws.createdAt), asc(laws.id));

/** What does not hold together in a law, alone and beside the others of every level. */
export async function reviewLaw(law: Reviewable): Promise<LawFinding[]> {
  const problems = problemsOf(law.act, law);
  if (problems.length > 0) throw new HttpError(422, 'LAW_INCOHERENT', problems.join('; '));
  const [others, land] = await Promise.all([standingLaws(), territory()]);
  return reviewIn(law, others, land, await zoneMap(land.places), new Map());
}

/** The same for every law that stands; those with nothing to say are left out. */
export async function reviewAll(): Promise<{ lawId: string; findings: LawFinding[] }[]> {
  const [all, land] = await Promise.all([standingLaws(), territory()]);
  const map = await zoneMap(land.places);
  const reach = new Map<string, Set<string>>();
  return all
    .map((law) => ({ lawId: law.id, findings: reviewIn(law, all, land, map, reach) }))
    .filter((r) => r.findings.length > 0);
}

/** Every governed place, by power then name. */
export async function listJurisdictions() {
  const land = await territory();
  return land.places.map((p) => ({ ...p, over: land.over(p) }));
}

/** A place, and its own power when it has one below the power that says it. */
export interface GovernedPlace {
  id: string;
  name: string;
  localId?: string;
}

/** Says all the places a power governs: those it no longer names are nobody's. */
export async function setPlaces(authorityId: string, authorityName: string, places: GovernedPlace[]): Promise<void> {
  const ids = places.map((p) => p.id);
  await db.transaction(async (tx) => {
    await tx
      .delete(jurisdictions)
      .where(and(eq(jurisdictions.authorityId, authorityId), ids.length > 0 ? notInArray(jurisdictions.placeId, ids) : undefined));
    if (places.length === 0) return;
    await tx
      .insert(jurisdictions)
      .values(places.map((p) => ({ placeId: p.id, name: p.name, localId: p.localId ?? null, authorityId, authorityName })))
      .onConflictDoUpdate({
        target: jurisdictions.placeId,
        set: { name: sql`excluded.name`, localId: sql`excluded.local_id`, authorityId, authorityName, updatedAt: new Date() },
      });
  });
  // A power nobody told us of: its laws, and those above it, must apply now rather than at the next refresh.
  const known = new Set((await territory()).powers.filter((p) => p.level !== 'unknown').map((p) => p.id));
  if ([authorityId, ...places.flatMap((p) => p.localId ?? [])].every((id) => known.has(id))) return;
  await syncPowers().catch((err: unknown) => console.error('[law] powers not read from Social', err));
}
