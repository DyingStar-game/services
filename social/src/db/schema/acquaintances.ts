/**
 * Whose name a player knows: the people who introduced themselves to them. Not all have a profile here (a citizen of a
 * village's crowd is no account), so `person` is the game's own id of them, not a foreign key.
 */
import { pgTable, primaryKey, timestamp, uuid, varchar } from 'drizzle-orm/pg-core';

import { playerProfiles } from './profiles.js';

export const playerAcquaintances = pgTable(
  'player_acquaintances',
  {
    playerId: uuid('player_id')
      .notNull()
      .references(() => playerProfiles.playerId, { onDelete: 'cascade' }),
    /** A player's or an NPC's uuid, or `citizen:<village uuid>:<number>`. */
    person: varchar('person', { length: 80 }).notNull(),
    name: varchar('name', { length: 64 }).notNull(),
    metAt: timestamp('met_at', { withTimezone: true }).notNull().defaultNow(),
  },
  (t) => [primaryKey({ columns: [t.playerId, t.person] })],
);
