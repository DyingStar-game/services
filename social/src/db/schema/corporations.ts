/**
 * Corporations: identity, ranks with permissions, members, join requests and internal journal.
 * A player or NPC may belong to several corporations, and a corporation may be a subsidiary
 * of another (a holding company and its subsidiaries) via `parentId`.
 */
import { sql } from 'drizzle-orm';
import {
  boolean,
  index,
  integer,
  jsonb,
  pgTable,
  primaryKey,
  text,
  timestamp,
  unique,
  uuid,
  type AnyPgColumn,
} from 'drizzle-orm/pg-core';

import { politicalEntities } from './politics.js';
import { playerProfiles } from './profiles.js';

export const CORPORATION_RECRUITMENT_MODES = ['open', 'apply', 'closed'] as const;
export type CorporationRecruitmentMode = (typeof CORPORATION_RECRUITMENT_MODES)[number];

/** Permissions a rank can grant. The CEO rank implicitly has all of them. */
export const CORPORATION_PERMISSIONS = [
  /** Edit name, ticker, logo, description, recruitment mode. */
  'manage_corporation',
  /** Create, edit and delete ranks. */
  'manage_ranks',
  /** Kick members and change their rank (only below one's own rank). */
  'manage_members',
  /** Invite players. */
  'invite',
  /** Accept or decline applications. */
  'recruit',
  /** Create, edit and delete the corporation's radio channels. */
  'manage_radio',
] as const;
export type CorporationPermission = (typeof CORPORATION_PERMISSIONS)[number];

export const corporations = pgTable(
  'corporations',
  {
    id: uuid('id').primaryKey().defaultRandom(),
    name: text('name').notNull().unique(),
    ticker: text('ticker').notNull().unique(),
    logoUrl: text('logo_url'),
    description: text('description'),
    recruitment: text('recruitment').$type<CorporationRecruitmentMode>().notNull().default('apply'),
    /** Holding company this corporation is a subsidiary of (null = independent). */
    parentId: uuid('parent_id').references((): AnyPgColumn => corporations.id, {
      onDelete: 'set null',
    }),
    /** Political entity (commune, country, …) this corporation is fiscally attached to. */
    politicalEntityId: uuid('political_entity_id').references(() => politicalEntities.id, {
      onDelete: 'set null',
    }),
    /** Null = vacant: a company of the world (ARES's subsidiaries) whose head nobody has met yet. */
    ceoId: uuid('ceo_id').references(() => playerProfiles.playerId, { onDelete: 'set null' }),
    /** Founded by the world, not by a player: only these may be given an NPC as their head. */
    world: boolean('world').notNull().default(false),
    createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
    updatedAt: timestamp('updated_at', { withTimezone: true }).notNull().defaultNow(),
  },
  (t) => [
    index('corporations_parent_idx').on(t.parentId),
    index('corporations_political_entity_idx').on(t.politicalEntityId),
  ],
);

export type Corporation = typeof corporations.$inferSelect;

export const corporationRanks = pgTable(
  'corporation_ranks',
  {
    id: integer('id').primaryKey().generatedAlwaysAsIdentity(),
    corporationId: uuid('corporation_id')
      .notNull()
      .references(() => corporations.id, { onDelete: 'cascade' }),
    name: text('name').notNull(),
    /** Higher wins; a member may only act on ranks strictly below their own. */
    priority: integer('priority').notNull().default(0),
    permissions: text('permissions')
      .array()
      .$type<CorporationPermission[]>()
      .notNull()
      .default(sql`'{}'::text[]`),
    /** Exactly one per corporation; held by the CEO, undeletable, all permissions. */
    isCeo: boolean('is_ceo').notNull().default(false),
    /** Rank given to new members; exactly one per corporation. */
    isDefault: boolean('is_default').notNull().default(false),
  },
  (t) => [unique('corporation_ranks_name_unique').on(t.corporationId, t.name)],
);

export type CorporationRank = typeof corporationRanks.$inferSelect;

export const corporationMembers = pgTable(
  'corporation_members',
  {
    corporationId: uuid('corporation_id')
      .notNull()
      .references(() => corporations.id, { onDelete: 'cascade' }),
    playerId: uuid('player_id')
      .notNull()
      .references(() => playerProfiles.playerId, { onDelete: 'cascade' }),
    rankId: integer('rank_id')
      .notNull()
      .references(() => corporationRanks.id),
    joinedAt: timestamp('joined_at', { withTimezone: true }).notNull().defaultNow(),
  },
  (t) => [
    primaryKey({ columns: [t.corporationId, t.playerId] }),
    index('corporation_members_player_idx').on(t.playerId),
  ],
);

export type CorporationMember = typeof corporationMembers.$inferSelect;

/** Radio channels a corporation made for itself (a service, between services…). */
export const corporationRadioChannels = pgTable(
  'corporation_radio_channels',
  {
    id: uuid('id').primaryKey().defaultRandom(),
    corporationId: uuid('corporation_id')
      .notNull()
      .references(() => corporations.id, { onDelete: 'cascade' }),
    name: text('name').notNull(),
    createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
  },
  (t) => [unique('corporation_radio_channels_name_unique').on(t.corporationId, t.name)],
);

export type CorporationRadioChannel = typeof corporationRadioChannels.$inferSelect;

/** The ranks on a channel: all of them hear it, those that `canSpeak` speak on it. The CEO is on all. */
export const corporationRadioChannelRanks = pgTable(
  'corporation_radio_channel_ranks',
  {
    channelId: uuid('channel_id')
      .notNull()
      .references(() => corporationRadioChannels.id, { onDelete: 'cascade' }),
    rankId: integer('rank_id')
      .notNull()
      .references(() => corporationRanks.id, { onDelete: 'cascade' }),
    canSpeak: boolean('can_speak').notNull().default(true),
  },
  (t) => [primaryKey({ columns: [t.channelId, t.rankId] })],
);

export const CORPORATION_REQUEST_KINDS = ['invitation', 'application'] as const;
export type CorporationRequestKind = (typeof CORPORATION_REQUEST_KINDS)[number];

/** Pending invitations (corporation → player) and applications (player → corporation). */
export const corporationJoinRequests = pgTable(
  'corporation_join_requests',
  {
    id: integer('id').primaryKey().generatedAlwaysAsIdentity(),
    corporationId: uuid('corporation_id')
      .notNull()
      .references(() => corporations.id, { onDelete: 'cascade' }),
    playerId: uuid('player_id')
      .notNull()
      .references(() => playerProfiles.playerId, { onDelete: 'cascade' }),
    kind: text('kind').$type<CorporationRequestKind>().notNull(),
    message: text('message'),
    /** Inviting member for invitations; null for applications. */
    createdBy: uuid('created_by').references(() => playerProfiles.playerId, { onDelete: 'set null' }),
    createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
  },
  (t) => [unique('corporation_join_requests_pair_unique').on(t.corporationId, t.playerId)],
);

export type CorporationJoinRequest = typeof corporationJoinRequests.$inferSelect;

export const corporationActivity = pgTable(
  'corporation_activity',
  {
    id: integer('id').primaryKey().generatedAlwaysAsIdentity(),
    corporationId: uuid('corporation_id')
      .notNull()
      .references(() => corporations.id, { onDelete: 'cascade' }),
    actorId: uuid('actor_id').references(() => playerProfiles.playerId, { onDelete: 'set null' }),
    type: text('type').notNull(),
    details: jsonb('details').$type<Record<string, unknown>>(),
    createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
  },
  (t) => [index('corporation_activity_corporation_created_idx').on(t.corporationId, t.createdAt.desc())],
);

export type CorporationActivityEntry = typeof corporationActivity.$inferSelect;