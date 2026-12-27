/**
 * What a law can be made of: the acts it is about, who may note them, and what they cost.
 * A new act or a new consequence is added here.
 */
import { z } from 'zod';

/** The acts the game can report. */
export const LAW_KINDS = ['damage', 'parking'] as const;
export type LawKind = (typeof LAW_KINDS)[number];

/** `auto`: the game itself (a camera, a sensor); `guard`: a guard who saw it. */
export const DETECTIONS = ['auto', 'guard'] as const;
export type Detection = (typeof DETECTIONS)[number];

/** Domains of the character standing, as Social knows them. */
export const STANDING_DOMAINS = ['delivery', 'transport', 'mining', 'exploration', 'divers'] as const;

/** Where the unpaid part of a fine is taken from. */
export const UNPAID_DOMAIN = 'divers';

/** A consequence. A fine of `cost` asks what the act cost the power (a repair). */
export const sanctionSchema = z.discriminatedUnion('type', [
  z.strictObject({ type: z.literal('fine'), amount: z.union([z.literal('cost'), z.number().int().min(1)]) }),
  z.strictObject({
    type: z.literal('standing'),
    domain: z.enum(STANDING_DOMAINS),
    points: z.number().int().min(1).max(1_000),
  }),
]);
export type Sanction = z.infer<typeof sanctionSchema>;

/**
 * What the fines of `sanctions` add up to, never more than `max`.
 * @param sanctions - Consequences of the offence.
 * @param cost - What the act cost the power.
 * @param max - The most an offence may cost.
 */
export function fineOf(sanctions: Sanction[], cost: number, max: number): number {
  const total = sanctions.reduce((sum, s) => (s.type === 'fine' ? sum + (s.amount === 'cost' ? cost : s.amount) : sum), 0);
  return Math.min(Math.max(total, 0), max);
}

/** The standing points lost for `unpaid` credits. */
export function standingForUnpaid(unpaid: number, creditsPerPoint: number, max: number): number {
  return unpaid <= 0 ? 0 : Math.min(Math.ceil(unpaid / creditsPerPoint), max);
}

/** The points lost in each domain: those the law asks for, and those of the unpaid part. */
export function standingLosses(sanctions: Sanction[], unpaidPoints: number): Map<string, number> {
  const losses = new Map<string, number>();
  const add = (domain: string, points: number) => points > 0 && losses.set(domain, (losses.get(domain) ?? 0) + points);
  for (const s of sanctions) if (s.type === 'standing') add(s.domain, s.points);
  add(UNPAID_DOMAIN, unpaidPoints);
  return losses;
}
