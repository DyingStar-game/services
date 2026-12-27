/**
 * What is known of a player when a law judges them: asked for once, and only if a law needs it.
 */
import { and, eq, gt, inArray, lte, ne, notInArray, sql } from 'drizzle-orm';

import { GOOD_ACTS, PAST_DAYS, type PlayerAttribute } from '../catalogue.js';
import { db } from '../db/connection.js';
import { offences } from '../db/schema/index.js';
import type { Measures } from '../rules.js';
import { CURRENCY, playerBalance } from './economy.client.js';
import { territory, type Territory } from './powers.service.js';
import { corporationsOf, isNpc, powersOf, standingOf } from './social.client.js';

const DAY_MS = 86_400_000;

/** Keeps the first answer; a failure is not kept. */
function once<T>(ask: () => Promise<T>): () => Promise<T> {
  let answer: Promise<T> | undefined;
  return () => (answer ??= ask().catch((err: unknown) => {
    answer = undefined;
    throw err;
  }));
}

const sameName = (a: string | null, b: string): boolean => a?.trim().toLowerCase() === b.trim().toLowerCase();

/** One player, as of one judgement. */
export class KnownPlayer {
  constructor(
    public readonly id: string,
    private readonly land: () => Promise<Territory> = once(territory),
  ) {}

  readonly corporations = once(() => corporationsOf(this.id));
  readonly standing = once(() => standingOf(this.id));
  /** Whether they are a simulated citizen. */
  readonly npc = once(() => isNpc(this.id));
  private readonly powers = once(() => powersOf(this.id));
  private readonly balance = once(() => playerBalance(this.id, CURRENCY));

  /** Whether they belong to a power, or to one below it: a villager is a citizen of the federation. */
  async belongsTo(authorityId: string): Promise<boolean> {
    const own = await this.powers();
    if (own.length === 0) return false;
    const land = await this.land();
    return own.some(({ id }) => land.isUnder(id, authorityId));
  }

  /** Whether they hold an office of this name in a power, or in one below it. */
  async holds(office: string, authorityId: string): Promise<boolean> {
    const named = (await this.powers()).filter((p) => sameName(p.office, office));
    if (named.length === 0) return false;
    const land = await this.land();
    return named.some(({ id }) => land.isUnder(id, authorityId));
  }

  /** Their offences against a power lately, the one of `key` left out, and what they still owe of the fines. */
  private async past(authorityId: string, at: Date, key: string): Promise<{ offences: number; unpaid: number }> {
    const [row] = await db
      .select({
        offences: sql<string>`count(*)`,
        unpaid: sql<string>`coalesce(sum(${offences.fineDue} - coalesce(${offences.fineDebited}, 0)) filter (where ${offences.status} = 'settled'), 0)`,
      })
      .from(offences)
      .where(
        and(
          eq(offences.playerId, this.id),
          eq(offences.authorityId, authorityId),
          eq(offences.enforced, true),
          inArray(offences.status, ['open', 'settled']),
          notInArray(offences.act, GOOD_ACTS),
          ne(offences.key, key),
          lte(offences.occurredAt, at),
          gt(offences.occurredAt, new Date(at.getTime() - PAST_DAYS * DAY_MS)),
        ),
      );
    return { offences: Number(row.offences), unpaid: Number(row.unpaid) };
  }

  /** The measures a law of `authorityId` needs of them. */
  async measures(names: PlayerAttribute[], authorityId: string, at: Date, key: string): Promise<Measures> {
    const out: Measures = {};
    const past = once(() => this.past(authorityId, at, key));
    for (const name of names) {
      if (name === 'balance') out[name] = await this.balance();
      else if (name === 'offences' || name === 'unpaid') out[name] = (await past())[name];
      else if (name === 'member') out[name] = (await this.belongsTo(authorityId)) ? 'yes' : 'no';
      else if (name === 'corporation') out[name] = (await this.corporations()).length > 0 ? 'yes' : 'no';
      else out[name] = (await this.standing())[name.slice('standing_'.length)] ?? 0;
    }
    return out;
  }
}
