/**
 * The rules a law is written with, and what they come to for a fact. Pure: no database, no clock.
 */
import { z } from 'zod';

import {
  ACTS,
  attributesOf,
  isGood,
  isPlayerAttribute,
  STANDING_DOMAINS,
  UNPAID_DOMAIN,
  type ActCode,
  type PlayerAttribute,
} from './catalogue.js';

const code = z.string().trim().min(1).max(64);
const measure = z.number().min(-1_000_000_000).max(1_000_000_000);

/** A number, or one worked out from another measure: `times` it, `plus` something. */
const valueSchema = z.union([
  measure,
  z.strictObject({ attribute: code, times: z.number().min(-1000).max(1000).default(1), plus: measure.default(0) }),
]);
export type Value = z.infer<typeof valueSchema>;

/** What a measure must be. `between` may cross midnight (22 to 6). */
const comparisonSchema = z.discriminatedUnion('op', [
  z.strictObject({ attribute: code, op: z.literal('at_least'), value: valueSchema }),
  z.strictObject({ attribute: code, op: z.literal('at_most'), value: valueSchema }),
  z.strictObject({ attribute: code, op: z.literal('between'), from: measure, to: measure }),
  z.strictObject({ attribute: code, op: z.literal('one_of'), values: z.array(code).min(1).max(50) }),
  z.strictObject({ attribute: code, op: z.literal('none_of'), values: z.array(code).min(1).max(50) }),
]);
export type Comparison = z.infer<typeof comparisonSchema>;

/** Conditions put together: one of them, all of them, or none of them ("except"). */
export interface Group {
  op: 'any' | 'all' | 'none';
  of: Condition[];
}
export type Condition = Comparison | Group;
export const isGroup = (c: Condition): c is Group => 'of' in c;

const conditionSchema: z.ZodType<Condition> = z.lazy(() =>
  z.union([
    comparisonSchema,
    z.strictObject({ op: z.enum(['any', 'all', 'none']), of: z.array(conditionSchema).min(1).max(10) }),
  ]),
);

/** Groups within groups: enough for any law one can still read. */
const MAX_DEPTH = 4;
const MAX_COMPARISONS = 30;
const depthOf = (c: Condition): number => (isGroup(c) ? 1 + Math.max(...c.of.map(depthOf)) : 0);

/** Every comparison of `conditions`, whatever the groups. */
export const comparisonsOf = (conditions: Condition[]): Comparison[] =>
  conditions.flatMap((c) => (isGroup(c) ? comparisonsOf(c.of) : [c]));

/** The conditions of a law: all of them must be met for the act to be an offence. */
export const conditionsSchema = z
  .array(conditionSchema)
  .max(10)
  .refine((list) => list.every((c) => depthOf(c) <= MAX_DEPTH), `groups nested more than ${MAX_DEPTH} deep`)
  .refine((list) => comparisonsOf(list).length <= MAX_COMPARISONS, `more than ${MAX_COMPARISONS} comparisons`);

/** Who the law spares: anyone who meets one of them. */
export const exemptionSchema = z.discriminatedUnion('type', [
  /** Holds an authorization of this name from the power. */
  z.strictObject({ type: z.literal('authorization'), code }),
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
  /** For an act that does good: credits from the power's treasury, worked out as a fine is. */
  z.strictObject({
    type: z.literal('reward'),
    amount: z.number().int().min(0),
    per: z.strictObject({ attribute: code, rate: z.number().positive().max(1_000_000), above: measure }).optional(),
  }),
  /** For an act that does good: points won. */
  z.strictObject({
    type: z.literal('praise'),
    domain: z.enum(STANDING_DOMAINS),
    points: z.number().int().min(1).max(1_000),
  }),
]);
export type Sanction = z.infer<typeof sanctionSchema>;

/** Where a law applies, among the places of its power: `ids` are places, or powers below it with all theirs. */
export const scopeSchema = z.discriminatedUnion('type', [
  z.strictObject({ type: z.literal('all') }),
  z.strictObject({ type: z.literal('only'), ids: z.array(z.guid()).min(1).max(1000) }),
  z.strictObject({ type: z.literal('except'), ids: z.array(z.guid()).min(1).max(1000) }),
]);
export type Scope = z.infer<typeof scopeSchema>;

export type Measures = Record<string, number | string | string[]>;

/** How a condition names a zone drawn on the map: a point of interest of the inventory. */
export const POI_PREFIX = 'poi:';
/** The points of interest `conditions` name, by id. */
export const poisIn = (conditions: Condition[]): string[] => [
  ...new Set(
    comparisonsOf(conditions)
      .flatMap((c) => ('values' in c ? c.values : []))
      .filter((v) => v.startsWith(POI_PREFIX))
      .map((v) => v.slice(POI_PREFIX.length)),
  ),
];

/** Whether a law of this scope applies in a place its power governs; `chain`: the powers over that place. */
export const appliesIn = (scope: Scope, placeId: string, chain: string[] = []): boolean =>
  scope.type === 'all' || [placeId, ...chain].some((id) => scope.ids.includes(id)) === (scope.type === 'only');

function numberOf(value: Value, measures: Measures): number {
  if (typeof value === 'number') return value;
  const other = measures[value.attribute];
  return typeof other === 'number' ? other * value.times + value.plus : NaN;
}

/** Whether a fact meets a condition. A number that was not measured meets no comparison. */
export function meets(condition: Condition, measures: Measures): boolean {
  if (isGroup(condition)) {
    if (condition.op === 'all') return condition.of.every((c) => meets(c, measures));
    return condition.of.some((c) => meets(c, measures)) === (condition.op === 'any');
  }
  const value = measures[condition.attribute];
  if (condition.op === 'one_of' || condition.op === 'none_of') {
    const seen = Array.isArray(value) ? value : [String(value ?? '')];
    return seen.some((v) => condition.values.includes(v)) === (condition.op === 'one_of');
  }
  if (typeof value !== 'number') return false;
  if (condition.op === 'at_least') return value >= numberOf(condition.value, measures);
  if (condition.op === 'at_most') return value <= numberOf(condition.value, measures);
  const { from, to } = condition;
  return from <= to ? value >= from && value < to : value >= from || value < to;
}

/** The attributes a comparison looks at: its own, and the one its value is worked out from. */
const namesIn = (c: Comparison): string[] =>
  (c.op === 'at_least' || c.op === 'at_most') && typeof c.value === 'object' ? [c.attribute, c.value.attribute] : [c.attribute];

/** What a law needs to know of the player: in its conditions, and to work out its fines. */
export const playerAttributesOf = (conditions: Condition[], steps: Sanction[][]): PlayerAttribute[] =>
  [
    ...new Set([
      ...comparisonsOf(conditions).flatMap(namesIn),
      ...steps.flat().flatMap((s) => ((s.type === 'fine' || s.type === 'reward') && s.per ? [s.per.attribute] : [])),
    ]),
  ].filter(isPlayerAttribute);

const seenByGame = (c: Condition): boolean => !comparisonsOf([c]).flatMap(namesIn).some(isPlayerAttribute);

/** `c` without what only this service knows, null when nothing is left to look at. */
function looser(c: Condition): Condition | null {
  if (!isGroup(c)) return seenByGame(c) ? c : null;
  if (c.op === 'none') {
    const kept = c.of.filter(seenByGame);
    return kept.length > 0 ? { op: 'none', of: kept } : null;
  }
  const of = c.of.map(looser);
  if (c.op === 'any' && of.includes(null)) return null;
  const kept = of.filter((x) => x !== null);
  return kept.length > 0 ? { op: c.op, of: kept } : null;
}

/**
 * The conditions as the game can test them: never stricter than the real ones, so it reports whatever may
 * be an offence and this service judges.
 */
export const conditionsForGame = (conditions: Condition[]): Condition[] => conditions.map(looser).filter((c) => c !== null);

/** The sanctions of the `repeat`th offence (1: the first); the last step stands for all that follow. */
export const stepOf = (steps: Sanction[][], repeat: number): Sanction[] =>
  steps[Math.min(repeat, steps.length) - 1] ?? [];

/** What the fines among `sanctions` add up to, never more than `max`. */
export const fineOf = (sanctions: Sanction[], measures: Measures, max: number): number => creditsOf('fine', sanctions, measures, max);
/** What the rewards among `sanctions` add up to, never more than `max`. */
export const rewardOf = (sanctions: Sanction[], measures: Measures, max: number): number => creditsOf('reward', sanctions, measures, max);

function creditsOf(type: 'fine' | 'reward', sanctions: Sanction[], measures: Measures, max: number): number {
  let total = 0;
  for (const s of sanctions) {
    if (s.type !== type) continue;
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

/** The points won in each domain. */
export function praiseOf(sanctions: Sanction[]): Record<string, number> {
  const won: Record<string, number> = {};
  for (const s of sanctions) if (s.type === 'praise') won[s.domain] = (won[s.domain] ?? 0) + s.points;
  return won;
}

/** What is wrong with the rules of a law on `act`, as `path: message`; nothing when they read. */
export function problemsOf(act: ActCode, rules: { conditions: Condition[]; steps: Sanction[][]; graceMinutes: number }): string[] {
  const attributes = attributesOf(act);
  const problems: string[] = [];
  const check = (c: Condition, path: string): void => {
    if (isGroup(c)) return c.of.forEach((inner, i) => check(inner, `${path}.of.${i}`));
    const attribute = attributes[c.attribute];
    const textual = c.op === 'one_of' || c.op === 'none_of';
    if (!attribute) problems.push(`${path}: ${act} has no ${c.attribute}`);
    else if (textual !== (attribute.type === 'text')) problems.push(`${path}: ${c.op} does not suit ${c.attribute}`);
    else if (textual && attribute.choices) {
      const unknown = c.values.filter((v) => !attribute.choices?.includes(v));
      if (unknown.length > 0) problems.push(`${path}: unknown ${c.attribute} ${unknown.join(', ')}`);
    }
    if ((c.op === 'at_least' || c.op === 'at_most') && typeof c.value === 'object') {
      if (attributes[c.value.attribute]?.type !== 'number') problems.push(`${path}: ${act} does not measure ${c.value.attribute}`);
      else if (c.value.attribute === c.attribute) problems.push(`${path}: ${c.attribute} is compared with itself`);
    }
  };
  rules.conditions.forEach((c, i) => check(c, `conditions.${i}`));
  if (!ACTS[act].lasts && rules.graceMinutes > 0) problems.push(`graceMinutes: ${act} cannot be put right`);
  rules.steps.flat().forEach((s) => {
    if ((s.type === 'reward' || s.type === 'praise') !== isGood(act)) problems.push(`steps: ${act} does not call for ${s.type}`);
    if (s.type !== 'fine' && s.type !== 'reward') return;
    if (s.per && attributes[s.per.attribute]?.type !== 'number') problems.push(`steps: ${act} does not measure ${s.per.attribute}`);
    if (!s.per && s.amount === 0) problems.push(`steps: a ${s.type} of nothing`);
  });
  return problems;
}
