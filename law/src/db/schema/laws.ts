/**
 * The laws of the powers, the places they govern, and the offences.
 *
 * Nothing here knows a power by name: a power is an opaque id (a political entity of Social), a place
 * an opaque id too (a village of the game).
 */
import { sql } from 'drizzle-orm';
import { bigint, check, index, integer, jsonb, pgTable, text, timestamp, unique, uuid, type AnyPgColumn } from 'drizzle-orm/pg-core';

import type { Detection, LawKind, Sanction } from '../../kinds.js';

/** A text in the languages of the game. */
export interface LocalizedText {
  en: string;
  fr: string;
}

const at = (name: string) => timestamp(name, { withTimezone: true });

/** Which power governs a place. A place nobody governs has no law. */
export const jurisdictions = pgTable('jurisdictions', {
  placeId: uuid('place_id').primaryKey(),
  authorityId: uuid('authority_id').notNull(),
  name: text('name').notNull(),
  updatedAt: at('updated_at').notNull().defaultNow(),
});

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
    /** One place of the power, or null: everywhere it governs. */
    placeId: uuid('place_id'),
    kind: text('kind').$type<LawKind>().notNull(),
    /** Who may note an offence; what is seen otherwise is tolerated. */
    detections: jsonb('detections').$type<Detection[]>().notNull(),
    /** How long (minutes) one has to put things right before the offence counts. */
    graceMinutes: integer('grace_minutes').notNull().default(0),
    sanctions: jsonb('sanctions').$type<Sanction[]>().notNull(),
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
    index('laws_authority_kind_idx').on(t.authorityId, t.kind),
    check('laws_grace_positive', sql`${t.graceMinutes} >= 0`),
  ],
);

export type Law = typeof laws.$inferSelect;

export const OFFENCE_STATUSES = ['open', 'settled', 'dropped'] as const;
export type OffenceStatus = (typeof OFFENCE_STATUSES)[number];

/** What a player did against a law. `sanctions` is a copy: a later amendment changes nothing here. */
export const offences = pgTable(
  'offences',
  {
    id: uuid('id').primaryKey().defaultRandom(),
    /** The reporter's key: the same fact reported twice is one offence. */
    key: text('key').notNull().unique(),
    lawId: uuid('law_id').notNull().references(() => laws.id),
    authorityId: uuid('authority_id').notNull(),
    placeId: uuid('place_id').notNull(),
    kind: text('kind').$type<LawKind>().notNull(),
    playerId: uuid('player_id').notNull(),
    detection: text('detection').$type<Detection>().notNull(),
    /** The thing concerned (a vehicle, a damaged object). */
    objectId: uuid('object_id'),
    sanctions: jsonb('sanctions').$type<Sanction[]>().notNull(),
    /** What the act cost the power, for a fine of `cost`. */
    cost: bigint('cost', { mode: 'number' }).notNull().default(0),
    details: jsonb('details').$type<Record<string, unknown>>().notNull().default({}),
    occurredAt: at('occurred_at').notNull(),
    /** When it counts: until then it can be put right. */
    dueAt: at('due_at').notNull(),
    status: text('status').$type<OffenceStatus>().notNull().default('open'),
    /** What will be debited, written before the money moves so that a retry asks the same. */
    finePlanned: bigint('fine_planned', { mode: 'number' }),
    fineDebited: bigint('fine_debited', { mode: 'number' }),
    standingLost: integer('standing_lost'),
    /** A settlement holds the row until then; after it, another may try again. */
    claimedUntil: at('claimed_until'),
    closedAt: at('closed_at'),
    createdAt: at('created_at').notNull().defaultNow(),
  },
  (t) => [
    index('offences_player_idx').on(t.playerId, t.occurredAt.desc()),
    index('offences_due_idx').on(t.dueAt).where(sql`${t.status} = 'open'`),
    index('offences_object_idx').on(t.objectId).where(sql`${t.status} = 'open'`),
    check('offences_status_valid', sql`${t.status} in ('open','settled','dropped')`),
  ],
);

export type Offence = typeof offences.$inferSelect;
