/**
 * The offences: noted, put right in time, or settled (the fine, then the standing).
 */
import { and, asc, count, desc, eq, gt, inArray, isNull, lt, lte, or } from 'drizzle-orm';

import { env } from '../config/env.js';
import { db } from '../db/connection.js';
import { jurisdictions, laws, offences, type Offence, type OffenceStatus } from '../db/schema/index.js';
import { fineOf, standingForUnpaid, standingLosses, type Detection, type LawKind } from '../kinds.js';
import { page, type Page, type PageParams } from '../lib/pagination.js';
import { creditTreasury, debitPlayer, isInsufficientFunds, playerBalance } from './economy.client.js';
import { jurisdictionOf, lawFor } from './laws.service.js';
import { loseStanding, notify } from './social.client.js';

const CURRENCY = 'credits';
/** How long (ms) a settlement holds an offence before another may try again. */
const CLAIM_MS = 120_000;
/** How many offences one sweep settles. */
const SWEEP_SIZE = 50;

/** A fact the game saw. */
export interface Fact {
  key: string;
  kind: LawKind;
  placeId: string;
  playerId: string;
  detection: Detection;
  occurredAt: Date;
  objectId?: string;
  cost?: number;
  details?: Record<string, unknown>;
}

/** Why a fact is no offence. */
export type NoOffence = 'no_jurisdiction' | 'no_law' | 'tolerated';

/**
 * Notes a fact: an offence when a law of the place forbade it then, and lets this witness note it.
 * The same key again answers the offence already noted.
 */
export async function report(fact: Fact): Promise<{ offence: Offence | null; reason?: NoOffence }> {
  const known = await byKey(fact.key);
  if (known) return { offence: known };

  const place = await jurisdictionOf(fact.placeId);
  if (!place) return { offence: null, reason: 'no_jurisdiction' };
  // A clock ahead of ours must not reach into a law that has not started.
  const now = new Date();
  const occurredAt = fact.occurredAt > now ? now : fact.occurredAt;
  const law = await lawFor(place.authorityId, fact.placeId, fact.kind, occurredAt);
  if (!law) return { offence: null, reason: 'no_law' };
  if (!law.detections.includes(fact.detection)) return { offence: null, reason: 'tolerated' };

  // The grace runs from now: a report that comes late must not eat the time the player was promised.
  const dueAt = new Date(now.getTime() + law.graceMinutes * 60_000);
  const [offence] = await db
    .insert(offences)
    .values({
      key: fact.key,
      lawId: law.id,
      authorityId: law.authorityId,
      placeId: fact.placeId,
      kind: fact.kind,
      playerId: fact.playerId,
      detection: fact.detection,
      objectId: fact.objectId ?? null,
      sanctions: law.sanctions,
      cost: fact.cost ?? 0,
      details: fact.details ?? {},
      occurredAt,
      dueAt,
    })
    .onConflictDoNothing({ target: offences.key })
    .returning();
  if (!offence) return { offence: await byKey(fact.key) };

  if (law.graceMinutes > 0) {
    await notify(fact.playerId, 'law.warning', {
      kind: law.kind,
      title: law.title,
      place: place.name,
      minutes: law.graceMinutes,
      fine: fineOf(law.sanctions, offence.cost, env.law.maxFine),
      currency: CURRENCY,
    });
  }
  return { offence };
}

async function byKey(key: string): Promise<Offence | null> {
  const [row] = await db.select().from(offences).where(eq(offences.key, key));
  return row ?? null;
}

/**
 * An object no longer offends (a vehicle left): its offences still in their grace are dropped.
 * @returns How many.
 */
export async function cleared(kind: LawKind, objectId: string): Promise<number> {
  const now = new Date();
  const rows = await db
    .update(offences)
    .set({ status: 'dropped', closedAt: now })
    .where(
      and(eq(offences.kind, kind), eq(offences.objectId, objectId), eq(offences.status, 'open'), gt(offences.dueAt, now)),
    )
    .returning({ id: offences.id });
  return rows.length;
}

/** Takes the offences that are due, so that no other sweep settles them meanwhile. */
async function claimDue(): Promise<Offence[]> {
  const now = new Date();
  const free = or(isNull(offences.claimedUntil), lt(offences.claimedUntil, now));
  return db.transaction(async (tx) => {
    const due = await tx
      .select({ id: offences.id })
      .from(offences)
      .where(and(eq(offences.status, 'open'), lte(offences.dueAt, now), free))
      .orderBy(asc(offences.dueAt))
      .limit(SWEEP_SIZE)
      .for('update', { skipLocked: true });
    if (due.length === 0) return [];
    return tx
      .update(offences)
      .set({ claimedUntil: new Date(now.getTime() + CLAIM_MS) })
      .where(inArray(offences.id, due.map((d) => d.id)))
      .returning();
  });
}

async function plan(id: string, amount: number): Promise<number> {
  await db.update(offences).set({ finePlanned: amount }).where(eq(offences.id, id));
  return amount;
}

/**
 * Debits what the player can pay of `owed`, and gives it to the power.
 * @returns What was debited.
 */
async function collect(offence: Offence, owed: number, reference: string): Promise<number> {
  let planned = offence.finePlanned ?? (await plan(offence.id, owed));
  const debit = () =>
    debitPlayer(offence.playerId, { amount: planned, currency: CURRENCY, key: `law-fine:${offence.id}:debit`, reference });
  if (planned > 0) {
    try {
      await debit();
    } catch (err) {
      if (!isInsufficientFunds(err)) throw err;
      // Nothing moved under the key: ask for what they hold, never more than before.
      planned = await plan(offence.id, Math.min(planned, Math.max(await playerBalance(offence.playerId, CURRENCY), 0)));
      if (planned > 0) await debit();
    }
  }
  if (planned > 0) {
    await creditTreasury(offence.authorityId, {
      amount: planned,
      currency: CURRENCY,
      key: `law-fine:${offence.id}:credit`,
      reference,
    });
  }
  return planned;
}

async function settle(offence: Offence): Promise<void> {
  const [law] = await db.select({ title: laws.title }).from(laws).where(eq(laws.id, offence.lawId));
  const [place] = await db
    .select({ name: jurisdictions.name })
    .from(jurisdictions)
    .where(eq(jurisdictions.placeId, offence.placeId));

  const owed = fineOf(offence.sanctions, offence.cost, env.law.maxFine);
  const debited = await collect(offence, owed, `Fine: ${law.title.en}`.slice(0, 128));
  const unpaid = owed - debited;
  const losses = standingLosses(
    offence.sanctions,
    standingForUnpaid(unpaid, env.law.creditsPerStandingPoint, env.law.maxStandingPerFine),
  );
  const standing = [...losses.values()].reduce((sum, points) => sum + points, 0);

  // Closed before the standing is taken: Social has no key to refuse a second loss, so a crash here
  // forgives the points rather than taking them twice.
  const closed = await db
    .update(offences)
    .set({ status: 'settled', fineDebited: debited, standingLost: standing, closedAt: new Date() })
    .where(and(eq(offences.id, offence.id), eq(offences.status, 'open')))
    .returning({ id: offences.id });
  if (closed.length === 0) return;

  for (const [domain, points] of losses) {
    try {
      await loseStanding(offence.playerId, domain, points);
    } catch (err) {
      console.error(`[law] offence ${offence.id}: ${points} points of ${domain} not taken`, err);
    }
  }
  await notify(offence.playerId, 'law.fine', {
    kind: offence.kind,
    title: law.title,
    place: place?.name ?? '',
    amount: debited,
    unpaid,
    standing,
    currency: CURRENCY,
  });
}

/**
 * Settles the offences that are due. One that fails stays open and is tried again later.
 * @returns How many were settled and how many failed.
 */
export async function settleDue(): Promise<{ settled: number; failed: number }> {
  const result = { settled: 0, failed: 0 };
  for (const offence of await claimDue()) {
    try {
      await settle(offence);
      result.settled += 1;
    } catch (err) {
      result.failed += 1;
      console.error(`[law] offence ${offence.id} not settled, tried again later`, err);
    }
  }
  return result;
}

/** Offences, the newest first. */
export async function listOffences(
  filter: { playerId?: string; authorityId?: string; status?: OffenceStatus },
  p: PageParams,
): Promise<Page<Offence & { lawTitle: { en: string; fr: string } }>> {
  const where = and(
    filter.playerId ? eq(offences.playerId, filter.playerId) : undefined,
    filter.authorityId ? eq(offences.authorityId, filter.authorityId) : undefined,
    filter.status ? eq(offences.status, filter.status) : undefined,
  );
  const [[{ total }], rows] = await Promise.all([
    db.select({ total: count() }).from(offences).where(where),
    db
      .select({ offence: offences, lawTitle: laws.title })
      .from(offences)
      .innerJoin(laws, eq(laws.id, offences.lawId))
      .where(where)
      .orderBy(desc(offences.occurredAt), desc(offences.id))
      .limit(p.limit)
      .offset(p.offset),
  ]);
  return page(rows.map((r) => ({ ...r.offence, lawTitle: r.lawTitle })), total, p.limit, p.offset);
}
