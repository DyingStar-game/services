/**
 * Request schemas.
 */
import { z } from 'zod';

import { OFFENCE_STATUSES } from '../db/schema/index.js';
import { DETECTIONS, LAW_KINDS, sanctionSchema } from '../kinds.js';
import { pageQuery } from '../lib/pagination.js';

const uuid = z.guid();
const date = z.iso.datetime({ offset: true }).transform((v) => new Date(v));
const localized = (max: number) =>
  z.strictObject({ en: z.string().trim().min(1).max(max), fr: z.string().trim().min(1).max(max) });

export const idParams = z.object({ id: uuid });
export const placeParams = z.object({ placeId: uuid });

/** What an amendment may change; a law is these, its power and its act. */
const rules = {
  placeId: uuid.nullable(),
  detections: z.array(z.enum(DETECTIONS)).min(1).refine((d) => new Set(d).size === d.length, 'duplicate detection'),
  graceMinutes: z.number().int().min(0).max(7 * 24 * 60),
  sanctions: z.array(sanctionSchema).min(1).max(5),
  title: localized(80),
  description: localized(1000),
  startsAt: date,
  endsAt: date.nullable(),
};

export const createLawBody = z.strictObject({
  authorityId: uuid,
  kind: z.enum(LAW_KINDS),
  ...rules,
  placeId: rules.placeId.default(null),
  graceMinutes: rules.graceMinutes.default(0),
  startsAt: rules.startsAt.optional(),
  endsAt: rules.endsAt.default(null),
});

export const amendLawBody = z
  .strictObject(rules)
  .partial()
  .refine((v) => Object.keys(v).length > 0, 'nothing to change');

export const lawsQuery = pageQuery.extend({ authorityId: uuid.optional(), lineId: uuid.optional() });
export const placeQuery = z.object({ placeId: uuid });
export const offencesQuery = pageQuery.extend({
  playerId: uuid.optional(),
  authorityId: uuid.optional(),
  status: z.enum(OFFENCE_STATUSES).optional(),
});

export const jurisdictionBody = z.strictObject({ authorityId: uuid, name: z.string().trim().min(1).max(120) });

export const factBody = z.strictObject({
  key: z.string().trim().min(1).max(128),
  kind: z.enum(LAW_KINDS),
  placeId: uuid,
  playerId: uuid,
  detection: z.enum(DETECTIONS),
  occurredAt: date,
  objectId: uuid.optional(),
  cost: z.number().int().min(0).max(1_000_000_000).optional(),
  details: z.record(z.string(), z.unknown()).optional(),
});

export const clearedBody = z.strictObject({ kind: z.enum(LAW_KINDS), objectId: uuid });
