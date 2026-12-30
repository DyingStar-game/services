/**
 * Announcements: who is in game and in the area gets them, nobody else. The database is an
 * in-process PGlite; Valkey is not configured (presence is read from the database).
 */
import type { Server } from 'http';
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';

import { startTestApp } from './helpers/testApp.js';

const sent = vi.hoisted(() => [] as { playerId: string; payload: string }[]);

vi.mock('../src/db/connection.js', async () => (await import('./helpers/testDb.js')).createTestDb());
vi.mock('../src/mqtt/publisher.js', () => ({
  mqttConfigured: () => true,
  publishNotification: (playerId: string, payload: string) => {
    sent.push({ playerId, payload });
    return Promise.resolve(true);
  },
}));

const { db } = await import('../src/db/connection.js');
const { playerProfiles, playerPresence } = await import('../src/db/schema/index.js');

const R = 6_000_000;
const id = (n: number) => `9a8b7c6d-5e4f-4a3b-b2c1-00000000000${n}`;
const [NEAR, HIGH, FAR, ELSEWHERE, OFFLINE, LOST] = [1, 2, 3, 4, 5, 6].map(id);
const at = (scene: string, x: number, height = R) => ({ scene, position: { x, y: 0, z: height } });

let server: Server;
let baseUrl: string;

async function call(path: string, body: unknown, roles = 'social:notify:write') {
  const res = await fetch(`${baseUrl}/api/internal${path}`, {
    method: 'POST',
    headers: { 'content-type': 'application/json', 'x-test-client': 'svc-admin', 'x-test-roles': roles },
    body: JSON.stringify(body),
  });
  return { status: res.status, body: await res.json().catch(() => null) };
}

beforeAll(async () => {
  ({ baseUrl, server } = await startTestApp());
});

afterAll(() => {
  server.close();
});

beforeEach(async () => {
  sent.length = 0;
  await db.delete(playerPresence);
  await db.delete(playerProfiles);
  const rows = [
    { playerId: NEAR, status: 'online' as const, location: at('tarsis_3', 300) },
    // Over the same place, two kilometres up.
    { playerId: HIGH, status: 'mission' as const, location: at('tarsis_3', 100, R + 2_000) },
    { playerId: FAR, status: 'online' as const, location: at('tarsis_3', 5_000) },
    { playerId: ELSEWHERE, status: 'online' as const, location: at('tarsis_4', 0) },
    { playerId: OFFLINE, status: 'offline' as const, location: at('tarsis_3', 0) },
    { playerId: LOST, status: 'online' as const, location: null },
  ];
  await db.insert(playerProfiles).values(rows.map(({ playerId }, n) => ({ playerId, displayName: `Tester ${n}` })));
  await db.insert(playerPresence).values(rows.map((row) => ({ ...row, updatedAt: new Date() })));
});

const area = { scene: 'tarsis_3', position: { x: 0, y: 0, z: R }, radiusM: 500 };
const told = () => sent.map((s) => s.playerId).sort();

describe('POST /api/internal/announcements', () => {
  it('reaches everybody in game, with one and the same envelope', async () => {
    const { status, body } = await call('/announcements', { type: 'staff.announcement', body: 'Storm tonight.' });
    expect(status).toBe(200);
    expect(body).toEqual({ audience: 5, delivered: 5 });
    expect(told()).toEqual([NEAR, HIGH, FAR, ELSEWHERE, LOST]);
    expect(new Set(sent.map((s) => s.payload)).size).toBe(1);
    expect(JSON.parse(sent[0].payload)).toMatchObject({ type: 'staff.announcement', body: 'Storm tonight.' });
  });

  it('reaches only those around the place, however high they are', async () => {
    const { body } = await call('/announcements', { type: 'staff.announcement', body: 'Leave the square.', area });
    expect(body).toEqual({ audience: 2, delivered: 2 });
    expect(told()).toEqual([NEAR, HIGH]);
    expect(sent[0].payload).not.toContain('radiusM');
  });

  it('counts them beforehand without a word sent', async () => {
    expect((await call('/announcements/preview', { area })).body).toEqual({ audience: 2 });
    expect((await call('/announcements/preview', {})).body).toEqual({ audience: 5 });
    expect(sent).toEqual([]);
  });

  it('is refused without the role, or with an area of no size', async () => {
    expect((await call('/announcements', { type: 'x' }, 'social:profile:read')).status).toBe(403);
    expect((await call('/announcements', { type: 'x', area: { ...area, radiusM: 0 } })).status).toBe(400);
    expect(sent).toEqual([]);
  });
});

describe('GET /api/internal/players/online', () => {
  const online = (roles: string) =>
    fetch(`${baseUrl}/api/internal/players/online`, { headers: { 'x-test-client': 'svc-admin', 'x-test-roles': roles } });

  it('tells who is in game and what they do, and nobody else', async () => {
    const { players } = (await (await online('social:profile:read')).json()) as { players: { playerId: string; status: string }[] };
    expect(new Set(players.map((p) => p.playerId))).toEqual(new Set([NEAR, HIGH, FAR, ELSEWHERE, LOST]));
    expect(players.find((p) => p.playerId === HIGH)).toEqual({ playerId: HIGH, status: 'mission' });
    expect((await online('social:notify:write')).status).toBe(403);
  });
});
