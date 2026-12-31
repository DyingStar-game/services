/** A treasury funds another: what one gets the other gives, once, and never more than it has. */
import type { Server } from 'http';
import express from 'express';
import { afterAll, beforeAll, beforeEach, expect, it, vi } from 'vitest';

vi.mock('../src/db/connection.js', async () => (await import('./helpers/testDb.js')).createTestDb());
vi.mock('../src/middleware/auth.js', async (original) => ({
  ...(await original<typeof import('../src/middleware/auth.js')>()),
  requireServiceRole: () => (_req: unknown, _res: unknown, next: () => void) => next(),
  requireService: () => ({ clientId: 'svc-test', subject: '', roles: [] }),
}));

const { db } = await import('../src/db/connection.js');
const { accounts, transactions } = await import('../src/db/schema/index.js');
const { internalRoutes } = await import('../src/routes/internal.routes.js');
const { creditAccount } = await import('../src/services/transactions.service.js');
const { ensurePoliticalAccount } = await import('../src/services/accounts.service.js');

const id = (n: number) => `aaaaaaaa-aaaa-4aaa-8aaa-00000000000${n}`;
const [POWER, VILLAGE, COMPANY] = [1, 2, 3].map(id);
let server: Server;
let base = '';

beforeAll(async () => {
  const app = express().use(express.json(), internalRoutes);
  app.use((err: { status?: number; code?: string }, _req: express.Request, res: express.Response, _next: express.NextFunction) => {
    res.status(err.status ?? 500).json({ error: err.code });
  });
  await new Promise<void>((done) => (server = app.listen(0, done)));
  base = `http://127.0.0.1:${(server.address() as { port: number }).port}`;
});
afterAll(() => void server.close());
beforeEach(async () => {
  await db.delete(transactions);
  await db.delete(accounts);
  await creditAccount((await ensurePoliticalAccount(POWER)).id, 1000);
});

const send = async (body: unknown) => {
  const res = await fetch(`${base}/politics/${POWER}/wallet/transfer`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(body),
  });
  return { status: res.status, body: await res.json() };
};
const balances = async () =>
  Object.fromEntries((await db.select().from(accounts)).map((a) => [a.holderId, Number(a.balance)]));

it('moves the money to a village or a company, creating none', async () => {
  const sent = await send({ to: { type: 'political', id: VILLAGE }, amount: 300, externalId: 'k1' });
  expect(sent).toMatchObject({ status: 201, body: { amount: 300, taxAmount: 0, fromBalance: 700, toBalance: 300 } });
  await send({ to: { type: 'corporation', id: COMPANY }, amount: 200 });
  expect(await balances()).toEqual({ [POWER]: 500, [VILLAGE]: 300, [COMPANY]: 200 });
  expect((await send({ to: { type: 'political', id: VILLAGE }, amount: 300, externalId: 'k1' })).body.error).toBe('DUPLICATE_EXTERNAL_ID');
});

it('refuses more than there is, a person, and itself', async () => {
  expect((await send({ to: { type: 'political', id: VILLAGE }, amount: 1001 })).status).toBe(409);
  expect((await send({ to: { type: 'player', id: VILLAGE }, amount: 1 })).status).toBe(400);
  expect((await send({ to: { type: 'political', id: POWER }, amount: 1 })).status).toBe(400);
  expect((await balances())[POWER]).toBe(1000);
});
