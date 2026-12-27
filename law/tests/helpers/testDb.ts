/**
 * The database of the tests, standing in for `src/db/connection.ts`: PostgreSQL in memory (PGlite), or a
 * real throwaway one when `TEST_DATABASE_URL` is set. The latter is **wiped**; only it has several
 * connections, so only it proves that two sweeps do not settle the same offence.
 */
import { PGlite } from '@electric-sql/pglite';
import { drizzle as drizzlePg } from 'drizzle-orm/node-postgres';
import { migrate as migratePg } from 'drizzle-orm/node-postgres/migrator';
import { drizzle } from 'drizzle-orm/pglite';
import { migrate } from 'drizzle-orm/pglite/migrator';
import pg from 'pg';

import * as schema from '../../src/db/schema/index.js';

const migrationsFolder = './drizzle';

export async function createTestDb() {
  const url = process.env.TEST_DATABASE_URL;
  if (url) {
    const pool = new pg.Pool({ connectionString: url });
    const db = drizzlePg({ client: pool, schema });
    await migratePg(db, { migrationsFolder });
    return { db, pool, testConnection: async () => true };
  }
  const client = new PGlite();
  const db = drizzle({ client, schema });
  await migrate(db, { migrationsFolder });
  return { db, pool: client, testConnection: async () => true };
}
