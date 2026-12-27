/**
 * The rules a law is written with, and what they come to for a fact. Pure: no database, no clock.
 */
import { z } from 'zod';

import { ACTS, attributesOf, STANDING_DOMAINS, UNPAID_DOMAIN, type ActCode } from './catalogue.js';

const code = z.string().trim().min(1).max(64);
const measure = z.number().min(-1_000_000_000).max(1_000_000_000);

/** What a measure must be for the act to be an offence. `between` may cross midnight (22 to 6). */
export const conditionSchema = z.discriminatedUnion('op', [
  z.strictObject({ attribute: code, op: z.literal('at_least'), value: measure }),
  z.strictObject({ attribute: code, op: z.literal('at_most'), value: measure }),
  z.strictObject({ attribute: code, op: z.literal('between'), from: measure, to: measure }),
  z.strictObject({ attribute: code, op: z.literal('one_of'), values: z.array(code).min(1).max(50) }),
  z.strictObject({ attribute: code, op: z.literal('none_of'), values: z.array(code).min(1).max(50) }),
]);
export type Condition = z.infer<typeof conditionSchema>;

/** Who the law spares: anyone who meets one of them. */
export const exemptionSchema = z.discriminatedUnion('type', [
  /** Holds a permit of this name from the power. */
  z.strictObject({ type: z.literal('permit'), code }),
  /** Belongs to the power. */
  z.strictObject({ type: z.literal('member') }),
  z.strictObject({ type: z.literal('corporation'), id: z.guid() }),
  z.strictObject({ type: z.literal('player'), id: z.guid() }),
  /** Is trusted: enough standing in a domain. */
  z.strictObject({ type: z.literal('standing'), domain: z.enum(STANDING_DOMAINS), min: z.number().int() }),
]);
export type Exemption = z.infer<typeof exemptionSchema>;

export const sanctionSchema = z.discriminatedUnion('type', [
  /** The player is told, nothing is taken. */
  z.strictObject({ type: z.literal('warning') }),
  /** `amount`, plus `rate` credits for each unit of a measure above a threshold. */
  z.strictObject({
    type: z.literal('fine'),
    amount: z.number().int().min(0),
    per: z.strictObject({ attribute: code, rate: z.number().positive().max(1_000_000), above: measure }).optional(),
  }),
  z.strictObject({
    type: z.literal('standing'),
    domain: z.enum(STANDING_DOMAINS),
    points: z.number().int().min(1).max(1_000),
  }),
]);
export type Sanction = z.infer<typeof sanctionSchema>;

/** Where a law applies, among the places of its power. */
export const scopeSchema = z.discriminatedUnion('type', [
  z.strictObject({ type: z.literal('all') }),
  z.strictObject({ type: z.literal('only'), ids: z.array(z.guid()).min(1).max(1000) }),
  z.strictObject({ type: z.literal('except'), ids: z.array(z.guid()).min(1).max(1000) }),
]);
export type Scope = z.infer<typeof scopeSchema>;

export type Measures = Record<string, number | string>;

export const appliesIn = (scope: Scope, placeId: string): boolean =>
  scope.type === 'all' || scope.ids.includes(placeId) === (scope.type === 'only');

/** Whether a fact meets a condition. A number the game did not measure meets none. */
export function meets(condition: Condition, measures: Measures): boolean {
  const value = measures[condition.attribute];
  if (condition.op === 'one_of') return condition.values.includes(String(value ?? ''));
  if (condition.op === 'none_of') return !condition.values.includes(String(value ?? ''));
  if (typeof value !== 'number') return false;
  if (condition.op === 'at_least') return value >= condition.value;
  if (condition.op === 'at_most') return value <= condition.value;
  const { from, to } = condition;
  return from <= to ? value >= from && value < to : value >= from || value < to;
}

/** The sanctions of the `repeat`th offence (1: the first); the last step stands for all that follow. */
export const stepOf = (steps: Sanction[][], repeat: number): Sanction[] =>
  steps[Math.min(repeat, steps.length) - 1] ?? [];

/** What the fines among `sanctions` add up to, never more than `max`. */
export function fineOf(sanctions: Sanction[], measures: Measures, max: number): number {
  let total = 0;
  for (const s of sanctions) {
    if (s.type !== 'fine') continue;
    total += s.amount;
    const value = s.per && measures[s.per.attribute];
    if (s.per && typeof value === 'number') total += Math.max(0, value - s.per.above) * s.per.rate;
  }
  return Math.min(Math.round(total), max);
}

/** The standing points lost for `unpaid` credits. */
export const standingForUnpaid = (unpaid: number, creditsPerPoint: number, max: number): number =>
  unpaid <= 0 ? 0 : Math.min(Math.ceil(unpaid / creditsPerPoint), max);

/** The points lost in each domain: those the law asks for, and those of the unpaid part. */
export function standingLosses(sanctions: Sanction[], unpaidPoints: number): Record<string, number> {
  const losses: Record<string, number> = {};
  for (const s of sanctions) if (s.type === 'standing') losses[s.domain] = (losses[s.domain] ?? 0) + s.points;
  if (unpaidPoints > 0) losses[UNPAID_DOMAIN] = (losses[UNPAID_DOMAIN] ?? 0) + unpaidPoints;
  return losses;
}

/** What is wrong with the rules of a law on `act`, as `path: message`; nothing when they hold together. */
export function problemsOf(act: ActCode, rules: { conditions: Condition[]; steps: Sanction[][]; graceMinutes: number }): string[] {
  const attributes = attributesOf(act);
  const problems: string[] = [];
  rules.conditions.forEach((c, i) => {
    const attribute = attributes[c.attribute];
    const textual = c.op === 'one_of' || c.op === 'none_of';
    if (!attribute) problems.push(`conditions.${i}: ${act} has no ${c.attribute}`);
    else if (textual !== (attribute.type === 'text')) problems.push(`conditions.${i}: ${c.op} does not suit ${c.attribute}`);
    else if (textual && attribute.choices) {
      const unknown = c.values.filter((v) => !attribute.choices?.includes(v));
      if (unknown.length > 0) problems.push(`conditions.${i}: unknown ${c.attribute} ${unknown.join(', ')}`);
    }
  });
  if (ACTS[act].common && rules.conditions.length === 0) problems.push(`conditions: ${act} alone is no offence, say when it is`);
  if (!ACTS[act].lasts && rules.graceMinutes > 0) problems.push(`graceMinutes: ${act} cannot be put right`);
  rules.steps.flat().forEach((s) => {
    if (s.type !== 'fine') return;
    if (s.per && attributes[s.per.attribute]?.type !== 'number') problems.push(`steps: ${act} does not measure ${s.per.attribute}`);
    if (!s.per && s.amount === 0) problems.push('steps: a fine of nothing');
  });
  return problems;
}
