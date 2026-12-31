/**
 * Shared zod schemas for route validation.
 */
import { z } from 'zod';

import {
  ASSIGNEE_HOLDER_TYPES,
  ASSIGNMENT_STATUSES,
  MISSION_CATEGORIES,
  MISSION_ISSUER_TYPES,
  MISSION_KINDS,
  MISSION_STATUSES,
  MISSION_VISIBILITIES,
  STANDING_DOMAINS,
} from '../db/schema/index.js';
import { pageQuery } from '../lib/pagination.js';

export const uuidSchema = z.string().uuid();

export const missionIdParams = z.object({ missionId: uuidSchema });

export const objectiveParams = z.object({
  missionId: uuidSchema,
  objectiveId: uuidSchema,
});

export const playerIdParams = z.object({ playerId: uuidSchema });

/**
 * `?limit=&offset=` for list endpoints; responses keep their `missions` key and
 * add `total`/`limit`/`offset` (see `lib/pagination.ts`).
 */
export const limitQuery = pageQuery;

/** Boolean query filter (`?isEvent=true|false`). */
const booleanQuery = z
  .enum(['true', 'false'])
  .transform((v) => v === 'true');

/** A mission giver id: lowercase slug owned by the game's catalogue (`ares`, `mining`). */
const giverSlug = z.string().regex(/^[a-z0-9][a-z0-9_-]{0,31}$/);

/** In-fiction giver of a service-created mission (faction, optional division). */
export const missionGiverSchema = z
  .object({
    faction: giverSlug,
    division: giverSlug.nullish(),
  })
  .strict();

/** Optional filter on a mission listing. */
export const missionListQuery = limitQuery.extend({
  status: z.enum(MISSION_STATUSES).optional(),
  kind: z.enum(MISSION_KINDS).optional(),
  category: z.enum(MISSION_CATEGORIES).optional(),
  issuerType: z.enum(MISSION_ISSUER_TYPES).optional(),
  issuerId: uuidSchema.optional(),
  giverFaction: giverSlug.optional(),
  giverDivision: giverSlug.optional(),
  visibility: z.enum(MISSION_VISIBILITIES).optional(),
  groupId: uuidSchema.optional(),
  groupClaimable: booleanQuery.optional(),
  isEvent: booleanQuery.optional(),
});

export const assignmentListQuery = limitQuery.extend({
  /** One status, or several comma-separated (`completed,partially_completed`): a tab of the DataPad. */
  status: z
    .string()
    .transform((s) => s.split(',').map((p) => p.trim()).filter(Boolean))
    .pipe(z.array(z.enum(ASSIGNMENT_STATUSES)))
    .optional(),
});

/** Query filter for the caller's own creations (`GET /me/missions-created`). */
export const missionCreatedListQuery = limitQuery.extend({
  status: z.enum(MISSION_STATUSES).optional(),
});

/** Free-form location / payload objects (opaque to this service). */
const jsonObject = z.record(z.string(), z.unknown());

/** One reward component: credits (at most one per mission), an item (distinct items) or standing. */
export const rewardComponentSchema = z.union([
  z
    .object({
      type: z.literal('credits'),
      currency: z.string().trim().min(1).max(16).default('credits'),
      amount: z.number().int().min(1).max(10_000_000_000_000),
    })
    .strict(),
  z
    .object({
      type: z.literal('item'),
      itemId: z.string().trim().min(1).max(128),
      quantity: z.number().int().min(1).max(1_000_000),
      /** Unique-instance reward (single assignee); omitted for fungible goods. */
      instanceId: uuidSchema.optional(),
    })
    .strict(),
  z
    .object({
      type: z.literal('standing'),
      /** Standing domain — one of the mission categories (Social holds the score). `general` is derived, never granted. */
      domain: z.enum(MISSION_CATEGORIES),
      /** Signed non-zero delta applied to each full completion's standing. */
      amount: z.number().int().min(-100_000).max(100_000).refine((v) => v !== 0, {
        message: 'Standing delta must be non-zero',
      }),
    })
    .strict(),
]);

/** Reward list: ≤ 1 credits component, distinct item components. */
export const rewardsSchema = z
  .array(rewardComponentSchema)
  .max(20)
  .superRefine((components, ctx) => {
    const credits = components.filter((c) => c.type === 'credits');
    if (credits.length > 1) {
      ctx.addIssue({ code: z.ZodIssueCode.custom, message: 'At most one credits component is allowed', path: [0] });
    }
    const itemIds = components.filter((c) => c.type === 'item').map((c) => (c.type === 'item' ? c.itemId : ''));
    const duplicates = itemIds.filter((id, i) => itemIds.indexOf(id) !== i);
    if (duplicates.length > 0) {
      ctx.addIssue({
        code: z.ZodIssueCode.custom,
        message: `Duplicate item reward component: ${duplicates[0]}`,
        path: [0],
      });
    }
    const domains = components.filter((c) => c.type === 'standing').map((c) => (c.type === 'standing' ? c.domain : ''));
    const duplicateDomains = domains.filter((d, i) => domains.indexOf(d) !== i);
    if (duplicateDomains.length > 0) {
      ctx.addIssue({
        code: z.ZodIssueCode.custom,
        message: `Duplicate standing reward domain: ${duplicateDomains[0]}`,
        path: [0],
      });
    }
  });

/** One prerequisite gate: kind name + structured params (registry-validated). */
export const prerequisiteSchema = z
  .object({
    kind: z.string().trim().min(1).max(64),
    params: jsonObject.optional(),
  })
  .strict();

// ── Zones ────────────────────────────────────────────────────────────────────

/** `""` = outside any system (matches the game's Place vocabulary). */
const zoneSystem = z.string().trim().max(64);

/**
 * One availability zone, matched against the player's presence location. Geometry
 * (scenes, areas) lives in the Inventory POI registry: a `poi` zone references a POI and
 * inherits its geometry wholesale — a zone carries no radius of its own.
 */
export const missionZoneSchema = z.union([
  z.object({ kind: z.literal('system'), system: zoneSystem }).strict(),
  z
    .object({
      kind: z.literal('poi'),
      poiId: z.string().uuid(),
    })
    .strict(),
]);

/** Zone list: empty = global (visible everywhere), otherwise at least one must match. */
const zonesArray = z.array(missionZoneSchema).max(20);
export const zonesSchema = zonesArray.default([]);

/** The same text per language, by language code (`{ en: '…', fr: '…' }`): served by `Accept-Language`. */
export const i18nText = z.record(z.string().regex(/^[a-z]{2}$/), z.string().trim().min(1).max(4000));

export const objectiveInput = z.object({
  /** Objective kind name (validated against the kind registry). */
  type: z.string().trim().min(1).max(64),
  title: z.string().trim().min(1).max(200),
  description: z.string().trim().max(2000).optional(),
  titleI18n: i18nText.optional(),
  descriptionI18n: i18nText.optional(),
  targetQuantity: z.number().int().min(1).max(1_000_000_000).optional(),
  unit: z.string().trim().max(32).optional(),
  locationFrom: jsonObject.optional(),
  locationTo: jsonObject.optional(),
  order: z.number().int().min(0).max(10_000).optional(),
  /**
   * Weight of this objective in the partial-completion ratio (1 = equal share with any
   * other default-weighted required objective).
   */
  weight: z.number().int().min(1).max(1_000).optional(),
  /** Optional objective: left out of the completion gate, ordering and the ratio. */
  isBonus: z.boolean().optional(),
  /** Extra component granted when this bonus objective is completed. */
  bonusReward: rewardComponentSchema.optional(),
  /** Kind-specific structured params (validated by the kind's params schema). */
  params: jsonObject.optional(),
  payload: jsonObject.optional(),
});

/** Treasury funding a service-created mission: a political entity's or a corporation's, never a person's. */
export const missionEscrowSchema = z
  .object({
    payerType: z.enum(['politics', 'corporation']),
    payerId: uuidSchema,
  })
  .strict();

export const createMissionBody = z.object({
  title: z.string().trim().min(1).max(200),
  description: z.string().trim().max(4000).optional(),
  titleI18n: i18nText.optional(),
  descriptionI18n: i18nText.optional(),
  kind: z.enum(MISSION_KINDS).default('dynamic'),
  category: z.enum(MISSION_CATEGORIES).default('divers'),
  issuerType: z.enum(MISSION_ISSUER_TYPES).default('system'),
  issuerId: uuidSchema.nullish(),
  /** In-fiction giver shown to the players (service-created missions only). */
  giver: missionGiverSchema.nullish(),
  /** Reward components; empty/omitted for reputation-only missions. */
  rewards: rewardsSchema.optional(),
  /** Prerequisite gates checked at acceptance (kind registry). */
  prerequisites: z.array(prerequisiteSchema).max(20).default([]),
  maxAssignees: z.number().int().min(1).max(1000).default(1),
  /** Limited to a single group: the first group to accept claims it. */
  groupClaimable: z.boolean().default(false),
  /** Big event mission (open multijoueur, declared by the game server or a corporation). */
  isEvent: z.boolean().default(false),
  /** Availability zones (empty = global). */
  zones: zonesSchema,
  scriptId: z.string().trim().min(1).max(128).nullish(),
  expiresAt: z.coerce.date().nullish(),
  /** Relative deadline in hours, ignored when `expiresAt` is set. */
  expiresInHours: z.number().int().min(1).max(8760).nullish(),
  /**
   * Kept for older callers, no longer read: every mission accepts a partial turn-in
   * (`MISSION_PARTIAL_PENALTY`).
   */
  allowPartial: z.boolean().default(false),
  /** Complete and settle on its own once every required objective is done. */
  autoComplete: z.boolean().default(true),
  /**
   * Missions that must be fully completed before this one can be accepted (scenario
   * chain). Unknown ids, self-reference and cycles are refused at creation.
   */
  requiresMissionIds: z.array(uuidSchema).max(10).default([]),
  /** When set, every assignment expires this many hours after acceptance. */
  assignmentDeadlineHours: z.number().int().min(1).max(8760).nullish(),
  objectives: z.array(objectiveInput).min(1).max(100),
  /**
   * Funds the credits reward from a treasury instead of the faucet: debited at creation,
   * refunded on cancel/expire (requires the `mission:escrow:politics` service role).
   */
  escrow: missionEscrowSchema.optional(),
});

export const createPlayerMissionBody = z
  .object({
    title: z.string().trim().min(1).max(200),
    description: z.string().trim().max(4000).optional(),
    category: z.enum(MISSION_CATEGORIES).default('divers'),
    visibility: z.enum(MISSION_VISIBILITIES).default('public'),
    /** Required when `visibility` is `corporation`. */
    corporationId: uuidSchema.nullish(),
    /** Alternative issuer: a political entity (commune … federation, owned by Social). */
    politicalEntityId: uuidSchema.nullish(),
    /**
     * Who funds the escrow: `creator` pays from their own wallet (default), `issuer` debits
     * the issuing organization's treasury (corporation or political entity).
     */
    escrowSource: z.enum(['creator', 'issuer']).default('creator'),
    /** Reward components, escrowed from the creator (≥ 1 required). */
    rewards: rewardsSchema.min(1),
    prerequisites: z.array(prerequisiteSchema).max(20).default([]),
    maxAssignees: z.number().int().min(1).max(100).default(1),
    /** Limited to a single group: the first group to accept claims it. */
    groupClaimable: z.boolean().default(false),
    /** Availability zones (empty = global). */
    zones: zonesSchema,
    expiresAt: z.coerce.date().nullish(),
    /** Relative deadline, ignored when `expiresAt` is set. */
    expiresInHours: z.number().int().min(1).max(8760).nullish(),
    /** Kept for older callers, no longer read: every mission accepts a partial turn-in. */
    allowPartial: z.boolean().default(false),
    /** Complete and settle on its own once every required objective is done. */
    autoComplete: z.boolean().default(true),
    /** Missions that must be fully completed before this one can be accepted. */
    requiresMissionIds: z.array(uuidSchema).max(10).default([]),
    /** When set, every assignment expires this many hours after acceptance. */
    assignmentDeadlineHours: z.number().int().min(1).max(8760).nullish(),
    objectives: z.array(objectiveInput).min(1).max(100),
  })
  .refine((v) => v.visibility !== 'corporation' || !!v.corporationId, {
    message: 'corporationId is required for corporation missions',
    path: ['corporationId'],
  })
  .refine((v) => !(v.corporationId && v.politicalEntityId), {
    message: 'corporationId and politicalEntityId are mutually exclusive',
    path: ['politicalEntityId'],
  })
  .refine((v) => v.escrowSource !== 'issuer' || !!(v.corporationId || v.politicalEntityId), {
    message: 'escrowSource "issuer" requires corporationId or politicalEntityId',
    path: ['escrowSource'],
  });

/**
 * Mutable mission fields. The spec (objectives, prerequisites, rewards, capacity) is
 * immutable after creation: the escrow is taken against it at creation time.
 */
export const updateMissionBody = z
  .object({
    title: z.string().trim().min(1).max(200).optional(),
    description: z.string().trim().max(4000).nullish(),
    expiresAt: z.coerce.date().nullish(),
    /** Declare/lift the "big event" flag. */
    isEvent: z.boolean().optional(),
    /** Re-zone a mission (internal API: the game moves live events). No escrow impact. */
    zones: zonesArray.optional(),
  })
  .refine((v) => Object.keys(v).length > 0, { message: 'At least one field is required' });

/** Dry-run of a mission spec (`POST /api/missions/validate`). */
export const validateMissionBody = z.object({
  mode: z.enum(['player', 'internal']).default('internal'),
  mission: createMissionBody,
});

/** Share a mission with a group. */
export const shareBody = z.object({ groupId: uuidSchema });

/** Share a mission already taken: with one player, or with the inviter's group. */
export const inviteBody = z.union([
  z.object({ playerId: uuidSchema }).strict(),
  z.object({ groupId: uuidSchema }).strict(),
]);

export const invitationIdParams = z.object({ invitationId: uuidSchema });

/** Declare (or lift) the "big event" flag on a mission. */
export const eventBody = z.object({
  enabled: z.boolean(),
  maxAssignees: z.number().int().min(1).max(1000).optional(),
});

/**
 * Player completion request: `partial` hands the mission in now, paid for the share of its
 * required objectives done less the partial penalty (any mission).
 */
export const completeBody = z.object({ partial: z.boolean().optional() }).default({});

export const internalCompleteBody = z.object({
  playerId: uuidSchema,
  force: z.boolean().optional(),
  settle: z.boolean().optional(),
  /** Hand in now, paid for the share done less the partial penalty (any mission). */
  partial: z.boolean().default(false),
});

export const settleBody = z.object({ playerId: uuidSchema });

/** Verify the service objectives of a holder's assignment (internal). */
export const internalVerifyBody = z.object({ playerId: uuidSchema });

/** Goods moved between a player and a warehouse (game server, a crate shelved or taken off). */
export const goodsMoveBody = z.object({
  playerId: uuidSchema,
  goodType: z.string().trim().min(1).max(128),
  quantity: z.number().int().positive(),
  direction: z.enum(['drop', 'load']),
  /** Inventory holder id of the warehouse: the cargo depot's uuid. */
  warehouseId: z.string().trim().min(1).max(128),
  /** Unique per move, so a retried call counts nothing twice. */
  key: z.string().trim().min(1).max(200),
});

/** Assign a mission to a holder (player or NPC) on the game server's behalf. */
export const internalAssignBody = z.object({
  playerId: uuidSchema,
  holderType: z.enum(ASSIGNEE_HOLDER_TYPES).default('player'),
});

/** POI ids whose "in use by a mission" status is being asked about (Inventory lock). */
export const poiUsageBody = z
  .object({ poiIds: z.array(uuidSchema).min(1).max(200) })
  .strict();

/** Player position, relative to the body named by `scene` (local frame, metres). */
export const placeSchema = z
  .object({
    system: z.string().max(64).optional(),
    scene: z.string().max(128).optional(),
    x: z.number().finite(),
    y: z.number().finite(),
    z: z.number().finite(),
  })
  .strict();

/** One player state entry pushed by the game server. */
export const playerStateEntry = z.object({
  playerId: uuidSchema,
  place: placeSchema.nullish(),
  /** True when the player is on foot (not seated in a vehicle). */
  onFoot: z.boolean().default(true),
  /** True when the player is seated in a non-driver seat (passenger). */
  passenger: z.boolean().default(false),
  /** Carried goods snapshot: goodType → quantity. */
  carried: z.record(z.string(), z.number().int().min(0)).default({}),
});

/** Batch player state push (`PUT /api/internal/missions/player-states`). */
export const playerStatesBody = z.object({
  players: z.array(playerStateEntry).min(1).max(500),
});

export type CreateMissionBody = z.infer<typeof createMissionBody>;
export type UpdateMissionBody = z.infer<typeof updateMissionBody>;
