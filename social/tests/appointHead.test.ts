/**
 * A village's vacant head office goes to an NPC member (population plan, lot 7): `transferPoliticalHead` needs the
 * sitting head, so a commune created without one, or whose head died, could never get one. In-process PGlite.
 */
import type { Server } from 'http';
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';

import { startTestApp } from './helpers/testApp.js';

vi.mock('../src/db/connection.js', async () => (await import('./helpers/testDb.js')).createTestDb());

const { db } = await import('../src/db/connection.js');
const { playerProfiles, politicalEntities } = await import('../src/db/schema/index.js');
const { createPoliticalEntity } = await import('../src/services/politics.service.js');

const NPC = '1a8b7c6d-5e4f-4a3b-b2c1-0d9e8f7a6b01';
const OTHER_NPC = '1a8b7c6d-5e4f-4a3b-b2c1-0d9e8f7a6b02';
const PLAYER = '1a8b7c6d-5e4f-4a3b-b2c1-0d9e8f7a6b03';
const ROLES = 'social:politics:write';

let server: Server;
let baseUrl: string;

async function call(path: string, method: string, body?: unknown, roles: string = ROLES) {
  const res = await fetch(`${baseUrl}${path}`, {
    method,
    headers: { 'content-type': 'application/json', 'x-test-client': 'svc-game', 'x-test-roles': roles },
    body: body === undefined ? undefined : JSON.stringify(body),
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
  await db.delete(politicalEntities);
  await db.delete(playerProfiles);
  await db.insert(playerProfiles).values([
    { playerId: NPC, displayName: 'Maire', entityType: 'npc' },
    { playerId: OTHER_NPC, displayName: 'Marchand', entityType: 'npc' },
    { playerId: PLAYER, displayName: 'Joueur' },
  ]);
});

describe('POST /api/internal/politics/:entityId/appoint-head', () => {
  it('gives a vacant head office to an NPC member, once', async () => {
    const commune = await createPoliticalEntity(null, { type: 'commune', name: 'Village test' });
    expect(commune.headId).toBeNull();
    const add = (id: string) => call(`/api/internal/players/${id}/politics`, 'PUT', { entityId: commune.id });
    expect((await add(NPC)).status).toBe(200);
    expect((await add(OTHER_NPC)).status).toBe(200);

    const ok = await call(`/api/internal/politics/${commune.id}/appoint-head`, 'POST', { playerId: NPC });
    expect(ok.status).toBe(200);
    expect(ok.body.headId).toBe(NPC);

    // Not vacant any more: the second NPC cannot take it (a transfer by the head is the way then).
    const again = await call(`/api/internal/politics/${commune.id}/appoint-head`, 'POST', { playerId: OTHER_NPC });
    expect(again.status).toBe(409);
  });

  it('keeps in whose name the head was named, and refuses an unknown appointing entity', async () => {
    const commune = await createPoliticalEntity(null, { type: 'commune', name: 'Village test 3' });
    const ares = await createPoliticalEntity(null, { type: 'federation', name: 'ARES test' });
    await call(`/api/internal/players/${NPC}/politics`, 'PUT', { entityId: commune.id });
    const path = `/api/internal/politics/${commune.id}/appoint-head`;
    expect((await call(path, 'POST', { playerId: NPC, appointedBy: '00000000-0000-0000-0000-000000000000' })).status).toBe(404);
    const ok = await call(path, 'POST', { playerId: NPC, appointedBy: ares.id });
    expect(ok.status).toBe(200);
    const { politicalActivity } = await import('../src/db/schema/index.js');
    const rows = await db.select().from(politicalActivity);
    const appointed = rows.find((r: { kind?: string; type?: string }) => (r.kind ?? r.type) === 'head_appointed');
    expect(JSON.stringify(appointed)).toContain(ares.id);
  });

  it('lets a sovereign power replace an NPC head, never a player head, and is idempotent for the sitting head', async () => {
    const commune = await createPoliticalEntity(null, { type: 'commune', name: 'Village test 4' });
    const add = (id: string) => call(`/api/internal/players/${id}/politics`, 'PUT', { entityId: commune.id });
    await add(NPC);
    await add(OTHER_NPC);
    const path = `/api/internal/politics/${commune.id}/appoint-head`;
    expect((await call(path, 'POST', { playerId: NPC })).status).toBe(200);
    expect((await call(path, 'POST', { playerId: NPC })).body.headId).toBe(NPC); // already the head
    expect((await call(path, 'POST', { playerId: OTHER_NPC })).status).toBe(409); // not without replaceNpc
    const swapped = await call(path, 'POST', { playerId: OTHER_NPC, replaceNpc: true });
    expect(swapped.status).toBe(200);
    expect(swapped.body.headId).toBe(OTHER_NPC);

    const ruled = await createPoliticalEntity(PLAYER, { type: 'commune', name: 'Ville de joueur' });
    await call(`/api/internal/players/${NPC}/politics`, 'PUT', { entityId: ruled.id });
    expect((await call(`/api/internal/politics/${ruled.id}/appoint-head`, 'POST', { playerId: NPC, replaceNpc: true })).status).toBe(409);
  });

  it('revokes an NPC head only, and only the one named', async () => {
    const commune = await createPoliticalEntity(null, { type: 'commune', name: 'Village test 5' });
    await call(`/api/internal/players/${NPC}/politics`, 'PUT', { entityId: commune.id });
    await call(`/api/internal/politics/${commune.id}/appoint-head`, 'POST', { playerId: NPC });
    const path = `/api/internal/politics/${commune.id}/revoke-head`;
    expect((await call(path, 'POST', { playerId: OTHER_NPC })).status).toBe(409); // not the head: a late call
    const ok = await call(path, 'POST', { playerId: NPC });
    expect(ok.status).toBe(200);
    expect(ok.body.headId).toBeNull();
    expect((await call(path, 'POST', { playerId: NPC })).status).toBe(409); // already vacant
    // The head office can be given again afterwards.
    expect((await call(`/api/internal/politics/${commune.id}/appoint-head`, 'POST', { playerId: NPC })).status).toBe(200);

    const ruled = await createPoliticalEntity(PLAYER, { type: 'commune', name: 'Ville de joueur 2' });
    expect((await call(`/api/internal/politics/${ruled.id}/revoke-head`, 'POST', { playerId: PLAYER })).status).toBe(400);
    expect((await call(path, 'POST', { playerId: NPC }, 'social:profile:read')).status).toBe(403);
  });

  it('refuses a player, a non-member, an unknown entity and a missing role', async () => {
    const commune = await createPoliticalEntity(null, { type: 'commune', name: 'Village test 2' });
    const path = `/api/internal/politics/${commune.id}/appoint-head`;
    expect((await call(path, 'POST', { playerId: PLAYER })).status).toBe(400);
    expect((await call(path, 'POST', { playerId: NPC })).status).toBe(404);
    expect((await call('/api/internal/politics/00000000-0000-0000-0000-000000000000/appoint-head', 'POST', { playerId: NPC })).status).toBe(404);
    expect((await call(path, 'POST', { playerId: NPC }, 'social:profile:read')).status).toBe(403);
  });
});
