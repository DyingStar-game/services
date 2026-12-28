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
    INVENTORY_API_URL: 'http://inventory.test',
    INVENTORY_INTERNAL_API_KEY: 'k',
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
const later = () => db.update(offences).set({ dueAt: new Date(Date.now() - 100_000), claimedUntil: null });

beforeAll(async () => {
  server = await new Promise<Server>((resolve) => {
    const s = createApp().listen(0, () => resolve(s));
  });
  base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
});
afterAll(() => server.close());
beforeEach(async () => {
  await db.execute(sql`truncate laws, offences, jurisdictions, authorizations, powers, zones cascade`);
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

test('who holds an authorization is spared: in person, by corporation, and while it lasts', async () => {
  await write(parking({ exemptions: [{ type: 'authorization', code: 'depot' }] }));
  await see();
  const grant = async (over: object) =>
    (await narrator('POST', '/authorizations', { authorityId: POWER, code: 'depot', holderType: 'player', holderId: PLAYER, ...over })).body;
  await grant({ code: 'other' });
  await grant({ authorityId: NOWHERE });
  await see();
  const own = await grant({});
  expect(await letGo()).toEqual(['exempt']);
  expect((await player('GET', '/me/authorizations')).body.items.map((p: { code: string }) => p.code)).toContain('depot');
  await narrator('POST', `/authorizations/${own.id}/revoke`);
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
    [VILLAGE]: [{ lineId: first.lineId, act: 'parking', detections: ['auto'], conditions: [], graceMinutes: 10, subjects: ['player'], enforced: true }],
  });
});

test.each([
  ['an unknown act', parking({ act: 'breathing' }), 400],
  ['no sanction', parking({ steps: [] }), 400],
  ['an unknown sanction', parking({ steps: [[{ type: 'exile' }]] }), 400],
  ['no language', parking({ title: {} }), 400],
  ['a fine above the ceiling', parking({ steps: [[fine(10_001)]] }), 422],
  ['an end before its start', parking({ endsAt: new Date(0).toISOString() }), 422],
  ['a measure the act does not have', parking({ conditions: [{ attribute: 'speed', op: 'at_least', value: 5 }] }), 422],
  ['a number compared as a text', parking({ conditions: [{ attribute: 'hour', op: 'one_of', values: ['5'] }] }), 422],
  ['a choice that does not exist', parking({ conditions: [{ attribute: 'alarm', op: 'one_of', values: ['loud'] }] }), 422],
  ['everybody guilty', law('driving'), 422],
  ['a reward for a wrong', parking({ steps: [[{ type: 'reward', amount: 5 }]] }), 422],
  ['a fine for a good deed', law('return'), 422],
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
  expect((await writer('POST', '/authorizations', {})).status).toBe(403);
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

// ── Conditions put together ──────────────────────────────────────────────────

const drives = (measures: object) => judge({ act: 'driving', measures }).then((r) => r.offences.length);

test('conditions can be put together: one of them, all of them, except', async () => {
  await write(
    law('driving', {
      conditions: [
        {
          op: 'any',
          of: [
            { attribute: 'speed', op: 'at_least', value: 90 },
            { op: 'all', of: [{ attribute: 'speed', op: 'at_least', value: 50 }, { attribute: 'zone', op: 'one_of', values: ['depot'] }] },
          ],
        },
        { op: 'none', of: [{ attribute: 'alarm', op: 'one_of', values: ['during'] }] },
      ],
    }),
  );
  expect(await drives({ speed: 95, zone: '', alarm: 'off' })).toBe(1);
  expect(await drives({ speed: 60, zone: '', alarm: 'off' })).toBe(0);
  expect(await drives({ speed: 60, zone: 'depot', alarm: 'off' })).toBe(1);
  expect(await drives({ speed: 95, zone: 'depot', alarm: 'during' }), 'except in a storm').toBe(0);
});

test('a law looks at who acts, and works values out from others', async () => {
  // Offence when the repair costs more than a tenth of what they own; the fine follows their wealth.
  await write(
    law('damage', {
      conditions: [{ attribute: 'cost', op: 'at_least', value: { attribute: 'balance', times: 0.1 } }],
      steps: [[{ type: 'fine', amount: 0, per: { attribute: 'balance', rate: 0.05, above: 1000 } }]],
    }),
  );
  const breaks = (cost: number) => judge({ act: 'damage', measures: { cost } });
  expect((await breaks(199)).spared).toMatchObject([{ reason: 'conditions' }]);
  const [offence] = (await breaks(200)).offences;
  expect(offence).toMatchObject({ fineDue: 50, measures: { cost: 200, balance: 2000 } });
});

test('repeat offenders, bad payers, strangers and the distrusted can be told apart', async () => {
  const only = async (condition: object) => {
    await db.execute(sql`truncate laws, offences cascade`);
    await write(parking({ conditions: [condition] }));
  };
  await only({ attribute: 'standing_transport', op: 'at_most', value: -10 });
  await letGo();
  up.trust.set(PLAYER, { transport: -10 });
  await see();

  await only({ attribute: 'corporation', op: 'one_of', values: ['no'] });
  await see();
  up.belongs.set(PLAYER, [CORPORATION]);
  await letGo();

  await only({ attribute: 'offences', op: 'at_least', value: 1 });
  await letGo();
  await write(law('damage'));
  await see({ act: 'damage' });
  await see();

  await only({ attribute: 'unpaid', op: 'at_least', value: 300 });
  await write(law('damage'));
  up.balances.set(PLAYER, 200);
  await see({ act: 'damage' });
  await letGo();
  await settleDue();
  await see();
});

test('the game tests what it sees, never more strictly than the law', async () => {
  await write(
    law('driving', {
      conditions: [
        { attribute: 'speed', op: 'at_least', value: 50 },
        { attribute: 'balance', op: 'at_least', value: 1000 },
        { op: 'any', of: [{ attribute: 'zone', op: 'one_of', values: ['depot'] }, { attribute: 'member', op: 'one_of', values: ['no'] }] },
        { op: 'none', of: [{ attribute: 'lights', op: 'one_of', values: ['yes'] }, { attribute: 'member', op: 'one_of', values: ['yes'] }] },
      ],
    }),
  );
  const [watched] = (await game('GET', `/laws?placeIds=${VILLAGE}`)).body.places[VILLAGE];
  expect(watched.conditions).toEqual([
    { attribute: 'speed', op: 'at_least', value: 50 },
    { op: 'none', of: [{ attribute: 'lights', op: 'one_of', values: ['yes'] }] },
  ]);
  up.broken = ['/wallet'];
  expect(await drives({ speed: 40 }), 'cleared by what was seen: nobody else is asked').toBe(0);
});

// ── Levels ───────────────────────────────────────────────────────────────────

const [FEDERATION, COUNTRY, COMMUNE, OTHER_COMMUNE] = [POWER, id(20), id(21), id(22)];
/** VILLAGE is a commune of a country, OTHER_VILLAGE one of the federation itself. */
async function levels() {
  up.powers = [
    { id: FEDERATION, name: 'Federation', type: 'federation', parentId: null },
    { id: COUNTRY, name: 'Country', type: 'country', parentId: FEDERATION },
    { id: COMMUNE, name: 'Commune', type: 'commune', parentId: COUNTRY },
    { id: OTHER_COMMUNE, name: 'Other commune', type: 'commune', parentId: FEDERATION },
  ];
  const places = [
    { id: VILLAGE, name: 'Village', localId: COMMUNE },
    { id: OTHER_VILLAGE, name: 'Other', localId: OTHER_COMMUNE },
  ];
  expect((await game('PUT', `/authorities/${FEDERATION}/places`, { name: 'Federation', places })).status).toBe(200);
}

test('the laws of every level add up: federation, country, commune', async () => {
  await levels();
  for (const [authorityId, amount] of [[COMMUNE, 1], [FEDERATION, 100], [COUNTRY, 10]] as const) {
    await write(parking({ authorityId, steps: [[fine(amount)]], graceMinutes: 0 }));
  }
  const fines = async (over = {}) => (await judge(over)).offences.map((o) => o.fineDue).sort((a, b) => a - b);
  expect(await fines()).toEqual([1, 10, 100]);
  expect(await fines({ placeId: OTHER_VILLAGE }), 'not a village of the country').toEqual([100]);
  const { items } = (await player('GET', `/laws?placeId=${VILLAGE}`)).body;
  expect(items.map((l: any) => l.power.level), 'the highest first').toEqual(['federation', 'country', 'commune']);

  await settleDue();
  expect([FEDERATION, COUNTRY, COMMUNE].map((p) => up.treasuries.get(p)), 'each is paid its own').toEqual([200, 10, 1]);
  const powers = (await narrator('GET', '/powers')).body.items;
  expect(Object.fromEntries(powers.map((p: any) => [p.name, p.places]))).toEqual({ Federation: 2, Country: 1, Commune: 1, 'Other commune': 1 });
});

test('a federation can bear on one of its countries only, and its villagers are its citizens', async () => {
  await levels();
  await write(parking({ scope: { type: 'only', ids: [COUNTRY] }, exemptions: [{ type: 'member' }] }));
  await see();
  await letGo({ placeId: OTHER_VILLAGE });
  up.belongs.set(PLAYER, [COMMUNE]);
  expect(await letGo()).toEqual(['exempt']);
});

test('a village that changes country changes laws; Social silent, the levels stay', async () => {
  const { syncPowers } = await import('../src/services/powers.service.js');
  await levels();
  await write(parking({ authorityId: COUNTRY }));
  await see();
  up.broken = ['/politics'];
  await expect(syncPowers()).rejects.toThrow();
  await see();
  up.broken = [];
  up.powers[2].parentId = FEDERATION;
  await syncPowers();
  await letGo();
  up.powers = [];
  expect(await syncPowers(), 'an empty Social wipes nothing').toBe(0);
  expect((await narrator('GET', '/powers')).body.items).toHaveLength(4);
});

test('powers that hold each other up do not turn for ever', async () => {
  await levels();
  up.powers[0].parentId = COMMUNE;
  await (await import('../src/services/powers.service.js')).syncPowers();
  await write(parking({ authorityId: COUNTRY }));
  await see();
});

// ── Do the laws hold together? ───────────────────────────────────────────────

const speed = (value: number) => ({ attribute: 'speed', op: 'at_least', value });
const zone = (...values: string[]) => ({ attribute: 'zone', op: 'one_of', values });
const lights = (value: string) => ({ attribute: 'lights', op: 'one_of', values: [value] });

test.each([
  ['a speed both high and low', law('driving', { conditions: [speed(80), { attribute: 'speed', op: 'at_most', value: 50 }] })],
  ['a zone in and out', parking({ conditions: [zone('depot'), { op: 'none', of: [zone('depot')] }] })],
  ['choices that exclude each other', law('driving', { conditions: [lights('yes'), { op: 'any', of: [lights('no'), { attribute: 'speed', op: 'at_most', value: -1 }] }] })],
  ['a value and its contrary', law('damage', { conditions: ['none', 'all'].map((op) => ({ op, of: [{ attribute: 'cost', op: 'at_least', value: { attribute: 'balance', times: 2 } }] })) })],
  ['everybody at any hour', law('presence', { conditions: [{ attribute: 'hour', op: 'between', from: 0, to: 24 }] })],
  ['every speed', law('driving', { conditions: [{ op: 'any', of: [speed(50), { attribute: 'speed', op: 'at_most', value: 60 }] }] })],
  ['a value worked out from a text', parking({ conditions: [{ attribute: 'hour', op: 'at_least', value: { attribute: 'zone' } }] })],
  ['a value compared with itself', law('driving', { conditions: [{ attribute: 'speed', op: 'at_least', value: { attribute: 'speed' } }] })],
])('refuses a law with %s', async (_name, content) => {
  expect(await narrator('POST', '/laws', content)).toMatchObject({ status: 422, body: { error: 'LAW_INCOHERENT' } });
});

test('refuses groups nobody could read', async () => {
  const nested = (depth: number): object => (depth === 0 ? zone('depot') : { op: 'all', of: [nested(depth - 1)] });
  expect((await narrator('POST', '/laws', parking({ conditions: [nested(4)] }))).status).toBe(201);
  expect((await narrator('POST', '/laws', parking({ conditions: [nested(5)] }))).status).toBe(400);
  const many = Array.from({ length: 4 }, () => ({ op: 'any', of: Array.from({ length: 8 }, () => zone('depot')) }));
  expect((await narrator('POST', '/laws', parking({ conditions: many }))).status).toBe(400);
});

async function review(content: any, over: object = {}) {
  const { title: _, description: __, enforced: ___, ...rules } = content;
  const { body, status } = await narrator('POST', '/laws/review', { ...rules, ...over });
  expect(status, JSON.stringify(body)).toBe(200);
  return body.findings as { code: string; severity: string; path?: string; detail?: string; other?: { id: string; powerName: string } }[];
}
const codes = async (content: object, over?: object) => (await review(content, over)).map((f) => f.code);

test.each([
  ['nothing to say', parking({ conditions: [zone('depot')], steps: [[{ type: 'warning' }], [fine(10)]] }), []],
  ['nobody could break it', law('driving', { conditions: [speed(80), { attribute: 'speed', op: 'at_most', value: 50 }] }), ['never_met']],
  ['everybody would break it', law('presence'), ['everybody_guilty']],
  ['a choice that never counts', law('driving', { conditions: [speed(80), { op: 'any', of: [lights('no'), { attribute: 'speed', op: 'at_most', value: 50 }] }] }), ['dead_branch']],
  ['all the guilty are spared', parking({ conditions: [{ attribute: 'member', op: 'one_of', values: ['yes'] }], exemptions: [{ type: 'member' }] }), ['everybody_spared']],
  ['a zone the game does not know', parking({ conditions: [zone('tavern')] }), ['unknown_value']],
  ['only guards, who do not watch yet', parking({ detections: ['guard'] }), ['nobody_watches']],
  ['a second time cheaper than the first', parking({ steps: [[fine(100)], [fine(50)]] }), ['milder_repeat']],
  ['a place of nobody', parking({ scope: { type: 'only', ids: [NOWHERE] } }), ['unknown_place', 'applies_nowhere']],
])('a review says: %s', async (_name, content, expected) => {
  expect(await codes(content)).toEqual(expected);
});

test('a review compares the laws of every level', async () => {
  await levels();
  const federal = await write(parking({ conditions: [zone('depot')] }));
  const local = parking({ authorityId: COMMUNE, conditions: [zone('depot')], exemptions: [{ type: 'authorization', code: 'depot' }] });
  expect(await review(local)).toEqual([
    expect.objectContaining({ code: 'punished_twice', detail: 'same', other: expect.objectContaining({ id: federal.id, powerName: 'Federation' }) }),
    expect.objectContaining({ code: 'exemption_undone', detail: 'authorization:depot' }),
  ]);
  expect(await codes({ ...local, conditions: [] }), 'wider than the federal one, which punishes those it spares').toEqual(['punished_twice']);
  expect(await codes({ ...local, conditions: [{ op: 'none', of: [zone('depot')] }] }), 'elsewhere: they complete each other').toEqual([]);
  expect(await codes({ ...local, endsAt: federal.startsAt, startsAt: undefined })).toEqual([]);
  expect(await codes({ ...local, scope: { type: 'only', ids: [VILLAGE] }, detections: ['guard'] })).toEqual(['nobody_watches']);

  await write(local);
  const all = (await narrator('GET', '/laws/findings')).body.items;
  expect(all.map((r: any) => r.findings.map((f: any) => f.code))).toEqual([
    ['punished_twice', 'undoes_exemption'],
    ['punished_twice', 'exemption_undone'],
  ]);
});

test('two laws nobody could obey at once', async () => {
  await write(law('driving', { conditions: [lights('yes')] }));
  expect(await codes(law('driving', { conditions: [lights('no')] }))).toEqual(['impossible_to_obey']);
  expect(await codes(law('driving', { conditions: [lights('no'), speed(5)] }))).toEqual([]);
});

test('belonging to the village is not belonging to the federation', async () => {
  await levels();
  const strangers = [{ attribute: 'member', op: 'one_of', values: ['no'] }];
  const federal = await write(parking({ conditions: strangers }));
  expect(await codes(parking({ authorityId: COMMUNE, conditions: strangers }))).toEqual([]);
  // The law it amends is not another one.
  expect(await codes(parking({ conditions: strangers }), { lineId: federal.lineId })).toEqual([]);
});

// ── Zones drawn on the map ───────────────────────────────────────────────────

const R = 6_000_000;
const poi = (n: number, over: object = {}) => ({
  id: id(900 + n), ownerId: POWER, name: `Zone ${n}`, scene: 'tarsis_3', x: R, y: 0, z: 0, radiusM: 40, metadata: null, ...over,
});
const village = (n: number, placeId: string, over: object = {}) => poi(n, { radiusM: 1000, metadata: { persistence: placeId }, ...over });
/** Two villages 50 km apart: a depot and a square in the first, an inspection site far from both. */
async function mapped() {
  up.pois = [
    village(1, VILLAGE),
    village(2, OTHER_VILLAGE, { y: 50_000 }),
    poi(3, { name: 'Depot', y: 100, metadata: { persistence: id(77) } }),
    poi(4, { name: 'Site', y: 20_000, radiusM: 500 }),
    poi(5, { name: 'Mere point', radiusM: null }),
    poi(6, { name: 'Other depot', y: 50_000 }),
  ];
  const { syncZones } = await import('../src/services/zones.service.js');
  await syncZones();
}
const inPoi = (...n: (number | string)[]) => ({
  attribute: 'zone', op: 'one_of', values: n.map((v) => (typeof v === 'string' ? v : `poi:${id(900 + v)}`)),
});
const draw = (over: object = {}) =>
  narrator('POST', '/zones', { authorityId: POWER, placeId: VILLAGE, name: 'Square', eastM: 30, northM: 100, radiusM: 20, ...over });
const asNarrator = (method: string, path: string, body?: unknown) =>
  request(method, `/admin${path}`, body, { 'X-Player-Id': NARRATOR, 'X-Player-Roles': 'narrator' });

test('the zones are the points of interest of the powers, in their villages', async () => {
  await mapped();
  const { items, places } = (await narrator('GET', '/zones')).body;
  expect(items.map((z: { name: string; placeId: string }) => [z.name, z.placeId])).toEqual([['Depot', VILLAGE], ['Other depot', OTHER_VILLAGE]]);
  expect(items[0]).toMatchObject({ code: `poi:${id(903)}`, radiusM: 40, drawn: false });
  expect(items[0].northM).toBeCloseTo(100, 1);
  expect(items[0].eastM).toBeCloseTo(0, 3);
  expect(places).toEqual(expect.arrayContaining([{ placeId: VILLAGE, radiusM: 1000 }]));
});

test('a zone is drawn, moved and removed, within its village', async () => {
  await mapped();
  const drawn = await draw();
  expect(drawn.status, JSON.stringify(drawn.body)).toBe(201);
  expect(drawn.body.eastM).toBeCloseTo(30, 2);
  const made = up.pois.at(-1) as { x: number; y: number; z: number; visibility: string; scene: string };
  // East of +X is -Z, as on the maps of the panel.
  expect(made).toMatchObject({ visibility: 'public', scene: 'tarsis_3', name: 'Square' });
  expect(made.z).toBeCloseTo(-30, 1);
  expect(Math.hypot(made.x, made.y, made.z)).toBeCloseTo(R, 3);
  const path = `/zones/${drawn.body.id}`;
  expect((await narrator('PATCH', path, { northM: -50 })).body).toMatchObject({ name: 'Square', radiusM: 20 });
  expect((await narrator('GET', '/zones')).body.items.find((z: { id: string }) => z.id === drawn.body.id).northM).toBeCloseTo(-50, 1);

  expect((await draw({ eastM: 3000 })).status, 'out of the village').toBe(422);
  expect((await draw({ placeId: NOWHERE })).status, 'nobody governs there').toBe(422);
  expect((await narrator('PATCH', `/zones/${id(903)}`, { northM: 1 })).body.error, "the game's own").toBe('ZONE_NOT_DRAWN');

  const law = await write(parking({ conditions: [{ attribute: 'zone', op: 'one_of', values: [drawn.body.code] }] }));
  expect((await narrator('DELETE', path)).body.error).toBe('ZONE_IN_USE');
  expect((await asNarrator('PATCH', path, { northM: 0 })).status, 'under a law in force').toBe(403);
  await narrator('POST', `/laws/${law.id}/repeal`);
  expect((await fetch(`${base}/api/admin${path}`, { method: 'DELETE', headers: { 'X-Player-Id': NARRATOR, 'X-Player-Roles': 'narrator' } })).status).toBe(204);
  expect(up.pois).toHaveLength(6);
});

test('the game gets the circles its laws name, and a law bears on them', async () => {
  await mapped();
  await write(parking({ conditions: [{ op: 'any', of: [inPoi(3), inPoi('depot', 6)] }] }));
  const { zones: circles } = (await game('GET', `/laws?placeIds=${VILLAGE},${OTHER_VILLAGE}`)).body;
  expect(circles).toEqual({
    [VILLAGE]: [{ code: `poi:${id(903)}`, x: R, y: 100, z: 0, radiusM: 40 }],
    [OTHER_VILLAGE]: [expect.objectContaining({ code: `poi:${id(906)}` })],
  });
  const caught = async (zone: unknown) => (await judge({ objectId: undefined, measures: { zone } })).offences.length;
  expect(await caught(['market', `poi:${id(903)}`]), 'one of several zones').toBe(1);
  expect(await caught(['market'])).toBe(0);
  expect(await caught([])).toBe(0);
  expect(await caught('depot'), 'a game that sends one zone').toBe(1);
});

test('zones that are gone, elsewhere, apart or within another', async () => {
  await mapped();
  const inner = (await draw({ name: 'Bay', eastM: 0, northM: 100, radiusM: 10 })).body.code;
  const review = async (over: object) =>
    (await narrator('POST', '/laws/review', { authorityId: POWER, act: 'parking', steps: [[fine(1)]], ...over })).body.findings.map(
      (f: { code: string; detail?: string }) => (f.detail && f.code === 'punished_twice' ? `${f.code}:${f.detail}` : f.code),
    );
  expect(await review({ conditions: [inPoi(4)] }), 'in no village').toEqual(['unknown_zone']);
  expect((await narrator('POST', '/laws', parking({ conditions: [inPoi(4)] }))).status).toBe(422);
  expect(await review({ conditions: [inPoi(6)], scope: { type: 'only', ids: [VILLAGE] } })).toEqual(['zone_elsewhere']);
  expect(await review({ conditions: [inPoi(3), inPoi(6)] }), 'two zones apart').toEqual(['never_met']);
  expect((await narrator('POST', '/laws', parking({ conditions: [inPoi(3), inPoi(6)] }))).status).toBe(422);
  expect(await review({ conditions: [inPoi(3), inPoi(inner)] }), 'one in the other').toEqual([]);
  expect(await review({ conditions: [inPoi(inner), { op: 'none', of: [inPoi(3)] }] })).toEqual(['never_met']);
  await write(parking({ conditions: [inPoi(3)] }));
  expect(await review({ conditions: [inPoi(inner)] })).toEqual(['punished_twice:covered']);
  expect(await review({ conditions: [inPoi(6)] })).toEqual([]);
});

test('a law is written in one language at least, and read in another meanwhile', async () => {
  const only = (language: string, words: string) => ({ title: { [language]: words }, description: { [language]: words } });
  await write(parking(only('fr', 'En français')));
  const read = await request('GET', `/laws?placeId=${VILLAGE}`, undefined, { 'X-Player-Id': PLAYER, 'Accept-Language': 'en' });
  expect(read.body.items.map((l: { title: string }) => l.title)).toContain('En français');
  expect((await narrator('POST', '/laws', parking({ title: {} }))).status).toBe(400);
  expect((await narrator('POST', '/laws', parking(only('xx', 'No')))).status).toBe(400);
  expect((await narrator('GET', '/catalogue')).body.languages).toEqual(['en', 'fr']);
});

const authorize = async (over: object) => {
  const res = await narrator('POST', '/authorizations', { authorityId: POWER, code: 'depot', ...over });
  expect(res.status, JSON.stringify(res.body)).toBe(201);
  return res.body;
};

test.each([
  ['the citizens of a power', { holderType: 'power', holderId: POWER }, () => up.belongs.set(PLAYER, [POWER])],
  [
    'who holds an office',
    { holderType: 'office', holderName: 'greffier' },
    () => (up.belongs.set(PLAYER, [POWER]), up.offices.set(PLAYER, 'Greffier')),
  ],
  ['the simulated citizens', { holderType: 'npcs' }, () => up.npcs.add(PLAYER)],
])('an authorisation can be given to %s', async (_name, holder, become) => {
  await write(parking({ subjects: ['player', 'npc'], exemptions: [{ type: 'authorization', code: 'depot' }] }));
  await authorize(holder);
  await see();
  expect((await player('GET', '/me/authorizations')).body.items).toEqual([]);
  become();
  expect(await letGo()).toEqual(['exempt']);
  expect((await player('GET', '/me/authorizations')).body.items).toMatchObject([{ code: 'depot', power: 'Power' }]);
});

test('an authorisation names whom its category calls for, and its holder is told', async () => {
  const wrong = async (holder: object) =>
    (await narrator('POST', '/authorizations', { authorityId: POWER, code: 'x', ...holder })).status;
  expect(await wrong({ holderType: 'player' })).toBe(400);
  expect(await wrong({ holderType: 'office', holderId: PLAYER })).toBe(400);
  expect(await wrong({ holderType: 'npcs', holderName: 'x' })).toBe(400);
  const given = await authorize({ holderType: 'player', holderId: PLAYER });
  await narrator('POST', `/authorizations/${given.id}/revoke`);
  expect(up.notifications).toMatchObject([
    { playerId: PLAYER, type: 'law.authorization', data: { code: 'depot', power: 'Power' } },
    { playerId: PLAYER, type: 'law.authorization_ended' },
  ]);
});

test('a law bears on the players, on the citizens, or on both', async () => {
  await write(parking());
  up.npcs.add(NARRATOR);
  await see();
  expect(await letGo({ playerId: NARRATOR })).toEqual(['subject']);
  await write(parking({ subjects: ['npc'] }));
  expect((await judge({ playerId: NARRATOR })).offences).toHaveLength(1);
});

test('stolen goods put back in time cost nothing', async () => {
  await write(law('theft', { graceMinutes: 5 }));
  const theft = { act: 'theft', measures: { goods: 'ingot.gold', kg: 40, from: 'warehouse', reserved: 'no' } };
  await see(theft);
  expect((await game('POST', '/offences/cleared', { act: 'theft', objectId: TRUCK })).body.dropped).toBe(1);
  await see(theft);
  await later();
  await settleDue();
  expect(up.balances.get(PLAYER)).toBe(1500);
});

test('bringing goods back is rewarded, once, by a power that can pay; it is no offence', async () => {
  const written = await write(
    law('return', {
      steps: [[{ type: 'reward', amount: 10, per: { attribute: 'kg', rate: 2, above: 0 } }, { type: 'praise', domain: 'transport', points: 3 }]],
    }),
  );
  up.treasuries.set(POWER, 100);
  const deed = { act: 'return', measures: { kg: 40, state: 'stolen' } };
  const first = await see(deed);
  await settleDue();
  await settleDue();
  expect(up.balances.get(PLAYER)).toBe(2090);
  expect(up.treasuries.get(POWER)).toBe(10);
  expect(up.standing).toEqual([{ playerId: PLAYER, domain: 'transport', amount: 3 }]);
  expect(await stored(first.id)).toMatchObject({ status: 'settled', rewardDue: 90, rewardPaid: 90, fineDue: 0 });
  expect((await player('GET', '/me/offences')).body.items).toEqual([]);
  expect((await narrator('POST', `/offences/${first.id}/pardon`)).status).toBe(409);

  await see(deed);
  await settleDue();
  expect(up.balances.get(PLAYER), 'the treasury is short').toBe(2090);
  expect(up.notifications.map((n) => [n.type, n.data.amount])).toEqual([['law.reward', 90], ['law.reward', 0]]);

  await narrator('PATCH', `/laws/${written.id}`, { enforced: false });
  up.treasuries.set(POWER, 1000);
  await see(deed);
  await settleDue();
  expect(up.balances.get(PLAYER), 'on trial').toBe(2090);
});

test('a game server that starts is told what is under way, and may say it is over', async () => {
  const written = await write(parking());
  await see();
  await see({ placeId: OTHER_VILLAGE, objectId: PLAYER });
  const { underWay } = (await game('GET', `/laws?placeIds=${VILLAGE}`)).body;
  expect(underWay).toEqual([{ act: 'parking', placeId: VILLAGE, playerId: PLAYER, objectId: TRUCK, lineId: written.lineId }]);
  expect((await game('POST', '/offences/cleared', underWay[0] && { act: 'parking', objectId: TRUCK, lineId: written.lineId })).body.dropped).toBe(1);
  expect((await game('GET', `/laws?placeIds=${VILLAGE}`)).body.underWay).toEqual([]);
});

// ── Everything together ──────────────────────────────────────────────────────

/** Every credit of the players and of the powers. */
const money = () => [...up.balances.values(), ...up.treasuries.values()].reduce((a, b) => a + b, 0);

test('what the game sends fits: real ids, the longest acts', async () => {
  const at = Math.floor(Date.now() / 1000);
  const { lineId } = await write(parking());
  await see({ key: `${lineId}:${TRUCK}:${PLAYER}:${at}`, lineId });
  await write(law('intrusion'));
  await see({ key: `intrusion:${TRUCK}:${PLAYER}:${at}`, act: 'intrusion', measures: { object: 'drawer' } });
});

test('through breakdowns, no credit is made nor lost, and the books say who paid what', async () => {
  const fines = await write(parking({ graceMinutes: 0, steps: [[fine(300)]] }));
  await write(law('return', { steps: [[{ type: 'reward', amount: 120 }]] }));
  const people = [PLAYER, NARRATOR, CORPORATION, TRUCK];
  people.forEach((p, i) => up.balances.set(p, [2000, 700, 40, 0][i]));
  up.treasuries.set(POWER, 500);
  const start = money();

  // Always the same draw, so that a failure can be played again.
  let seed = 7;
  const draw = (n: number) => (seed = (seed * 1103515245 + 12345) % 2147483648) % n;
  const legs = ['/wallet/debit', '/wallet/credit', '/politics', '/players'];
  for (let round = 0; round < 25; round++) {
    const good = draw(3) === 0;
    await see({ playerId: people[draw(4)], ...(good && { act: 'return', measures: { kg: 1, state: 'stolen' } }) });
    up.broken = draw(3) === 0 ? [legs[draw(4)]] : [];
    up.lostAnswers = draw(3) === 0 ? [legs[draw(2)]] : [];
    await db.update(offences).set({ claimedUntil: null });
    await settleDue();
  }
  up.broken = up.lostAnswers = [];
  await db.update(offences).set({ claimedUntil: null });
  await settleDue();

  const rows = await db.select().from(offences);
  expect(rows.map((o) => o.status)).toEqual(rows.map(() => 'settled'));
  expect(money()).toBe(start);
  const paid = rows.reduce((n, o) => n + (o.fineDebited ?? 0) - (o.rewardPaid ?? 0), 0);
  expect(up.treasuries.get(POWER)).toBe(500 + paid);
  expect(Math.min(...up.balances.values()), 'nobody is overdrawn').toBeGreaterThanOrEqual(0);
  const [figures] = (await narrator('GET', `/laws/${fines.id}`)).body.figures;
  expect(figures.fineDebited).toBe(rows.reduce((n, o) => n + (o.fineDebited ?? 0), 0));
});

test('a fine half taken when it is pardoned is given back whole', async () => {
  await write(parking({ graceMinutes: 0 }));
  const offence = await see();
  up.broken = ['/wallet/credit'];
  await settleDue();
  expect(up.balances.get(PLAYER), 'taken, not given to the power yet').toBe(1500);
  up.broken = [];
  await later();
  const pardon = async () => (await narrator('POST', `/offences/${offence.id}/pardon`)).status;
  expect(await pardon(), 'not in the middle').toBe(409);
  await settleDue();
  expect(await pardon()).toBe(200);
  expect(money()).toBe(2000);
  expect(up.balances.get(PLAYER)).toBe(2000);
});

test('a law repealed or put back on trial still judges what was done under it, as it was', async () => {
  const written = await write(parking());
  const first = await see();
  await narrator('PATCH', `/laws/${written.id}`, { enforced: false });
  const second = await see();
  const [current] = (await narrator('GET', '/laws')).body.items;
  await narrator('POST', `/laws/${current.id}/repeal`);
  await letGo();
  expect((await game('POST', '/offences/cleared', { act: 'parking', objectId: TRUCK, lineId: written.lineId })).body.dropped, 'can still be put right').toBe(2);
  await db.update(offences).set({ status: 'open' });
  await later();
  await settleDue();
  expect([(await stored(first.id)).status, (await stored(second.id)).status]).toEqual(['settled', 'observed']);
  expect(up.balances.get(PLAYER)).toBe(1500);
});

test('a player too poor for every level pays what they hold, and no more', async () => {
  await levels();
  up.balances.set(PLAYER, 150);
  for (const authorityId of [FEDERATION, COUNTRY, COMMUNE]) await write(parking({ authorityId, graceMinutes: 0, steps: [[fine(100)]] }));
  await judge();
  await settleDue();
  expect(up.balances.get(PLAYER)).toBe(0);
  expect(money()).toBe(150);
  expect(up.standing.length, 'the unpaid parts are lost as standing').toBe(2);
});

test('an authorisation taken back in the middle: only what follows is an offence', async () => {
  await write(parking({ exemptions: [{ type: 'authorization', code: 'depot' }] }));
  up.belongs.set(PLAYER, [POWER, CORPORATION]);
  up.offices.set(PLAYER, 'Greffier');
  for (const holder of [{ holderType: 'corporation', holderId: CORPORATION }, { holderType: 'office', holderName: 'Greffier' }]) {
    const given = await authorize(holder);
    expect(await letGo()).toEqual(['exempt']);
    await narrator('POST', `/authorizations/${given.id}/revoke`);
    await see();
  }
});

test('the message, the tablet and the panel tell the same fine', async () => {
  up.balances.set(PLAYER, 120);
  await write(parking({ graceMinutes: 0 }));
  await see();
  await settleDue();
  const told = up.notifications.at(-1)!.data;
  const [own] = (await player('GET', '/me/offences')).body.items;
  const [noted] = (await narrator('GET', `/offences?playerId=${PLAYER}`)).body.items;
  expect([told.amount, told.unpaid]).toEqual([120, 380]);
  for (const seen of [own, noted]) expect(seen).toMatchObject({ status: 'settled', fineDue: 500, fineDebited: 120 });
});

test('over in time but said late: dropped; the fine waits for the last word of the game', async () => {
  await write(parking());
  const over = async (secondsAgo: number) =>
    (await game('POST', '/offences/cleared', { act: 'parking', objectId: TRUCK, endedAt: new Date(Date.now() - secondsAgo * 1000).toISOString() })).body.dropped;
  const dueAgo = (seconds: number) => db.update(offences).set({ dueAt: new Date(Date.now() - seconds * 1000), createdAt: new Date(Date.now() - 600_000) });
  await see();
  await dueAgo(30);
  expect(await settleDue()).toEqual({ settled: 0, failed: 0 });
  expect(await over(10), 'left after the delay').toBe(0);
  expect(await over(50), 'left before').toBe(1);
  await see();
  await dueAgo(100);
  expect(await settleDue()).toEqual({ settled: 1, failed: 0 });
  expect(await over(200), 'too late to say so').toBe(0);
});
