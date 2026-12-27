/**
 * Request schemas.
 */
import { z } from 'zod';

import { ACT_CODES, DETECTIONS } from '../catalogue.js';
import { OFFENCE_STATUSES } from '../db/schema/index.js';
import { pageQuery } from '../lib/pagination.js';
import { conditionsSchema, exemptionSchema, sanctionSchema, scopeSchema } from '../rules.js';

const uuid = z.guid();
const act = z.enum(ACT_CODES);
const date = z.iso.datetime({ offset: true }).transform((v) => new Date(v));
const localized = (max: number) =>
  z.strictObject({ en: z.string().trim().min(1).max(max), fr: z.string().trim().min(1).max(max) });
const measures = z.record(z.string().max(64), z.union([z.number(), z.string().max(64)]));

export const idParams = z.object({ id: uuid });
export const authorityParams = z.object({ authorityId: uuid });

/** What an amendment may change; a law is these, its power and its act. */
const rules = {
  scope: scopeSchema,
  conditions: conditionsSchema,
  exemptions: z.array(exemptionSchema).max(20),
  detections: z.array(z.enum(DETECTIONS)).min(1).refine((d) => new Set(d).size === d.length, 'duplicate detection'),
  graceMinutes: z.number().int().min(0).max(7 * 24 * 60),
  steps: z.array(z.array(sanctionSchema).min(1).max(5)).min(1).max(10),
  memoryDays: z.number().int().min(1).max(365),
  enforced: z.boolean(),
  title: localized(80),
  description: localized(1000),
  startsAt: date,
  endsAt: date.nullable(),
};

const lawShape = {
  authorityId: uuid,
  act,
  ...rules,
  scope: rules.scope.default({ type: 'all' }),
  conditions: rules.conditions.default([]),
  exemptions: rules.exemptions.default([]),
  detections: rules.detections.default(['auto']),
  graceMinutes: rules.graceMinutes.default(0),
  memoryDays: rules.memoryDays.default(30),
  enforced: rules.enforced.default(true),
  startsAt: rules.startsAt.optional(),
  endsAt: rules.endsAt.default(null),
};

export const createLawBody = z.strictObject(lawShape);

export const amendLawBody = z
  .strictObject(rules)
  .partial()
  .refine((v) => Object.keys(v).length > 0, 'nothing to change');

export const previewBody = z.strictObject({
  act,
  conditions: lawShape.conditions,
  steps: rules.steps,
  graceMinutes: lawShape.graceMinutes,
  measures,
  repeat: z.number().int().min(1).max(100).default(1),
});

/** A law being written, title and text aside; `lineId`: the law it amends, not to be compared with itself. */
export const reviewBody = z.strictObject({
  authorityId: uuid,
  act,
  scope: lawShape.scope,
  conditions: lawShape.conditions,
  exemptions: lawShape.exemptions,
  detections: lawShape.detections,
  graceMinutes: lawShape.graceMinutes,
  steps: rules.steps,
  startsAt: lawShape.startsAt,
  endsAt: lawShape.endsAt,
  lineId: uuid.optional(),
});

export const lawsQuery = pageQuery.extend({ authorityId: uuid.optional(), lineId: uuid.optional() });
export const placeQuery = z.object({ placeId: uuid });
export const placesQuery = z.object({
  placeIds: z.string().transform((v) => v.split(',')).pipe(z.array(uuid).min(1).max(200)),
});
export const offencesQuery = pageQuery.extend({
  playerId: uuid.optional(),
  authorityId: uuid.optional(),
  lineId: uuid.optional(),
  placeId: uuid.optional(),
  status: z.enum(OFFENCE_STATUSES).optional(),
});

export const permitsQuery = pageQuery.extend({
  authorityId: uuid.optional(),
  code: z.string().max(64).optional(),
  holderId: uuid.optional(),
});
export const permitBody = z
  .strictObject({
    authorityId: uuid,
    code: z.string().trim().min(1).max(64),
    holderType: z.enum(['player', 'corporation']),
    holderId: uuid,
    note: z.string().trim().max(500).default(''),
    startsAt: date.optional(),
    endsAt: date.nullable().default(null),
  })
  .refine((p) => !p.endsAt || p.endsAt > (p.startsAt ?? new Date()), 'endsAt must be after the start');

const name = z.string().trim().min(1).max(120);
export const placesBody = z.strictObject({
  name,
  places: z
    .array(z.strictObject({ id: uuid, name, localId: uuid.optional() }))
    .max(5000)
    .refine((p) => new Set(p.map((x) => x.id)).size === p.length, 'duplicate place'),
});

export const factBody = z.strictObject({
  key: z.string().trim().min(1).max(128),
  act,
  placeId: uuid,
  playerId: uuid,
  detection: z.enum(DETECTIONS),
  occurredAt: date,
  objectId: uuid.optional(),
  measures: measures.default({}),
  lineId: uuid.optional(),
});

export const clearedBody = z.strictObject({ act, objectId: uuid, lineId: uuid.optional() });
