/**
 * The places the powers govern, their laws and authorizations, and the offences.
 *
 * Nothing here knows a power by name: a power is an opaque id (a political entity of Social), a place
 * an opaque id too (a village of the game).
 */
import { sql } from 'drizzle-orm';
import { bigint, boolean, check, doublePrecision, index, integer, jsonb, pgTable, text, timestamp, unique, uuid, type AnyPgColumn } from 'drizzle-orm/pg-core';

import type { ActCode, Detection, Subject } from '../../catalogue.js';
import type { Condition, Exemption, Measures, Sanction, Scope } from '../../rules.js';

/** A text by language code (`LANGUAGES`); one not translated yet is missing. */
export type LocalizedText = Record<string, string>;

const at = (name: string) => timestamp(name, { withTimezone: true });

/**
 * The powers and who is above whom, as Social knows them (commune, country, federation...). Refreshed as a
 * whole; the laws of a power apply in all the places below it.
 */
export const powers = pgTable('powers', {
  id: uuid('id').primaryKey(),
  name: text('name').notNull(),
  /** Social's level: commune, agglomeration, department, region, country, federation. */
  level: text('level').notNull(),
  parentId: uuid('parent_id'),
});

export type Power = typeof powers.$inferSelect;

/**
 * The points of interest of the powers that have a width, copied from the inventory: what laws can name as a
 * zone. Metres from the centre of the body `scene` names, in its own frame.
 */
export const zones = pgTable('zones', {
  id: uuid('id').primaryKey(),
  ownerId: uuid('owner_id').notNull(),
  name: text('name').notNull(),
  scene: text('scene').notNull(),
  x: doublePrecision('x').notNull(),
  y: doublePrecision('y').notNull(),
  z: doublePrecision('z').notNull(),
  radiusM: doublePrecision('radius_m').notNull(),
  /** The object of the game it stands for (a village, its depot); null: a circle on the ground. */
  objectId: uuid('object_id'),
  /** Drawn for the laws, by this service: it may be moved or removed from here. */
  drawn: boolean('drawn').notNull(),
});

export type Zone = typeof zones.$inferSelect;

/** Which power governs a place. A place nobody governs has no law. */
export const jurisdictions = pgTable(
  'jurisdictions',
  {
    placeId: uuid('place_id').primaryKey(),
    name: text('name').notNull(),
    authorityId: uuid('authority_id').notNull(),
    authorityName: text('authority_name').notNull(),
    /** The place's own power, the lowest one (its commune). Null: `authorityId` governs it directly. */
    localId: uuid('local_id'),
    updatedAt: at('updated_at').notNull().defaultNow(),
  },
  (t) => [index('jurisdictions_authority_idx').on(t.authorityId)],
);

/**
 * One version of a law. Its rules never change once written: an amendment ends this version and starts
 * another one (`lineId` ties them), so what applied on a given day can always be read.
 */
export const laws = pgTable(
  'laws',
  {
    id: uuid('id').primaryKey().defaultRandom(),
    /** The same for every version of a law. */
    lineId: uuid('line_id').notNull(),
    version: integer('version').notNull().default(1),
    authorityId: uuid('authority_id').notNull(),
    scope: jsonb('scope').$type<Scope>().notNull(),
    act: text('act').$type<ActCode>().notNull(),
    /** Who it bears on: the players, the simulated citizens, or both. */
    subjects: jsonb('subjects').$type<Subject[]>().notNull().default(['player']),
    /** All of them must be met for the act to be an offence. */
    conditions: jsonb('conditions').$type<Condition[]>().notNull(),
    /** One is enough to be spared. */
    exemptions: jsonb('exemptions').$type<Exemption[]>().notNull(),
    /** Who may note an offence; what is seen otherwise is tolerated. */
    detections: jsonb('detections').$type<Detection[]>().notNull(),
    /** How long (minutes) one has to put things right before the offence counts. */
    graceMinutes: integer('grace_minutes').notNull(),
    /** What the first offence costs, then the second... the last stands for all that follow. */
    steps: jsonb('steps').$type<Sanction[][]>().notNull(),
    /** How long (days) an offence is remembered to tell a second one from a first. */
    memoryDays: integer('memory_days').notNull(),
    /** Off: a trial. Offences are recorded, nobody is told and nothing is taken. */
    enforced: boolean('enforced').notNull(),
    title: jsonb('title').$type<LocalizedText>().notNull(),
    description: jsonb('description').$type<LocalizedText>().notNull(),
    startsAt: at('starts_at').notNull(),
    /** Null: until repealed. */
    endsAt: at('ends_at'),
    supersededBy: uuid('superseded_by').references((): AnyPgColumn => laws.id),
    createdBy: uuid('created_by').notNull(),
    createdAt: at('created_at').notNull().defaultNow(),
    repealedBy: uuid('repealed_by'),
  },
  (t) => [
    unique('laws_line_version_unique').on(t.lineId, t.version),
    index('laws_authority_act_idx').on(t.authorityId, t.act),
  ],
);

export type Law = typeof laws.$inferSelect;

/**
 * Who an authorisation is given to: one person (a player or a simulated citizen), a corporation, the citizens
 * of a power, whoever holds an office of this name in the power or below it, or every simulated citizen.
 */
export const HOLDER_TYPES = ['player', 'corporation', 'power', 'office', 'npcs'] as const;
export type HolderType = (typeof HOLDER_TYPES)[number];

/** An authorisation a power gives. */
export const authorizations = pgTable(
  'authorizations',
  {
    id: uuid('id').primaryKey().defaultRandom(),
    authorityId: uuid('authority_id').notNull(),
    /** What the laws call it. */
    code: text('code').notNull(),
    holderType: text('holder_type').$type<HolderType>().notNull(),
    /** The player, the corporation or the power. */
    holderId: uuid('holder_id'),
    /** The office. */
    holderName: text('holder_name'),
    note: text('note').notNull().default(''),
    startsAt: at('starts_at').notNull(),
    endsAt: at('ends_at'),
    createdBy: uuid('created_by').notNull(),
    createdAt: at('created_at').notNull().defaultNow(),
    revokedBy: uuid('revoked_by'),
  },
  (t) => [index('authorizations_holder_idx').on(t.holderId, t.authorityId, t.code)],
);

export type Authorization = typeof authorizations.$inferSelect;

/** `observed`: what a law on trial would have punished. */
export const OFFENCE_STATUSES = ['open', 'settled', 'observed', 'dropped', 'pardoned'] as const;
export type OffenceStatus = (typeof OFFENCE_STATUSES)[number];

/** What a player did against a law. What it costs is written here: a later amendment changes nothing. */
export const offences = pgTable(
  'offences',
  {
    id: uuid('id').primaryKey().defaultRandom(),
    /** The reporter's key of the fact: reported twice, it is one offence to a law. */
    key: text('key').notNull(),
    lawId: uuid('law_id').notNull().references(() => laws.id),
    lineId: uuid('line_id').notNull(),
    authorityId: uuid('authority_id').notNull(),
    placeId: uuid('place_id').notNull(),
    placeName: text('place_name').notNull(),
    act: text('act').$type<ActCode>().notNull(),
    playerId: uuid('player_id').notNull(),
    detection: text('detection').$type<Detection>().notNull(),
    /** The thing concerned: a vehicle, a damaged object, the player themself. */
    objectId: uuid('object_id'),
    measures: jsonb('measures').$type<Measures>().notNull(),
    /** Which one it is for this player and this law, from 1, within the law's memory. */
    repeat: integer('repeat').notNull(),
    enforced: boolean('enforced').notNull(),
    sanctions: jsonb('sanctions').$type<Sanction[]>().notNull(),
    fineDue: bigint('fine_due', { mode: 'number' }).notNull(),
    /** For an act that does good. */
    rewardDue: bigint('reward_due', { mode: 'number' }).notNull().default(0),
    rewardPaid: bigint('reward_paid', { mode: 'number' }),
    occurredAt: at('occurred_at').notNull(),
    /** When it counts: until then it can be put right. */
    dueAt: at('due_at').notNull(),
    status: text('status').$type<OffenceStatus>().notNull().default('open'),
    /** What will be debited, written before the money moves so that a retry asks the same. */
    finePlanned: bigint('fine_planned', { mode: 'number' }),
    fineDebited: bigint('fine_debited', { mode: 'number' }),
    /** Points lost, by domain. */
    standingLost: jsonb('standing_lost').$type<Record<string, number>>(),
    /** A settlement holds the row until then; after it, another may try again. */
    claimedUntil: at('claimed_until'),
    closedAt: at('closed_at'),
    pardonedBy: uuid('pardoned_by'),
    createdAt: at('created_at').notNull().defaultNow(),
  },
  (t) => [
    unique('offences_key_line_unique').on(t.key, t.lineId),
    index('offences_player_idx').on(t.playerId, t.occurredAt.desc()),
    index('offences_line_idx').on(t.lineId, t.occurredAt.desc()),
    index('offences_due_idx').on(t.dueAt).where(sql`${t.status} = 'open'`),
    index('offences_object_idx').on(t.objectId).where(sql`${t.status} = 'open'`),
    check('offences_status_valid', sql`${t.status} in ('open','settled','observed','dropped','pardoned')`),
  ],
);

export type Offence = typeof offences.$inferSelect;
