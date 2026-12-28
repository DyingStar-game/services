/**
 * The offences: noted, put right in time, settled (the fine, then the standing), or pardoned.
 */
import { and, asc, count, countDistinct, desc, eq, gt, inArray, isNull, lt, lte, ne, notInArray, or, sql, sum } from 'drizzle-orm';

import { GOOD_ACTS, isGood, SUBJECTS, type ActCode, type Detection } from '../catalogue.js';
import { env } from '../config/env.js';
import { db } from '../db/connection.js';
import { laws, offences, type Law, type LocalizedText, type Offence, type OffenceStatus } from '../db/schema/index.js';
import { t } from '../i18n/index.js';
import { HttpError, notFound } from '../lib/httpError.js';
import { page, type Page, type PageParams } from '../lib/pagination.js';
import {
  conditionsForGame,
  fineOf,
  meets,
  playerAttributesOf,
  praiseOf,
  rewardOf,
  standingForUnpaid,
  standingLosses,
  stepOf,
  type Measures,
} from '../rules.js';
import { CURRENCY, creditPlayer, creditTreasury, debitPlayer, debitTreasury, isInsufficientFunds, playerBalance } from './economy.client.js';
import { jurisdictionOf, lawsInForce } from './laws.service.js';
import { inLanguage } from '../lib/localized.js';
import { isSpared } from './authorizations.service.js';
import { KnownPlayer } from './player.service.js';
import { moveStanding, notify } from './social.client.js';

/** How long (ms) a settlement holds an offence before another may try again. */
const CLAIM_MS = 120_000;
/** How many offences one sweep settles. */
const SWEEP_SIZE = 50;
const DAY_MS = 86_400_000;
/** The game waits up to a minute to be sure that what lasted is over: a grace is settled once it had the time to say so. */
const LAST_WORD_MS = 90_000;

/** A fact the game saw. */
export interface Fact {
  key: string;
  act: ActCode;
  placeId: string;
  playerId: string;
  detection: Detection;
  occurredAt: Date;
  objectId?: string;
  measures: Measures;
  /** The law it is reported for; without it, every law on the act is looked at. */
  lineId?: string;
}

/** Why a law does not punish a fact. */
export type Spared = 'subject' | 'conditions' | 'tolerated' | 'exempt';

export interface Judgement {
  offences: Offence[];
  /** The laws on this act that let it go, and why. Empty as well where there is no law, or no power. */
  spared: { lawId: string; reason: Spared }[];
}

/** Judges a fact under each law in force where and when it happened. The same key again changes nothing. */
export async function report(fact: Fact): Promise<Judgement> {
  // A clock ahead of ours must not reach into a law that has not started.
  const now = new Date();
  const occurredAt = fact.occurredAt > now ? now : fact.occurredAt;
  const result: Judgement = { offences: [], spared: [] };
  const place = await jurisdictionOf(fact.placeId);
  if (!place) return result;
  const inForce = (await lawsInForce([fact.placeId], occurredAt, fact.act)).get(fact.placeId) ?? [];
  const player = new KnownPlayer(fact.playerId);
  for (const law of inForce) {
    if (fact.lineId && law.lineId !== fact.lineId) continue;
    const judged = await complete(law, fact, player, occurredAt);
    const reason = await sparedBy(law, judged, player, occurredAt);
    if (reason) result.spared.push({ lawId: law.id, reason });
    else result.offences.push(await note(law, judged, place.name, occurredAt, now));
  }
  return result;
}

/** The fact with what `law` looks at of the player; as it is when what was seen already clears them. */
async function complete(law: Law, fact: Fact, player: KnownPlayer, at: Date): Promise<Fact> {
  if (!conditionsForGame(law.conditions).every((c) => meets(c, fact.measures))) return fact;
  const names = playerAttributesOf(law.conditions, law.steps);
  if (names.length === 0) return fact;
  return { ...fact, measures: { ...fact.measures, ...(await player.measures(names, law.authorityId, at, fact.key)) } };
}

async function sparedBy(law: Law, fact: Fact, player: KnownPlayer, at: Date): Promise<Spared | null> {
  if (!law.conditions.every((c) => meets(c, fact.measures))) return 'conditions';
  if (law.subjects.length < SUBJECTS.length && !law.subjects.includes((await player.npc()) ? 'npc' : 'player')) return 'subject';
  if (!law.detections.includes(fact.detection)) return 'tolerated';
  return (await isSpared(law, player, at)) ? 'exempt' : null;
}

/** How many times this player already broke this law, as far back as it remembers. */
async function priorsOf(law: Law, fact: Fact, at: Date): Promise<number> {
  const [{ n }] = await db
    .select({ n: count() })
    .from(offences)
    .where(
      and(
        eq(offences.lineId, law.lineId),
        eq(offences.playerId, fact.playerId),
        eq(offences.enforced, law.enforced),
        ne(offences.key, fact.key),
        notInArray(offences.status, ['dropped', 'pardoned']),
        gt(offences.occurredAt, new Date(at.getTime() - law.memoryDays * DAY_MS)),
      ),
    );
  return n;
}

async function note(law: Law, fact: Fact, placeName: string, occurredAt: Date, now: Date): Promise<Offence> {
  const repeat = 1 + (await priorsOf(law, fact, occurredAt));
  const sanctions = stepOf(law.steps, repeat);
  const [offence] = await db
    .insert(offences)
    .values({
      key: fact.key,
      lawId: law.id,
      lineId: law.lineId,
      authorityId: law.authorityId,
      placeId: fact.placeId,
      placeName,
      act: law.act,
      playerId: fact.playerId,
      detection: fact.detection,
      objectId: fact.objectId ?? null,
      measures: fact.measures,
      repeat,
      enforced: law.enforced,
      sanctions,
      fineDue: fineOf(sanctions, fact.measures, env.law.maxFine),
      rewardDue: rewardOf(sanctions, fact.measures, env.law.maxFine),
      occurredAt,
      // From now: a report that comes late must not eat the time the player was promised.
      dueAt: new Date(now.getTime() + law.graceMinutes * 60_000),
    })
    .onConflictDoNothing({ target: [offences.key, offences.lineId] })
    .returning();
  if (!offence) {
    const [known] = await db
      .select()
      .from(offences)
      .where(and(eq(offences.key, fact.key), eq(offences.lineId, law.lineId)));
    return known;
  }
  if (law.graceMinutes > 0 && law.enforced) {
    await notify(fact.playerId, 'law.warning', {
      act: law.act,
      title: law.title,
      place: placeName,
      minutes: law.graceMinutes,
      fine: offence.fineDue,
      currency: CURRENCY,
    });
  }
  return offence;
}

/**
 * What lasted is over (a vehicle left, a driver slowed down): the offences still in their grace are dropped.
 * @param endedAt When it was over, if the game only says so later.
 * @returns How many.
 */
export async function cleared(act: ActCode, objectId: string, lineId?: string, endedAt?: Date): Promise<number> {
  const now = new Date();
  const ended = endedAt && endedAt < now ? endedAt : now;
  const rows = await db
    .update(offences)
    .set({ status: 'dropped', closedAt: now })
    .where(
      and(
        eq(offences.act, act),
        eq(offences.objectId, objectId),
        lineId ? eq(offences.lineId, lineId) : undefined,
        eq(offences.status, 'open'),
        gt(offences.dueAt, ended),
        isNull(offences.finePlanned),
        unclaimed(now),
      ),
    )
    .returning({ id: offences.id });
  return rows.length;
}

/** The offences of these places that can still be put right: a game server that starts, or takes a place over, minds them. */
export async function underWay(placeIds: string[]) {
  return db
    .select({
      act: offences.act,
      placeId: offences.placeId,
      playerId: offences.playerId,
      objectId: offences.objectId,
      lineId: offences.lineId,
    })
    .from(offences)
    .where(and(inArray(offences.placeId, placeIds), eq(offences.status, 'open'), gt(offences.dueAt, new Date())));
}

const unclaimed = (now: Date) => or(isNull(offences.claimedUntil), lt(offences.claimedUntil, now));

/** Takes the offences that are due, so that no other sweep settles them meanwhile. */
async function claimDue(): Promise<Offence[]> {
  const now = new Date();
  const told = new Date(now.getTime() - LAST_WORD_MS);
  // Without a grace, it is due when it is noted: nothing can be put right, nothing is waited for.
  const due = or(lte(offences.dueAt, told), and(lte(offences.dueAt, now), lte(offences.dueAt, sql`${offences.createdAt} + interval '30 seconds'`)));
  return db.transaction(async (tx) => {
    const taken = await tx
      .select({ id: offences.id })
      .from(offences)
      .where(and(eq(offences.status, 'open'), due, unclaimed(now)))
      .orderBy(asc(offences.dueAt))
      .limit(SWEEP_SIZE)
      .for('update', { skipLocked: true });
    if (taken.length === 0) return [];
    return tx
      .update(offences)
      .set({ claimedUntil: new Date(now.getTime() + CLAIM_MS) })
      .where(inArray(offences.id, taken.map((d) => d.id)))
      .returning();
  });
}

async function plan(id: string, amount: number): Promise<number> {
  await db.update(offences).set({ finePlanned: amount }).where(eq(offences.id, id));
  return amount;
}

/**
 * Debits what the player can pay of the fine, and gives it to the power.
 * @returns What was debited.
 */
async function collect(offence: Offence, reference: string): Promise<number> {
  const movement = (leg: string, amount: number) => ({ amount, currency: CURRENCY, key: `law-fine:${offence.id}:${leg}`, reference });
  let planned = offence.finePlanned ?? (await plan(offence.id, offence.fineDue));
  if (planned > 0) {
    try {
      await debitPlayer(offence.playerId, movement('debit', planned));
    } catch (err) {
      if (!isInsufficientFunds(err)) throw err;
      // Nothing moved under the key: ask for what they hold, never more than before.
      planned = await plan(offence.id, Math.min(planned, Math.max(await playerBalance(offence.playerId, CURRENCY), 0)));
      if (planned > 0) await debitPlayer(offence.playerId, movement('debit', planned));
    }
  }
  if (planned > 0) await creditTreasury(offence.authorityId, movement('credit', planned));
  return planned;
}

/**
 * Pays what a good act is worth, from the power's treasury.
 * @returns What was paid: nothing when the treasury cannot.
 */
async function reward(offence: Offence, reference: string): Promise<number> {
  if (offence.rewardDue === 0) return 0;
  const movement = (leg: string) => ({ amount: offence.rewardDue, currency: CURRENCY, key: `law-reward:${offence.id}:${leg}`, reference });
  try {
    await debitTreasury(offence.authorityId, movement('debit'));
  } catch (err) {
    if (isInsufficientFunds(err)) return 0;
    throw err;
  }
  await creditPlayer(offence.playerId, movement('credit'));
  return offence.rewardDue;
}

async function settleGood(offence: Offence, title: LocalizedText): Promise<void> {
  const paid = await reward(offence, `Reward: ${inLanguage(title, 'en')}`.slice(0, 128));
  const won = praiseOf(offence.sanctions);
  if (!(await close(offence, { status: 'settled', rewardPaid: paid }))) return;
  await applyStanding(offence, won, 1);
  await notify(offence.playerId, 'law.reward', { act: offence.act, title, place: offence.placeName, amount: paid, standing: total(won), currency: CURRENCY });
}

/** Closes an open offence. Only the call that closes it goes on to what must happen once. */
async function close(offence: Offence, values: Partial<Offence>): Promise<boolean> {
  const rows = await db
    .update(offences)
    .set({ ...values, closedAt: new Date() })
    .where(and(eq(offences.id, offence.id), eq(offences.status, 'open')))
    .returning({ id: offences.id });
  return rows.length > 0;
}

/** Moves the standing of each domain by `sign` times its points; what fails is only logged. */
async function applyStanding(offence: Offence, points: Record<string, number>, sign: 1 | -1): Promise<void> {
  for (const [domain, n] of Object.entries(points)) {
    try {
      await moveStanding(offence.playerId, domain, sign * n);
    } catch (err) {
      console.error(`[law] offence ${offence.id}: ${sign * n} points of ${domain} not applied`, err);
    }
  }
}

const total = (points: Record<string, number>): number => Object.values(points).reduce((a, b) => a + b, 0);

async function settle(offence: Offence): Promise<void> {
  if (!offence.enforced) {
    await close(offence, { status: 'observed' });
    return;
  }
  const { title } = await lawTitle(offence.lawId);
  if (isGood(offence.act)) return settleGood(offence, title);
  const debited = await collect(offence, `Fine: ${inLanguage(title, 'en')}`.slice(0, 128));
  const unpaid = offence.fineDue - debited;
  const lost = standingLosses(
    offence.sanctions,
    standingForUnpaid(unpaid, env.law.creditsPerStandingPoint, env.law.maxStandingPerFine),
  );
  // Closed before the standing is taken: Social has no key to refuse a second loss, so a crash here
  // forgives the points rather than taking them twice.
  if (!(await close(offence, { status: 'settled', fineDebited: debited, standingLost: lost }))) return;
  await applyStanding(offence, lost, -1);
  const nothingTaken = offence.fineDue === 0 && total(lost) === 0;
  await notify(offence.playerId, nothingTaken ? 'law.reminder' : 'law.fine', {
    act: offence.act,
    title,
    place: offence.placeName,
    amount: debited,
    unpaid,
    standing: total(lost),
    repeat: offence.repeat,
    currency: CURRENCY,
  });
}

async function lawTitle(lawId: string): Promise<{ title: LocalizedText }> {
  const [law] = await db.select({ title: laws.title }).from(laws).where(eq(laws.id, lawId));
  return law;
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

/** Forgives an offence: what was taken is given back, and it no longer counts as a first one. */
export async function pardon(id: string, author: string): Promise<Offence> {
  const [offence] = await db.select().from(offences).where(eq(offences.id, id));
  if (!offence) throw notFound(t('not_found.offence', { id }));
  if (isGood(offence.act)) throw new HttpError(409, 'OFFENCE_NOT_PARDONABLE', t('offence.not_pardonable', { id }));
  const now = new Date();
  const refund = offence.status === 'settled' ? (offence.fineDebited ?? 0) : 0;
  if (refund > 0) {
    const movement = (leg: string) => ({ amount: refund, currency: CURRENCY, key: `law-pardon:${id}:${leg}`, reference: 'Fine paid back' });
    try {
      await debitTreasury(offence.authorityId, movement('debit'));
    } catch (err) {
      if (isInsufficientFunds(err)) throw new HttpError(409, 'TREASURY_SHORT', t('offence.treasury_short'));
      throw err;
    }
    await creditPlayer(offence.playerId, movement('credit'));
  }
  // A fine begun may have been taken already: its settlement ends first, then there is something to give back.
  const pardonable = or(eq(offences.status, 'settled'), and(eq(offences.status, 'open'), isNull(offences.finePlanned), unclaimed(now)));
  const [row] = await db
    .update(offences)
    .set({ status: 'pardoned', pardonedBy: author, closedAt: now })
    // As it was read: one settled meanwhile still has its fine to give back.
    .where(and(eq(offences.id, id), eq(offences.status, offence.status), pardonable))
    .returning();
  if (!row) throw new HttpError(409, 'OFFENCE_NOT_PARDONABLE', t('offence.not_pardonable', { id }));
  if (offence.status === 'settled') await applyStanding(offence, offence.standingLost ?? {}, 1);
  const { title } = await lawTitle(offence.lawId);
  await notify(offence.playerId, 'law.pardon', { act: offence.act, title, place: offence.placeName, amount: refund, currency: CURRENCY });
  return row;
}

export interface OffenceFilter {
  playerId?: string;
  authorityId?: string;
  lineId?: string;
  placeId?: string;
  status?: OffenceStatus;
  /** Only those of laws in force for real, not on trial. */
  enforced?: boolean;
  /** Without the good acts. */
  onlyBad?: boolean;
}

/** Offences, the newest first, each with the title of its law. */
export async function listOffences(f: OffenceFilter, p: PageParams): Promise<Page<Offence & { lawTitle: LocalizedText }>> {
  const where = and(
    f.playerId ? eq(offences.playerId, f.playerId) : undefined,
    f.authorityId ? eq(offences.authorityId, f.authorityId) : undefined,
    f.lineId ? eq(offences.lineId, f.lineId) : undefined,
    f.placeId ? eq(offences.placeId, f.placeId) : undefined,
    f.status ? eq(offences.status, f.status) : undefined,
    f.enforced === undefined ? undefined : eq(offences.enforced, f.enforced),
    f.onlyBad ? notInArray(offences.act, GOOD_ACTS) : undefined,
  );
  const [[{ n }], rows] = await Promise.all([
    db.select({ n: count() }).from(offences).where(where),
    db
      .select({ offence: offences, lawTitle: laws.title })
      .from(offences)
      .innerJoin(laws, eq(laws.id, offences.lawId))
      .where(where)
      .orderBy(desc(offences.occurredAt), desc(offences.id))
      .limit(p.limit)
      .offset(p.offset),
  ]);
  return page(rows.map((r) => ({ ...r.offence, lawTitle: r.lawTitle })), n, p.limit, p.offset);
}

/** What a law has done over its versions, by status: to weigh it, above all when it is on trial. */
export async function figuresOf(lineId: string) {
  const rows = await db
    .select({
      status: offences.status,
      enforced: offences.enforced,
      offences: count(),
      players: countDistinct(offences.playerId),
      fineDue: sum(offences.fineDue).mapWith(Number),
      fineDebited: sum(offences.fineDebited).mapWith(Number),
    })
    .from(offences)
    .where(eq(offences.lineId, lineId))
    .groupBy(offences.status, offences.enforced);
  return rows.map((r) => ({ ...r, fineDebited: r.fineDebited ?? 0 }));
}
