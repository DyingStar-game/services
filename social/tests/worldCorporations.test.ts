/** A company of the world is created once, with a vacant head an NPC may hold. In-process PGlite. */
import type { Server } from 'http';
import { eq } from 'drizzle-orm';
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';

import { startTestApp } from './helpers/testApp.js';

vi.mock('../src/db/connection.js', async () => (await import('./helpers/testDb.js')).createTestDb());

const { db } = await import('../src/db/connection.js');
const { corporationMembers, corporations, playerProfiles } = await import('../src/db/schema/index.js');
const { addNpcCorporationMember, createCorporation } = await import('../src/services/corporations.service.js');

const NPC = '1a8b7c6d-5e4f-4a3b-b2c1-0d9e8f7a6b01';
const OTHER = '1a8b7c6d-5e4f-4a3b-b2c1-0d9e8f7a6b02';
const PLAYER = '1a8b7c6d-5e4f-4a3b-b2c1-0d9e8f7a6b03';

let server: Server;
let baseUrl: string;

async function call(path: string, method: string, body?: unknown) {
  const res = await fetch(`${baseUrl}/api/internal/corporations${path}`, {
    method,
    headers: { 'content-type': 'application/json', 'x-test-client': 'svc-game', 'x-test-roles': 'social:corporation:write' },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  return { status: res.status, body: await res.json().catch(() => null) };
}
const mining = () => call('/by-ticker/AMIN', 'PUT', { name: 'ARES Mining', ceoTitle: 'Généralissime' });

beforeAll(async () => {
  ({ baseUrl, server } = await startTestApp());
});
afterAll(() => {
  server.close();
});
beforeEach(async () => {
  await db.delete(corporations);
  await db.delete(playerProfiles);
  await db.insert(playerProfiles).values([
    { playerId: NPC, displayName: 'Tête', entityType: 'npc' },
    { playerId: OTHER, displayName: 'Autre', entityType: 'npc' },
    { playerId: PLAYER, displayName: 'Joueur' },
  ]);
});

describe('companies of the world', () => {
  it('are created once, with nobody at their head', async () => {
    const first = await mining();
    expect([first.status, first.body.ceoId, first.body.recruitment]).toEqual([201, null, 'closed']);
    const again = await mining();
    expect([again.status, again.body.id]).toEqual([200, first.body.id]);
    const child = await call('/by-ticker/ASUB', 'PUT', { name: 'ARES Sub', parentId: first.body.id });
    expect(child.body.parentId).toBe(first.body.id);
    expect((await call(`/${first.body.id}`, 'PATCH', { name: 'Other' })).body.error).toBe('NO_CEO');
  });

  it('take an NPC as their head, then another, and are vacant again', async () => {
    const { id } = (await mining()).body;
    expect((await call(`/${id}/appoint-ceo`, 'POST', { playerId: NPC })).body.ceoId).toBe(NPC);
    expect((await call(`/${id}/appoint-ceo`, 'POST', { playerId: NPC })).status).toBe(200);
    expect((await call(`/${id}/appoint-ceo`, 'POST', { playerId: OTHER })).body.ceoId).toBe(OTHER);
    expect((await call(`/${id}/revoke-ceo`, 'POST', { playerId: NPC })).status).toBe(409);
    const members = () => db.select().from(corporationMembers).where(eq(corporationMembers.corporationId, id));
    expect((await members()).map((m) => m.playerId)).toEqual([OTHER]);
    expect((await call(`/${id}/revoke-ceo`, 'POST', { playerId: OTHER })).body.ceoId).toBeNull();
    expect(await members()).toEqual([]);
  });

  it('never lose a player at their head, nor take one', async () => {
    const mine = await createCorporation(PLAYER, { name: 'Mine à moi', ticker: 'MOI' });
    expect((await call(`/${mine.id}/appoint-ceo`, 'POST', { playerId: NPC })).status).toBe(409);
    const { id } = (await mining()).body;
    expect((await call(`/${id}/appoint-ceo`, 'POST', { playerId: PLAYER })).status).toBeGreaterThanOrEqual(400);
  });

  it('leave the players their corporations, whatever is asked in the name of an NPC', async () => {
    const mine = await createCorporation(PLAYER, { name: 'Mine à moi', ticker: 'AMIN' });
    expect((await mining()).status).toBe(409);
    await addNpcCorporationMember(mine.id, NPC);
    expect((await call(`/${mine.id}/transfer`, 'POST', { playerId: NPC })).status).toBe(409);
    await db.update(corporations).set({ ceoId: null }).where(eq(corporations.id, mine.id));
    expect((await call(`/${mine.id}/appoint-ceo`, 'POST', { playerId: NPC })).status).toBe(409);
    const [after] = await db.select().from(corporations).where(eq(corporations.id, mine.id));
    expect([after.ceoId, after.world]).toEqual([null, false]);
  });
});
