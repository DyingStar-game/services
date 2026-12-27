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
const CORPORATION = id(8);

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
  request(method, `/admin${path}`, body, { 'X-Player-Id': NARRATOR, 'X-Player-Roles': 'narration_lead' });

const player = (method: string, path: string) =>
  request(method, path, undefined, { 'X-Player-Id': PLAYER, 'Accept-Language': 'fr' });

const text = (en: string) => ({ en, fr: `${en} (fr)` });
const fine = (amount: number) => ({ type: 'fine', amount });
const law = (act: string, over: object = {}) => ({
  authorityId: POWER,
  act,
  steps: [[fine(500)]],
  title: text('A law'),
  description: text('Its text'),
  ...over,
});
const parking = (over: object = {}) => law('parking', { graceMinutes: 10, ...over });
const COST = { type: 'fine', amount: 0, per: { attribute: 'cost', rate: 1, above: 0 } };

async function write(content: object) {
  const res = await narrator('POST', '/laws', content);
  expect(res.status, JSON.stringify(res.body)).toBe(201);
  return res.body;
}
let facts = 0;
async function judge(over: object = {}) {
  const res = await game('POST', '/offences', {
    key: `fact:${++facts}`,
    act: 'parking',
    placeId: VILLAGE,
    playerId: PLAYER,
    detection: 'auto',
    occurredAt: new Date().toISOString(),
    objectId: TRUCK,
    ...over,
  });
  expect(res.status, JSON.stringify(res.body)).toBe(200);
  return res.body as { offences: any[]; spared: { reason: string }[] };
}
/** The one offence a fact makes. */
async function see(over: object = {}) {
  const { offences: found } = await judge(over);
  expect(found).toHaveLength(1);
  return found[0];
}
const letGo = async (over: object = {}) => {
  const found = await judge(over);
  expect(found.offences).toEqual([]);
  return found.spared.map((s) => s.reason);
};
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
  await db.execute(sql`truncate laws, offences, jurisdictions, permits cascade`);
  up?.uninstall();
  up = new Upstreams();
  up.install();
  up.balances.set(PLAYER, 2000);
  await govern([VILLAGE, OTHER_VILLAGE]);
});

const govern = async (ids: string[]) => {
  const places = ids.map((place) => ({ id: place, name: 'Village' }));
  expect((await game('PUT', `/authorities/${POWER}/places`, { name: 'Power', places })).status).toBe(200);
};

test('no law, no offence; and nobody rules everywhere', async () => {
  expect(await letGo()).toEqual([]);
  await write(parking());
  expect(await letGo({ placeId: NOWHERE })).toEqual([]);
  await see();
  await govern([OTHER_VILLAGE]);
  expect(await letGo()).toEqual([]);
});

test('a law announced for later, or repealed, forbids nothing', async () => {
  const later1h = await write(parking({ startsAt: new Date(Date.now() + 3_600_000).toISOString() }));
  expect(await letGo()).toEqual([]);
  await narrator('POST', `/laws/${later1h.id}/repeal`);
  expect((await player('GET', `/laws?placeId=${VILLAGE}`)).body.items).toEqual([]);

  const now = await write(parking());
  await narrator('POST', `/laws/${now.id}/repeal`);
  expect(await letGo()).toEqual([]);
});

test('a law never reaches back before it was written', async () => {
  await write(parking());
  expect(await letGo({ occurredAt: new Date(Date.now() - 60_000).toISOString() })).toEqual([]);
  const past = await narrator('POST', '/laws', parking({ startsAt: new Date(Date.now() - 60_000).toISOString() }));
  expect(past).toMatchObject({ status: 422, body: { error: 'LAW_STARTS_IN_PAST' } });
});

test('what only the guards may note is tolerated by the cameras', async () => {
  await write(parking({ detections: ['guard'] }));
  expect(await letGo()).toEqual(['tolerated']);
  expect((await see({ detection: 'guard' })).status).toBe('open');
});

test('a law bears on some places only, or on all but some', async () => {
  await write(parking({ scope: { type: 'only', ids: [VILLAGE] }, steps: [[fine(50)]] }));
  await write(parking({ scope: { type: 'except', ids: [VILLAGE] }, steps: [[fine(70)]] }));
  expect((await see()).fineDue).toBe(50);
  expect((await see({ placeId: OTHER_VILLAGE })).fineDue).toBe(70);
});

test('a speed limit, headlights at night and a curfew are only conditions', async () => {
  const limit = await write(
    law('driving', {
      conditions: [{ attribute: 'speed', op: 'at_least', value: 50 }],
      steps: [[{ type: 'fine', amount: 100, per: { attribute: 'speed', rate: 10, above: 50 } }]],
    }),
  );
  await write(
    law('driving', {
      conditions: [
        { attribute: 'lights', op: 'one_of', values: ['no'] },
        { attribute: 'hour', op: 'between', from: 20, to: 6 },
      ],
    }),
  );
  await write(
    law('presence', {
      conditions: [
        { attribute: 'hour', op: 'between', from: 22, to: 5 },
        { attribute: 'zone', op: 'none_of', values: ['tavern'] },
      ],
    }),
  );
  const drive = (measures: object, over = {}) => judge({ act: 'driving', measures, ...over });
  expect((await drive({ speed: 80, lights: 'yes', hour: 23 })).offences.map((o) => o.fineDue)).toEqual([400]);
  expect((await drive({ speed: 80, lights: 'no', hour: 2 })).offences).toHaveLength(2);
  expect((await drive({ speed: 80, lights: 'no', hour: 2 }, { lineId: limit.lineId })).offences).toHaveLength(1);
  expect((await drive({ speed: 30, lights: 'no', hour: 12 })).spared.map((s) => s.reason)).toEqual(['conditions', 'conditions']);
  expect((await drive({ lights: 'yes' })).offences, 'what was not measured is no offence').toEqual([]);

  expect(await letGo({ act: 'presence', measures: { hour: 23, zone: 'tavern' } })).toEqual(['conditions']);
  expect((await see({ act: 'presence', measures: { hour: 23 } })).fineDue).toBe(500);
});

test('the first time is a warning, then it costs more and more, and it is forgotten in time', async () => {
  await write(law('parking', { steps: [[{ type: 'warning' }], [fine(100)], [fine(300)]], memoryDays: 10 }));
  await see();
  await settleDue();
  expect(up.notifications.map((n) => n.type)).toEqual(['law.reminder']);
  expect((await see()).fineDue).toBe(100);
  expect((await see()).fineDue).toBe(300);
  expect(await see()).toMatchObject({ fineDue: 300, repeat: 4 });
  expect((await see({ playerId: NARRATOR })).repeat).toBe(1);
  await db.update(offences).set({ occurredAt: new Date(Date.now() - 11 * 86_400_000) });
  expect((await see()).repeat).toBe(1);
});

test('who holds a permit is spared: in person, by corporation, and while it lasts', async () => {
  await write(parking({ exemptions: [{ type: 'permit', code: 'depot' }] }));
  await see();
  const grant = async (over: object) =>
    (await narrator('POST', '/permits', { authorityId: POWER, code: 'depot', holderType: 'player', holderId: PLAYER, ...over })).body;
  await grant({ code: 'other' });
  await grant({ authorityId: NOWHERE });
  await see();
  const own = await grant({});
  expect(await letGo()).toEqual(['exempt']);
  expect((await player('GET', '/me/permits')).body.items.map((p: { code: string }) => p.code)).toContain('depot');
  await narrator('POST', `/permits/${own.id}/revoke`);
  await see();
  await grant({ holderType: 'corporation', holderId: CORPORATION });
  await see();
  up.belongs.set(PLAYER, [CORPORATION]);
  expect(await letGo()).toEqual(['exempt']);
});

test.each([
  ['a member of the power', { type: 'member' }, () => up.belongs.set(PLAYER, [POWER])],
  ['a corporation', { type: 'corporation', id: CORPORATION }, () => up.belongs.set(PLAYER, [CORPORATION])],
  ['a trusted player', { type: 'standing', domain: 'transport', min: 50 }, () => up.trust.set(PLAYER, { transport: 50 })],
])('a law can spare %s', async (_name, exemption, become) => {
  await write(parking({ exemptions: [exemption] }));
  await see();
  become();
  expect(await letGo()).toEqual(['exempt']);
});

test('Social silent: the game is told to try again, nobody is judged blindly', async () => {
  await write(parking({ exemptions: [{ type: 'member' }] }));
  up.broken = ['/politics'];
  expect((await game('POST', '/offences', { key: 'k', act: 'parking', placeId: VILLAGE, playerId: PLAYER, detection: 'auto', occurredAt: new Date().toISOString() })).status).toBe(502);
  expect(await db.select().from(offences)).toEqual([]);
});

test('a law on trial records, tells nobody and takes nothing', async () => {
  const trial = await write(parking({ enforced: false }));
  const offence = await see();
  await later();
  await settleDue();
  expect(await stored(offence.id)).toMatchObject({ status: 'observed', fineDue: 500 });
  expect(up.balances.get(PLAYER)).toBe(2000);
  expect(up.notifications).toEqual([]);
  expect((await player('GET', '/me/offences')).body.items).toEqual([]);
  expect((await player('GET', `/laws?placeId=${VILLAGE}`)).body.items).toEqual([]);
  expect((await narrator('GET', `/laws/${trial.id}`)).body.figures).toEqual([
    { status: 'observed', enforced: false, offences: 1, players: 1, fineDue: 500, fineDebited: 0 },
  ]);
  // Enforced at last: what was done during the trial does not count as a first time.
  await narrator('PATCH', `/laws/${trial.id}`, { enforced: true });
  expect((await see()).repeat).toBe(1);
});

test('parking: warned, then fined once the grace is over', async () => {
  await write(parking());
  const offence = await see();
  expect(up.notifications).toMatchObject([{ type: 'law.warning', data: { minutes: 10, fine: 500, place: 'Village' } }]);
  expect(await settleDue()).toEqual({ settled: 0, failed: 0 });

  await later();
  expect(await settleDue()).toEqual({ settled: 1, failed: 0 });
  expect(up.balances.get(PLAYER)).toBe(1500);
  expect(up.treasuries.get(POWER)).toBe(500);
  expect(up.standing).toEqual([]);
  expect(await stored(offence.id)).toMatchObject({ status: 'settled', fineDebited: 500, standingLost: {} });
  expect(up.notifications[1]).toMatchObject({ type: 'law.fine', data: { amount: 500, unpaid: 0 } });

  await later();
  expect(await settleDue()).toEqual({ settled: 0, failed: 0 });
});

test('leaving in time costs nothing, leaving late does', async () => {
  const written = await write(parking());
  const offence = await see();
  const leave = async (over = {}) => (await game('POST', '/offences/cleared', { act: 'parking', objectId: TRUCK, ...over })).body.dropped;
  expect(await leave({ lineId: NOWHERE })).toBe(0);
  expect(await leave({ lineId: written.lineId })).toBe(1);
  expect((await stored(offence.id)).status).toBe('dropped');

  expect((await see()).repeat, 'one put right does not count').toBe(1);
  await later();
  expect(await leave()).toBe(0);
  await settleDue();
  expect(up.balances.get(PLAYER)).toBe(1500);
});

test('the same fact twice is one offence and one warning', async () => {
  await write(parking());
  const first = await see({ key: 'same' });
  expect((await see({ key: 'same' })).id).toBe(first.id);
  expect(up.notifications).toHaveLength(1);
});

test('damage costs what the repair cost, up to the ceiling', async () => {
  await write(law('damage', { steps: [[COST]] }));
  await see({ act: 'damage', measures: { cost: 700, object: 'crate' } });
  await settleDue();
  expect(up.balances.get(PLAYER)).toBe(1300);
  expect((await see({ act: 'damage', measures: { cost: 40_000 } })).fineDue).toBe(10_000);
});

test('what cannot be paid is lost as standing, with what the law asks for', async () => {
  up.balances.set(PLAYER, 120);
  await write(parking({ graceMinutes: 0, steps: [[fine(500), { type: 'standing', domain: 'transport', points: 2 }]] }));
  const offence = await see();
  await settleDue();
  expect(up.balances.get(PLAYER)).toBe(0);
  expect(up.treasuries.get(POWER)).toBe(120);
  // 380 unpaid at 100 a point.
  expect(up.standing).toEqual([
    { playerId: PLAYER, domain: 'transport', amount: -2 },
    { playerId: PLAYER, domain: 'divers', amount: -4 },
  ]);
  expect(await stored(offence.id)).toMatchObject({ fineDebited: 120, standingLost: { transport: 2, divers: 4 } });

  // Pardoned: back to where they were, and it no longer counts.
  expect((await narrator('POST', `/offences/${offence.id}/pardon`)).body.status).toBe('pardoned');
  expect(up.balances.get(PLAYER)).toBe(120);
  expect(up.treasuries.get(POWER)).toBe(0);
  expect(up.standing.reduce((n, s) => n + s.amount, 0)).toBe(0);
  expect((await narrator('POST', `/offences/${offence.id}/pardon`)).status).toBe(409);
  expect((await see()).repeat).toBe(1);
});

test('an offence pardoned in its grace is never settled; a poor power cannot pay back', async () => {
  await write(parking());
  const first = await see();
  await narrator('POST', `/offences/${first.id}/pardon`);
  await later();
  expect(await settleDue()).toEqual({ settled: 0, failed: 0 });

  const second = await see();
  await later();
  await settleDue();
  up.treasuries.set(POWER, 0);
  expect(await narrator('POST', `/offences/${second.id}/pardon`)).toMatchObject({ status: 409, body: { error: 'TREASURY_SHORT' } });
  expect((await stored(second.id)).status).toBe('settled');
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
  await write(parking({ graceMinutes: 0, steps: [[{ type: 'standing', domain: 'transport', points: 1 }]] }));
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
  const first = await write(parking());
  await see();
  const amended = await narrator('PATCH', `/laws/${first.id}`, { steps: [[fine(900)]] });
  expect(amended.body).toMatchObject({ version: 2, lineId: first.lineId, graceMinutes: 10 });
  expect(await narrator('PATCH', `/laws/${first.id}`, { graceMinutes: 1 })).toMatchObject({ status: 409 });
  expect((await narrator('GET', `/laws?lineId=${first.lineId}`)).body.total).toBe(2);
  expect((await narrator('GET', '/laws')).body.items.map((l: { version: number }) => l.version)).toEqual([2]);
  expect(await see(), 'still the same law: a second offence').toMatchObject({ fineDue: 900, repeat: 2 });

  await later();
  await settleDue();
  expect(up.balances.get(PLAYER)).toBe(2000 - 500 - 900);
});

test('an amendment for later leaves the law in force until then', async () => {
  const first = await write(parking());
  const startsAt = new Date(Date.now() + 3_600_000).toISOString();
  await narrator('PATCH', `/laws/${first.id}`, { startsAt, steps: [[fine(900)]] });
  expect((await see()).fineDue).toBe(500);
  expect((await player('GET', `/laws?placeId=${VILLAGE}`)).body.items).toHaveLength(2);
  expect((await game('GET', `/laws?placeIds=${VILLAGE},${NOWHERE}`)).body.places).toEqual({
    [VILLAGE]: [{ lineId: first.lineId, act: 'parking', detections: ['auto'], conditions: [], graceMinutes: 10 }],
  });
});

test.each([
  ['an unknown act', parking({ act: 'breathing' }), 400],
  ['no sanction', parking({ steps: [] }), 400],
  ['an unknown sanction', parking({ steps: [[{ type: 'exile' }]] }), 400],
  ['a missing language', parking({ title: { en: 'x' } }), 400],
  ['a fine above the ceiling', parking({ steps: [[fine(10_001)]] }), 422],
  ['an end before its start', parking({ endsAt: new Date(0).toISOString() }), 422],
  ['a measure the act does not have', parking({ conditions: [{ attribute: 'speed', op: 'at_least', value: 5 }] }), 422],
  ['a number compared as a text', parking({ conditions: [{ attribute: 'hour', op: 'one_of', values: ['5'] }] }), 422],
  ['a choice that does not exist', parking({ conditions: [{ attribute: 'alarm', op: 'one_of', values: ['loud'] }] }), 422],
  ['everybody guilty', law('driving'), 422],
  ['a grace for what cannot be put right', law('damage', { graceMinutes: 5 }), 422],
])('refuses a law with %s', async (_name, content, status) => {
  expect((await narrator('POST', '/laws', content)).status).toBe(status);
});

test('rules are tried on an example before they are written', async () => {
  const rules = {
    act: 'driving',
    conditions: [{ attribute: 'speed', op: 'at_least', value: 50 }],
    steps: [[{ type: 'warning' }], [{ type: 'fine', amount: 0, per: { attribute: 'speed', rate: 2.5, above: 50 } }]],
  };
  const attempt = async (over: object) => (await narrator('POST', '/laws/preview', { ...rules, ...over })).body;
  expect(await attempt({ measures: { speed: 40 }, repeat: 2 })).toMatchObject({ applies: false, fine: 0 });
  expect(await attempt({ measures: { speed: 61 } })).toMatchObject({ applies: true, fine: 0, sanctions: [{ type: 'warning' }] });
  expect(await attempt({ measures: { speed: 61 }, repeat: 7 })).toMatchObject({ applies: true, fine: 28 });
  expect(await attempt({ conditions: [], measures: {} })).toMatchObject({ error: 'LAW_INCOHERENT' });
});

test('the catalogue says which witnesses exist', async () => {
  const { body } = await narrator('GET', '/catalogue');
  expect(body.detections).toEqual([{ code: 'auto', active: true }, { code: 'guard', active: false }]);
  expect(body.acts.driving.attributes.speed.unit).toBe('km/h');
  expect((await narrator('GET', '/jurisdictions')).body.items).toHaveLength(2);
});

test('a narrator writes laws on trial, a lead puts them in force', async () => {
  const as = (roles: string) => (method: string, path: string, body?: unknown) =>
    request(method, `/admin${path}`, body, { 'X-Player-Id': PLAYER, 'X-Player-Roles': roles });
  const [nobody, moderator, writer, lead, admin] = ['', 'moderator', 'narrator', 'narration_lead', 'admin'].map(as);
  for (const who of [nobody, moderator]) expect((await who('GET', '/laws')).status).toBe(403);
  expect((await writer('POST', '/laws', parking())).body.error).toBe('LEAD_REQUIRED');
  const trial = (await writer('POST', '/laws', parking({ enforced: false }))).body;
  const second = (await writer('PATCH', `/laws/${trial.id}`, { graceMinutes: 5 })).body;
  expect((await writer('PATCH', `/laws/${second.id}`, { enforced: true })).status).toBe(403);
  const enforced = (await lead('PATCH', `/laws/${second.id}`, { enforced: true })).body;
  expect(enforced.version).toBe(3);
  expect((await writer('PATCH', `/laws/${enforced.id}`, { enforced: false })).status).toBe(403);
  expect((await writer('POST', `/laws/${enforced.id}/repeal`)).status).toBe(403);
  const offence = await see();
  expect((await writer('POST', `/offences/${offence.id}/pardon`)).status).toBe(403);
  expect((await writer('POST', '/permits', {})).status).toBe(403);
  expect((await admin('POST', `/laws/${enforced.id}/repeal`)).status).toBe(200);
  expect((await request('POST', '/admin/laws', parking())).status).toBe(401);
  expect((await request('POST', '/internal/offences', {})).status).toBe(401);
});

test('a player reads the laws in their language, and only their own offences', async () => {
  await write(parking());
  await see();
  await see({ playerId: NARRATOR });
  const { items } = (await player('GET', `/laws?placeId=${VILLAGE}`)).body;
  expect(items).toHaveLength(1);
  expect(items[0].title).toBe('A law (fr)');
  expect(items[0]).not.toHaveProperty('createdBy');
  const mine = (await player('GET', '/me/offences')).body;
  expect(mine).toMatchObject({ total: 1, items: [{ title: 'A law (fr)', status: 'open', place: 'Village' }] });
});
