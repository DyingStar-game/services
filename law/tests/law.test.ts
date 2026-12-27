/**
 * The whole service through its HTTP API, on an in-memory PostgreSQL.
 */
import type { Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import { eq, sql } from 'drizzle-orm';
import { afterAll, beforeAll, beforeEach, expect, test, vi } from 'vitest';

vi.hoisted(() => {
  Object.assign(process.env, {
    NODE_ENV: 'test',
    DATABASE_URL: 'postgres://unused',
    ECONOMY_API_URL: 'http://economy.test',
    SOCIAL_API_URL: 'http://social.test',
    ECONOMY_INTERNAL_API_KEY: 'k',
    SOCIAL_INTERNAL_API_KEY: 'k',
    SERVICE_CLIENT_SECRET: '',
    INTERNAL_API_KEY: 'internal',
    INTERNAL_DEV_BYPASS: 'true',
    AUTH_DEV_BYPASS: 'true',
    LAW_MAX_FINE: '10000',
  });
});
vi.mock('../src/db/connection.js', async () => (await import('./helpers/testDb.js')).createTestDb());

const { createApp } = await import('../src/app.js');
const { db } = await import('../src/db/connection.js');
const { offences } = await import('../src/db/schema/index.js');
const { settleDue } = await import('../src/services/offences.service.js');
const { Upstreams } = await import('./helpers/upstreams.js');

const id = (n: number) => `00000000-0000-4000-8000-${String(n).padStart(12, '0')}`;
const POWER = id(1);
const VILLAGE = id(2);
const OTHER_VILLAGE = id(3);
const NOWHERE = id(4);
const PLAYER = id(5);
const NARRATOR = id(6);
const TRUCK = id(7);

let server: Server;
let base: string;
let up: InstanceType<typeof Upstreams>;

async function request(method: string, path: string, body?: unknown, headers: Record<string, string> = {}) {
  const res = await fetch(`${base}/api${path}`, {
    method,
    headers: { 'Content-Type': 'application/json', ...headers },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  return { status: res.status, body: await res.json() };
}
const game = (method: string, path: string, body?: unknown) =>
  request(method, `/internal${path}`, body, { 'X-Internal-Key': 'internal' });
const narrator = (method: string, path: string, body?: unknown) =>
  request(method, `/admin${path}`, body, { 'X-Player-Id': NARRATOR, 'X-Player-Roles': 'law-editor' });

const text = (en: string) => ({ en, fr: `${en} (fr)` });
const parking = (over: object = {}) => ({
  authorityId: POWER,
  kind: 'parking',
  detections: ['auto'],
  graceMinutes: 10,
  sanctions: [{ type: 'fine', amount: 500 }],
  title: text('No parking'),
  description: text('Do not block the depot'),
  ...over,
});
const damage = (over: object = {}) =>
  parking({ kind: 'damage', graceMinutes: 0, sanctions: [{ type: 'fine', amount: 'cost' }], ...over });

async function write(law: object) {
  const res = await narrator('POST', '/laws', law);
  expect(res.status, JSON.stringify(res.body)).toBe(201);
  return res.body;
}
let facts = 0;
const see = async (over: object = {}) =>
  (
    await game('POST', '/offences', {
      key: `fact:${++facts}`,
      kind: 'parking',
      placeId: VILLAGE,
      playerId: PLAYER,
      detection: 'auto',
      occurredAt: new Date().toISOString(),
      objectId: TRUCK,
      ...over,
    })
  ).body;
const stored = async (offenceId: string) => (await db.select().from(offences).where(eq(offences.id, offenceId)))[0];
/** The grace is over, and no other sweep holds the offences. */
const later = () => db.update(offences).set({ dueAt: new Date(Date.now() - 1000), claimedUntil: null });

beforeAll(async () => {
  server = await new Promise<Server>((resolve) => {
    const s = createApp().listen(0, () => resolve(s));
  });
  base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
});
afterAll(() => server.close());
beforeEach(async () => {
  await db.execute(sql`truncate laws, offences, jurisdictions cascade`);
  up?.uninstall();
  up = new Upstreams();
  up.install();
  up.balances.set(PLAYER, 2000);
  for (const place of [VILLAGE, OTHER_VILLAGE]) {
    expect((await game('PUT', `/jurisdictions/${place}`, { authorityId: POWER, name: 'Village' })).status).toBe(200);
  }
});

test('no law, no offence', async () => {
  expect(await see()).toEqual({ offence: null, reason: 'no_law' });
  expect(await see({ placeId: NOWHERE })).toEqual({ offence: null, reason: 'no_jurisdiction' });
});

test('a law announced for later, or repealed, forbids nothing', async () => {
  const law = await write(parking({ startsAt: new Date(Date.now() + 3_600_000).toISOString() }));
  expect((await see()).reason).toBe('no_law');
  await narrator('POST', `/laws/${law.id}/repeal`);
  expect((await game('GET', `/laws?placeId=${VILLAGE}`)).body.items).toEqual([]);

  const now = await write(parking());
  await narrator('POST', `/laws/${now.id}/repeal`);
  expect((await see()).reason).toBe('no_law');
});

test('a law never reaches back before it was written', async () => {
  await write(parking());
  expect((await see({ occurredAt: new Date(Date.now() - 60_000).toISOString() })).reason).toBe('no_law');
  const past = await narrator('POST', '/laws', parking({ startsAt: new Date(Date.now() - 60_000).toISOString() }));
  expect(past).toMatchObject({ status: 422, body: { error: 'LAW_STARTS_IN_PAST' } });
});

test('what only the guards may note is tolerated by the cameras', async () => {
  await write(parking({ detections: ['guard'] }));
  expect((await see()).reason).toBe('tolerated');
  expect((await see({ detection: 'guard' })).offence.status).toBe('open');
});

test('the law of a place comes before the law of the whole power', async () => {
  await write(parking({ placeId: VILLAGE, sanctions: [{ type: 'fine', amount: 50 }] }));
  await write(parking());
  expect((await see()).offence.sanctions).toEqual([{ type: 'fine', amount: 50 }]);
  expect((await see({ placeId: OTHER_VILLAGE })).offence.sanctions).toEqual([{ type: 'fine', amount: 500 }]);
});

test('parking: warned, then fined once the grace is over', async () => {
  await write(parking());
  const { offence } = await see();
  expect(up.notifications).toMatchObject([{ type: 'law.warning', data: { minutes: 10, fine: 500, place: 'Village' } }]);
  expect(await settleDue()).toEqual({ settled: 0, failed: 0 });
  expect(up.balances.get(PLAYER)).toBe(2000);

  await later();
  expect(await settleDue()).toEqual({ settled: 1, failed: 0 });
  expect(up.balances.get(PLAYER)).toBe(1500);
  expect(up.treasuries.get(POWER)).toBe(500);
  expect(up.standing).toEqual([]);
  expect(await stored(offence.id)).toMatchObject({ status: 'settled', fineDebited: 500, standingLost: 0 });
  expect(up.notifications[1]).toMatchObject({ type: 'law.fine', data: { amount: 500, unpaid: 0 } });

  await later();
  expect(await settleDue()).toEqual({ settled: 0, failed: 0 });
});

test('parking: leaving in time costs nothing, leaving late does', async () => {
  await write(parking());
  const { offence } = await see();
  expect((await game('POST', '/offences/cleared', { kind: 'parking', objectId: TRUCK })).body).toEqual({ dropped: 1 });
  expect((await stored(offence.id)).status).toBe('dropped');

  await see();
  await later();
  expect((await game('POST', '/offences/cleared', { kind: 'parking', objectId: TRUCK })).body).toEqual({ dropped: 0 });
  await settleDue();
  expect(up.balances.get(PLAYER)).toBe(1500);
});

test('the same fact twice is one offence and one warning', async () => {
  await write(parking());
  const first = await see({ key: 'same' });
  const second = await see({ key: 'same' });
  expect(second.offence.id).toBe(first.offence.id);
  expect(up.notifications).toHaveLength(1);
});

test('damage costs what the repair cost, up to the ceiling', async () => {
  await write(damage());
  await see({ kind: 'damage', cost: 700 });
  await settleDue();
  expect(up.balances.get(PLAYER)).toBe(1300);

  up.balances.set(PLAYER, 50_000);
  await see({ kind: 'damage', cost: 40_000 });
  await settleDue();
  expect(up.balances.get(PLAYER)).toBe(40_000);
});

test('what cannot be paid is lost as standing, with what the law asks for', async () => {
  up.balances.set(PLAYER, 120);
  await write(parking({ graceMinutes: 0, sanctions: [{ type: 'fine', amount: 500 }, { type: 'standing', domain: 'transport', points: 2 }] }));
  const { offence } = await see();
  await settleDue();
  expect(up.balances.get(PLAYER)).toBe(0);
  expect(up.treasuries.get(POWER)).toBe(120);
  // 380 unpaid at 100 a point.
  expect(up.standing).toEqual([
    { playerId: PLAYER, domain: 'transport', amount: -2 },
    { playerId: PLAYER, domain: 'divers', amount: -4 },
  ]);
  expect(await stored(offence.id)).toMatchObject({ fineDebited: 120, standingLost: 6 });
});

test('an empty account moves no money', async () => {
  up.balances.set(PLAYER, 0);
  await write(parking({ graceMinutes: 0 }));
  await see();
  await settleDue();
  expect(up.treasuries.get(POWER)).toBeUndefined();
  expect(up.standing).toEqual([{ playerId: PLAYER, domain: 'divers', amount: -5 }]);
});

test.each([
  ['the treasury fails after the debit', 'broken', '/wallet/credit'],
  ['the answer to the debit is lost', 'lostAnswers', '/wallet/debit'],
] as const)('%s: tried again, paid once', async (_name, how, path) => {
  await write(parking({ graceMinutes: 0 }));
  await see();
  up[how] = [path];
  expect(await settleDue()).toEqual({ settled: 0, failed: 1 });
  expect(up.balances.get(PLAYER)).toBe(1500);
  // Held for a while: an immediate sweep does not touch it.
  up[how] = [];
  expect(await settleDue()).toEqual({ settled: 0, failed: 0 });

  await later();
  expect(await settleDue()).toEqual({ settled: 1, failed: 0 });
  expect(up.balances.get(PLAYER)).toBe(1500);
  expect(up.treasuries.get(POWER)).toBe(500);
  expect(up.standing).toEqual([]);
});

test('two sweeps at once settle an offence once', async () => {
  await write(parking({ graceMinutes: 0, sanctions: [{ type: 'standing', domain: 'transport', points: 1 }] }));
  await see();
  await Promise.all([settleDue(), settleDue()]);
  expect(up.standing).toHaveLength(1);
});

test('a lost message does not undo a fine', async () => {
  await write(parking());
  up.broken = ['/notifications'];
  await see();
  await later();
  expect(await settleDue()).toEqual({ settled: 1, failed: 0 });
});

test('an amendment is a new version, and spares what was done before', async () => {
  const law = await write(parking());
  await see();
  const amended = await narrator('PATCH', `/laws/${law.id}`, { sanctions: [{ type: 'fine', amount: 900 }] });
  expect(amended.body).toMatchObject({ version: 2, lineId: law.lineId, graceMinutes: 10 });
  expect(await narrator('PATCH', `/laws/${law.id}`, { graceMinutes: 1 })).toMatchObject({ status: 409 });
  expect((await narrator('GET', `/laws?lineId=${law.lineId}`)).body.total).toBe(2);
  expect((await see()).offence.sanctions).toEqual([{ type: 'fine', amount: 900 }]);

  await later();
  await settleDue();
  expect(up.balances.get(PLAYER)).toBe(2000 - 500 - 900);
});

test('an amendment for later leaves the law in force until then', async () => {
  const law = await write(parking());
  const startsAt = new Date(Date.now() + 3_600_000).toISOString();
  await narrator('PATCH', `/laws/${law.id}`, { startsAt, sanctions: [{ type: 'fine', amount: 900 }] });
  expect((await see()).offence.sanctions).toEqual([{ type: 'fine', amount: 500 }]);
  expect((await game('GET', `/laws?placeId=${VILLAGE}`)).body.items).toHaveLength(2);
});

test.each([
  ['an unknown act', { kind: 'breathing' }, 400],
  ['no sanction', { sanctions: [] }, 400],
  ['an unknown sanction', { sanctions: [{ type: 'exile' }] }, 400],
  ['a missing language', { title: { en: 'x' } }, 400],
  ['a fine above the ceiling', { sanctions: [{ type: 'fine', amount: 10_001 }] }, 422],
  ['an end before its start', { endsAt: new Date(0).toISOString() }, 422],
])('refuses a law with %s', async (_name, over, status) => {
  expect((await narrator('POST', '/laws', parking(over))).status).toBe(status);
});

test('only the narrators and the admins write laws', async () => {
  const as = (roles: string) => request('POST', '/admin/laws', parking(), { 'X-Player-Id': PLAYER, 'X-Player-Roles': roles });
  expect((await as('')).status).toBe(403);
  expect((await as('moderator')).status).toBe(403);
  expect((await as('admin')).status).toBe(201);
  expect((await request('POST', '/admin/laws', parking())).status).toBe(401);
  expect((await request('POST', '/internal/offences', {})).status).toBe(401);
});

test('a player reads the laws in their language, and only their own offences', async () => {
  await write(parking());
  await see();
  await see({ playerId: NARRATOR });
  const headers = { 'X-Player-Id': PLAYER, 'Accept-Language': 'fr' };
  const laws = (await request('GET', `/laws?placeId=${VILLAGE}`, undefined, headers)).body.items;
  expect(laws).toHaveLength(1);
  expect(laws[0].title).toBe('No parking (fr)');
  expect(laws[0]).not.toHaveProperty('createdBy');
  const mine = (await request('GET', '/me/offences', undefined, headers)).body;
  expect(mine).toMatchObject({ total: 1, items: [{ title: 'No parking (fr)', status: 'open' }] });
});
