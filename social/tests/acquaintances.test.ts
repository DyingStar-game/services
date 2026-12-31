/** Whose name a player knows: kept, told again, their own only; a citizen of a crowd has no profile and is kept too. */
import type { AddressInfo } from 'net';
import type { Server } from 'http';
import { eq } from 'drizzle-orm';
import express from 'express';
import { afterAll, beforeAll, expect, it, vi } from 'vitest';

vi.mock('../src/db/connection.js', async () => (await import('./helpers/testDb.js')).createTestDb());

const { meRoutes } = await import('../src/routes/me.routes.js');
const { errorHandler } = await import('../src/middleware/errorHandler.js');
const { db } = await import('../src/db/connection.js');
const { playerAcquaintances } = await import('../src/db/schema/index.js');
const { MOST } = await import('../src/services/acquaintances.service.js');

const ANNA = '1a8b7c6d-5e4f-4a3b-b2c1-0d9e8f7a6b11';
const BOB = '1a8b7c6d-5e4f-4a3b-b2c1-0d9e8f7a6b12';
const KARIM = 'citizen:4d4cd92f-75c1-49d7-9aa9-462b4b486e2f:1976';

let server: Server;
let base: string;

beforeAll(async () => {
  const app = express();
  app.use(express.json());
  app.use((req, _res, next) => {
    const id = req.header('x-test-player') as string;
    req.player = { id, username: `player-${id.slice(-2)}`, roles: [] } as unknown as typeof req.player;
    next();
  }, meRoutes);
  app.use(errorHandler);
  server = await new Promise((resolve) => {
    const s = app.listen(0, () => resolve(s));
  });
  base = `http://127.0.0.1:${(server.address() as AddressInfo).port}/acquaintances`;
});

afterAll(() => {
  server.close();
});

const meet = (player: string, person: string, name: string) =>
  fetch(`${base}/${encodeURIComponent(person)}`, {
    method: 'PUT',
    headers: { 'content-type': 'application/json', 'x-test-player': player },
    body: JSON.stringify({ name }),
  });
const known = async (player: string) => {
  const res = await fetch(base, { headers: { 'x-test-player': player } });
  return ((await res.json()) as { items: { person: string; name: string }[] }).items.map((i) => [i.person, i.name]);
};

it('keeps who gave their name, for the one who heard it', async () => {
  expect(await known(ANNA)).toEqual([]);
  expect((await meet(ANNA, KARIM, 'Karim Okafor')).status).toBe(204);
  expect((await meet(ANNA, BOB, 'Bob')).status).toBe(204);
  expect((await meet(ANNA, BOB, 'Robert')).status).toBe(204);
  expect((await known(ANNA)).sort()).toEqual([[BOB, 'Robert'], [KARIM, 'Karim Okafor']].sort());
  expect(await known(BOB)).toEqual([]);
});

it('refuses what is nobody', async () => {
  expect((await meet(ANNA, 'citizen:x:1', 'Karim')).status).toBe(400);
  expect((await meet(ANNA, KARIM, ' ')).status).toBe(400);
});

it('forgets the oldest met past the most it keeps, for that player alone', async () => {
  const citizen = (n: number) => `citizen:4d4cd92f-75c1-49d7-9aa9-462b4b486e2f:${n}`;
  await meet(BOB, KARIM, 'Karim');
  await db.delete(playerAcquaintances).where(eq(playerAcquaintances.playerId, ANNA));
  await db
    .insert(playerAcquaintances)
    .values(Array.from({ length: MOST }, (_, n) => ({ playerId: ANNA, person: citizen(n), name: `C${n}`, metAt: new Date(1e12 + n) })));
  expect((await meet(ANNA, BOB, 'Bob')).status).toBe(204);
  const people = (await db.select().from(playerAcquaintances).where(eq(playerAcquaintances.playerId, ANNA))).map((a) => a.person);
  expect(people).toHaveLength(MOST);
  expect(people).toContain(BOB);
  expect(people).not.toContain(citizen(0));
  expect(people).toContain(citizen(1));
  expect(await known(BOB)).toEqual([[KARIM, 'Karim']]);
});
