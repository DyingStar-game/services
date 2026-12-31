/**
 * Shared zod schemas for route validation.
 */
import { z } from 'zod';

import { env } from '../config/env.js';
import {
  CORPORATION_RECRUITMENT_MODES,
  ENTITY_TYPES,
  ESCALATION_LEVELS,
  GROUP_MAX_MEMBERS,
  GROUP_MIN_MEMBERS,
  POLITICAL_ENTITY_TYPES,
  POLITICAL_PERMISSIONS,
  PRESENCE_STATUSES,
  REPORT_REASONS,
  REPORT_STATUSES,
  REPORT_TARGET_TYPES,
  SANCTION_TYPES,
} from '../db/schema/index.js';
import { pageQuery } from '../lib/pagination.js';
import { ASSET_STATUSES, AUTHORS_MAX, CAPTURES_MAX, ISSUES_MAX } from '../services/assetReviews.service.js';
import { BUG_SEVERITIES, EXTRA_SCREENSHOTS_MAX } from '../services/bugReports.service.js';
import { ACTION_MAX_LENGTH, ACTION_RE } from '../services/permissionCatalog.js';

export const uuidSchema = z.string().uuid();

/**
 * Any organisation action: catalogued (`mission:treasury:commit`) or free (exact match
 * only). Deliberately not an enum — ranks and offices store free actions too.
 */
export const actionSchema = z.string().trim().min(1).max(ACTION_MAX_LENGTH).regex(ACTION_RE, 'Invalid action');

/** Holder kinds accepted by the authorization endpoint. */
export const ORG_KINDS = ['corporation', 'political'] as const;

const authorizeCheck = z.object({
  holderType: z.enum(ORG_KINDS),
  holderId: uuidSchema,
  playerId: uuidSchema,
  action: actionSchema,
});

/**
 * `POST /internal/authorize`: a single check, or `{ checks: [...] }` for a batch.
 * Answers 200 in both shapes (denials are results, never errors).
 */
export const authorizeBody = z.union([
  authorizeCheck,
  z.object({ checks: z.array(authorizeCheck).min(1).max(50) }),
]);


export const playerIdParams = z.object({ playerId: uuidSchema });

export const friendshipParams = playerIdParams.extend({ otherPlayerId: uuidSchema });

export const requestIdParams = z.object({ id: z.coerce.number().int().positive() });

export const targetPlayerBody = z.object({ playerId: uuidSchema });

/** `appointedBy`: the political entity in whose name the head is named (a federation, a sovereign power). */
export const appointHeadBody = targetPlayerBody.extend({
  appointedBy: uuidSchema.optional(),
  /** A sitting NPC head gives way (never a player head). */
  replaceNpc: z.boolean().optional(),
});

/** `revokedBy`: the political entity in whose name the head is revoked. */
export const revokeHeadBody = targetPlayerBody.extend({ revokedBy: uuidSchema.optional() });

/**
 * `?limit=&offset=` for list endpoints; the response is the envelope
 * `{ items, total, limit, offset }` (see `lib/pagination.ts`).
 */
export const limitQuery = pageQuery;

export const searchQuery = limitQuery.extend({
  search: z.string().trim().max(64).default(''),
});

/** Profile search with an optional profile-kind filter (`all` = both kinds). */
export const profileSearchQuery = searchQuery.extend({
  entityType: z.enum(ENTITY_TYPES).optional(),
});

/** Internal service-facing profile lookup: by name substring and/or explicit ids. */
export const internalProfileQuery = limitQuery.extend({
  search: z.string().trim().max(64).default(''),
  playerIds: z
    .string()
    .trim()
    .max(8000)
    .optional()
    .transform((v) =>
      v
        ? v
            .split(',')
            .map((id) => id.trim())
            .filter((id) => uuidSchema.safeParse(id).success)
        : [],
    ),
});

const nullableText = (max: number) => z.string().trim().max(max).nullable().optional();

export const rpSheetSchema = z.object({
  characterName: z.string().trim().max(64).optional(),
  story: z.string().trim().max(4000).optional(),
  alignment: z.string().trim().max(32).optional(),
});

export const profilePatchBody = z
  .object({
    displayName: z.string().trim().min(2).max(32).optional(),
    avatarUrl: z.string().trim().url().max(512).nullable().optional(),
    faction: nullableText(64),
    biography: nullableText(2000),
    rpSheet: rpSheetSchema.nullable().optional(),
  })
  .refine((v) => Object.keys(v).length > 0, { message: 'At least one field is required' });

/**
 * Player location: `position` is metres from the centre of the body named by `scene`
 * (local frame). `scene: "space"` = open space (frame of the system).
 */
export const locationSchema = z.object({
  system: z.string().trim().max(64).optional(),
  scene: z.string().trim().max(128).optional(),
  position: z.object({ x: z.number(), y: z.number(), z: z.number() }).optional(),
});

export const presenceBody = z.object({
  status: z.enum(PRESENCE_STATUSES),
  location: locationSchema.nullable().optional(),
});

/** One player of a batch heartbeat; omitted `status` keeps a live one (default `online`). */
const presenceBatchEntry = z.object({
  playerId: uuidSchema,
  status: z.enum(PRESENCE_STATUSES).optional(),
  location: locationSchema.nullable().optional(),
});

/** `PUT /api/internal/players/presence/batch`: the game server's active roster. */
export const presenceBatchBody = z.object({
  players: z.array(presenceBatchEntry).min(1).max(env.valkey.presenceBatchMax),
});

export const statsBody = z
  .object({
    playtimeSecondsDelta: z.number().int().min(0).optional(),
    reputationDelta: z.number().int().optional(),
    reputationReason: z.string().trim().max(128).optional(),
    role: nullableText(64),
  })
  .refine((v) => Object.keys(v).length > 0, { message: 'At least one field is required' });

/**
 * Standing delta applied by the game (mission settlement, scenario events). `domain` is
 * an opaque label (mission categories); `amount` is a signed non-zero delta.
 */
export const standingBody = z.object({
  domain: z.string().trim().min(1).max(32),
  amount: z.number().int().min(-100_000).max(100_000).refine((v) => v !== 0, {
    message: 'Standing delta must be non-zero',
  }),
});

export const activityBody = z.object({
  type: z.string().trim().min(1).max(64),
  details: z.record(z.string(), z.unknown()).optional(),
});

export const notificationBody = z.object({
  type: z.string().trim().min(1).max(64),
  title: z.string().trim().max(120).optional(),
  body: z.string().trim().max(500).optional(),
  data: z.record(z.string(), z.unknown()).optional(),
});

/** Where an announcement is heard: a point in the frame of the body `scene`, and how far around. */
const announcementArea = z.object({
  scene: z.string().trim().min(1).max(128),
  position: z.object({ x: z.number(), y: z.number(), z: z.number() }),
  radiusM: z.number().positive().max(100_000_000),
});

/** `POST /api/internal/announcements`; without `area`, for everybody in game. */
export const announcementBody = notificationBody.extend({ area: announcementArea.optional() });

/** `POST /api/internal/announcements/preview`. */
export const announcementPreviewBody = z.object({ area: announcementArea.optional() });

export const encounterBody = z
  .object({ playerId: uuidSchema, otherPlayerId: uuidSchema })
  .refine((v) => v.playerId !== v.otherPlayerId, { message: 'playerId and otherPlayerId must differ' });

/** The game's id of someone met: a uuid, or `citizen:<village uuid>:<number>`. */
export const acquaintanceParams = z.object({
  person: z.string().regex(/^([0-9a-f-]{36}|citizen:[0-9a-f-]{36}:\d{1,7})$/i),
});

export const acquaintanceBody = z.object({ name: z.string().trim().min(1).max(64) });

export const upsertPlayerBody = z.object({
  displayName: z.string().trim().min(2).max(32),
});

// ── NPCs (internal API, game server) ────────────────────────────────────────

export const npcProfileBody = z.object({
  displayName: z.string().trim().min(2).max(32),
  avatarUrl: z.string().trim().url().max(512).nullable().optional(),
  faction: nullableText(64),
  biography: nullableText(2000),
  role: nullableText(64),
});

export const npcCorporationBody = z.object({
  corporationId: uuidSchema,
  rankId: z.number().int().positive().optional(),
});

/** Internal: target a specific corporation (a player may belong to several). */
export const corporationQueryRequired = z.object({ corporationId: uuidSchema });
/** With `corporationId`: one membership; without: a page of them (`limit`/`offset`). */
export const corporationQueryOptional = limitQuery.extend({ corporationId: uuidSchema.optional() });
/** Whose command channel, for a player of several corporations. */
export const radioQuery = z.object({ corporationId: uuidSchema.optional() });

// ── Corporations ────────────────────────────────────────────────────────────

export const corporationIdParams = z.object({ corporationId: uuidSchema });
/** `GET /internal/corporations/:corporationId/roster`: the action each member is checked against. */
export const rosterQuery = z.object({ action: actionSchema });
/** Attach to a holding company (`parentId`), or detach with `null`. */
export const corporationParentBody = z.object({ parentId: uuidSchema.nullable() });
/** Attach the corporation to a political entity (fiscal home), or detach with `null`. */
export const corporationPoliticalBody = z.object({ politicalEntityId: uuidSchema.nullable() });
export const corporationMemberParams = corporationIdParams.extend({ playerId: uuidSchema });
export const corporationRankParams = corporationIdParams.extend({ rankId: z.coerce.number().int().positive() });
export const corporationRequestParams = corporationIdParams.extend({ id: z.coerce.number().int().positive() });

const corporationName = z.string().trim().min(3).max(48);
const corporationTicker = z
  .string()
  .trim()
  .min(2)
  .max(5)
  .regex(/^[A-Za-z0-9]+$/, 'Ticker must be alphanumeric')
  .transform((t) => t.toUpperCase());

export const createCorporationBody = z.object({
  name: corporationName,
  ticker: corporationTicker,
  description: nullableText(2000),
  logoUrl: z.string().trim().url().max(512).nullable().optional(),
  recruitment: z.enum(CORPORATION_RECRUITMENT_MODES).optional(),
});

export const corporationPatchBody = z
  .object({
    name: corporationName.optional(),
    ticker: corporationTicker.optional(),
    description: nullableText(2000),
    logoUrl: z.string().trim().url().max(512).nullable().optional(),
    recruitment: z.enum(CORPORATION_RECRUITMENT_MODES).optional(),
  })
  .refine((v) => Object.keys(v).length > 0, { message: 'At least one field is required' });

export const rankBody = z.object({
  name: z.string().trim().min(1).max(32),
  priority: z.number().int().min(0).max(99),
  permissions: z.array(actionSchema).default([]),
  isDefault: z.boolean().optional(),
});

// Not `rankBody.partial()`: the `permissions` default would turn every patch into a permissions change.
export const rankPatchBody = z
  .object({
    name: z.string().trim().min(1).max(32).optional(),
    priority: z.number().int().min(0).max(99).optional(),
    permissions: z.array(actionSchema).optional(),
    isDefault: z.boolean().optional(),
  })
  .refine((v) => Object.keys(v).length > 0, { message: 'At least one field is required' });

const radioChannelName = z.string().trim().min(1).max(32);
const radioChannelRanks = z.array(z.object({ rankId: z.number().int().positive(), canSpeak: z.boolean().default(true) })).max(100);

export const radioChannelParams = corporationIdParams.extend({ channelId: uuidSchema });
export const radioChannelBody = z.object({ name: radioChannelName, ranks: radioChannelRanks.default([]) });
export const radioChannelPatchBody = z
  .object({ name: radioChannelName.optional(), ranks: radioChannelRanks.optional() })
  .refine((v) => Object.keys(v).length > 0, { message: 'At least one field is required' });

export const memberRankBody = z.object({ rankId: z.number().int().positive() });

export const joinCorporationBody = z.object({ message: z.string().trim().max(500).optional() });

/** Internal: a company of the world, found by its ticker or created without a CEO. */
export const internalWorldCorporationBody = z.object({
  name: corporationName,
  description: nullableText(2000),
  /** What its head is called (« Généralissime »); « CEO » by default. */
  ceoTitle: z.string().trim().min(1).max(32).optional(),
  parentId: uuidSchema.nullable().optional(),
  politicalEntityId: uuidSchema.nullable().optional(),
});
export const corporationTickerParams = z.object({ ticker: corporationTicker });

/** Internal: create a corporation with an explicit CEO (player or NPC). */
export const internalCreateCorporationBody = z.object({
  ceoId: uuidSchema,
  name: corporationName,
  ticker: corporationTicker,
  description: nullableText(2000),
  logoUrl: z.string().trim().url().max(512).nullable().optional(),
  recruitment: z.enum(CORPORATION_RECRUITMENT_MODES).optional(),
});

// ── Groups ──────────────────────────────────────────────────────────────────

export const groupIdParams = z.object({ groupId: uuidSchema });
export const groupMemberParams = groupIdParams.extend({ playerId: uuidSchema });

const groupName = z.string().trim().min(2).max(48);

export const createGroupBody = z.object({
  name: groupName,
  description: nullableText(2000),
  maxMembers: z.number().int().min(GROUP_MIN_MEMBERS).max(GROUP_MAX_MEMBERS).optional(),
});

export const groupPatchBody = z
  .object({
    name: groupName.optional(),
    description: nullableText(2000),
    maxMembers: z.number().int().min(GROUP_MIN_MEMBERS).max(GROUP_MAX_MEMBERS).optional(),
  })
  .refine((v) => Object.keys(v).length > 0, { message: 'At least one field is required' });

export const groupInviteBody = targetPlayerBody;

/** Internal: optional target group on the player's membership lookup. */
export const groupQueryOptional = z.object({ groupId: uuidSchema.optional() });

// ── Politics ────────────────────────────────────────────────────────────────

export const politicalEntityIdParams = z.object({ entityId: uuidSchema });
export const politicalEntityMemberParams = politicalEntityIdParams.extend({ playerId: uuidSchema });
export const politicalOfficeParams = politicalEntityIdParams.extend({ officeId: z.coerce.number().int().positive() });

/** Political directory listing: name substring and optional level filter. */
export const politicsListQuery = searchQuery.extend({
  type: z.enum(POLITICAL_ENTITY_TYPES).optional(),
});

const politicalName = z.string().trim().min(3).max(64);

export const createPoliticalEntityBody = z.object({
  type: z.enum(POLITICAL_ENTITY_TYPES),
  name: politicalName,
  description: nullableText(2000),
  bannerUrl: z.string().trim().url().max(512).nullable().optional(),
});

export const politicalEntityPatchBody = z
  .object({
    name: politicalName.optional(),
    description: nullableText(2000),
    bannerUrl: z.string().trim().url().max(512).nullable().optional(),
  })
  .refine((v) => Object.keys(v).length > 0, { message: 'At least one field is required' });

/** Attach to a higher-level entity (`parentId`), or detach with `null`. */
export const politicalParentBody = z.object({ parentId: uuidSchema.nullable() });

export const politicalMemberBody = z.object({
  playerId: uuidSchema,
  officeId: z.number().int().positive().optional(),
});

export const politicalMemberOfficeBody = z.object({ officeId: z.number().int().positive() });

export const politicalOfficeBody = z.object({
  name: z.string().trim().min(1).max(48),
  priority: z.number().int().min(0).max(99),
  permissions: z.array(actionSchema).default([]),
  isDefault: z.boolean().optional(),
});

// Not `politicalOfficeBody.partial()`: the `permissions` default would turn every patch into a permissions change.
export const politicalOfficePatchBody = z
  .object({
    name: z.string().trim().min(1).max(48).optional(),
    priority: z.number().int().min(0).max(99).optional(),
    permissions: z.array(actionSchema).optional(),
    isDefault: z.boolean().optional(),
  })
  .refine((v) => Object.keys(v).length > 0, { message: 'At least one field is required' });

/** The offices of a power that has its own titles: one head (every permission), one default office, unique names. */
export const politicalOfficesTemplate = z
  .array(
    z.object({
      name: z.string().trim().min(1).max(48),
      priority: z.number().int().min(0).max(100).default(0),
      permissions: z.array(z.enum(POLITICAL_PERMISSIONS)).default([]),
      isHead: z.boolean().default(false),
      isDefault: z.boolean().default(false),
    }),
  )
  .min(2)
  .max(20)
  .refine((l) => l.filter((o) => o.isHead).length === 1, { message: 'Exactly one head office' })
  .refine((l) => l.filter((o) => o.isDefault).length === 1, { message: 'Exactly one default office' })
  .refine((l) => l.every((o) => !(o.isHead && o.isDefault)), { message: 'The head office cannot be the default one' })
  .refine((l) => l.every((o) => o.isHead || o.priority < 100), { message: 'Only the head office has priority 100' })
  .refine((l) => new Set(l.map((o) => o.name)).size === l.length, { message: 'Office names must be unique' })
  .transform((l) => l.map((o) => (o.isHead ? { ...o, priority: 100, permissions: [...POLITICAL_PERMISSIONS] } : o)));

/**
 * Internal: create a political entity with an explicit head (player or NPC), or without one
 * (system/NPC-governed entity, head office left vacant) when `headId` is omitted or null.
 */
export const internalCreatePoliticalEntityBody = createPoliticalEntityBody.extend({
  headId: uuidSchema.nullable().optional(),
});

/** Internal: give an entity those offices. */
export const politicalOfficesBody = z.object({ offices: politicalOfficesTemplate });

/** Internal: exact-match political entity lookup (level, direct parent, exact name). */
export const internalPoliticsListQuery = limitQuery.extend({
  type: z.enum(POLITICAL_ENTITY_TYPES).optional(),
  parentId: uuidSchema.optional(),
  name: z.string().trim().min(1).max(64).optional(),
});

/** The office by id or by title; the default one without. */
export const npcPoliticalBody = z
  .object({
    entityId: uuidSchema,
    officeId: z.number().int().positive().optional(),
    office: z.string().trim().min(1).max(64).optional(),
  })
  .refine((b) => b.officeId === undefined || b.office === undefined, 'officeId or office, not both');

export const npcOnlyBody = z.object({ npcOnly: z.boolean() });

export const politicalQueryRequired = z.object({ entityId: uuidSchema });
/** With `entityId`: one membership; without: a page of them (`limit`/`offset`). */
export const politicalQueryOptional = limitQuery.extend({ entityId: uuidSchema.optional() });

// ── Reputation & moderation ─────────────────────────────────────────────────

export const createReportBody = z.object({
  targetType: z.enum(REPORT_TARGET_TYPES),
  targetId: uuidSchema,
  reason: z.enum(REPORT_REASONS),
  message: z.string().trim().max(1000).optional(),
});

/**
 * An asset as the game's project names it (`res://assets/x/crate.glb`): no line break, no bracket
 * (it is written in a Markdown link), no `..` part.
 */
const assetPathSchema = z
  .string()
  .trim()
  .regex(/^res:\/\/[^\r\n[\]]{1,400}$/, 'An asset path starts with res://')
  .refine((path) => !path.split('/').includes('..'), 'An asset path has no .. part');

export const assetReviewQuery = z.object({ asset: assetPathSchema });

/**
 * An asset review from the Asset TurnTable: a decision (a status) or a comment alone, what the
 * quality check saw, the file's fingerprint and commit, captures, and the Discord ids of the
 * asset's authors (its credit file). A message says something: a status, words or a capture.
 */
export const createAssetReviewBody = z
  .object({
    asset: assetPathSchema,
    status: z.enum(ASSET_STATUSES).optional(),
    comment: z.string().trim().max(1500).optional(),
    issues: z
      .array(
        z.object({
          code: z.string().trim().min(1).max(60),
          severity: z.string().trim().max(20).optional(),
          description: z.string().trim().max(300).optional(),
        }),
      )
      .max(ISSUES_MAX)
      .optional(),
    fingerprint: z.string().regex(/^[0-9a-f]{32}$/).optional(),
    commit: z.string().regex(/^[0-9a-f]{7,40}$/).optional(),
    captures: z.array(z.string().max(6_000_000)).max(CAPTURES_MAX).optional(),
    authors: z.array(z.string().regex(/^\d{15,22}$/)).max(AUTHORS_MAX).optional(),
  })
  .refine(
    (review) => review.status !== undefined || (review.comment ?? '') !== '' || (review.captures ?? []).length > 0,
    'A review says something: a status, a comment or a capture',
  );

/**
 * An in-game bug report, on the QA template: how bad it is, what is wrong, how to get there, what
 * happened and what should have. The four texts together fit one Discord embed (4096 characters). The capture
 * is base64 (about 4/3 of its size); the log is a tail.
 */
export const createBugReportBody = z.object({
  title: z.string().trim().min(3).max(80),
  severity: z.enum(BUG_SEVERITIES).optional(),
  description: z.string().trim().min(1).max(1000),
  steps: z.string().trim().max(1500).optional(),
  actual: z.string().trim().max(700).optional(),
  expected: z.string().trim().max(700).optional(),
  context: z
    .record(z.string().trim().min(1).max(40), z.union([z.string().max(200), z.number(), z.boolean()]))
    .optional(),
  screenshot: z.string().max(6_000_000).optional(),
  extra_screenshots: z.array(z.string().max(6_000_000)).max(EXTRA_SCREENSHOTS_MAX).optional(),
  thread_id: z.string().regex(/^\d{15,22}$/).optional(),
  log: z.string().max(300_000).optional(),
});

export const reportIdParams = z.object({ id: z.coerce.number().int().positive() });

export const reportsQuery = limitQuery.extend({
  status: z.enum(REPORT_STATUSES).optional(),
  escalation: z.enum(ESCALATION_LEVELS).optional(),
  targetPlayerId: uuidSchema.optional(),
});

export const reportStatusBody = z.object({
  status: z.enum(['reviewing', 'resolved', 'dismissed']),
  note: z.string().trim().max(1000).optional(),
});

export const reputationAdjustBody = z.object({
  delta: z.number().int().min(-100).max(100).refine((d) => d !== 0, { message: 'delta must not be 0' }),
  reason: z.string().trim().min(1).max(128),
});

export const sanctionBody = z.object({
  type: z.enum(SANCTION_TYPES),
  reason: z.string().trim().min(1).max(256),
  durationHours: z.number().int().positive().max(24 * 365).nullable().optional(),
});

export const sanctionIdParams = z.object({ id: z.coerce.number().int().positive() });

export const sanctionsQuery = limitQuery.extend({
  playerId: uuidSchema.optional(),
  active: z
    .enum(['true', 'false'])
    .default('true')
    .transform((v) => v === 'true'),
});
