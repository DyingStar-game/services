/** A power may have its own titles for its offices; what somebody has changed by hand is left alone. In-process PGlite. */
import type { Server } from 'http';
import { eq } from 'drizzle-orm';
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';

import { startTestApp } from './helpers/testApp.js';

vi.mock('../src/db/connection.js', async () => (await import('./helpers/testDb.js')).createTestDb());

const { db } = await import('../src/db/connection.js');
const { playerProfiles, politicalEntities, politicalMembers, politicalOffices } = await import('../src/db/schema/index.js');
const { createPoliticalEntity } = await import('../src/services/politics.service.js');

const NPC = '1a8b7c6d-5e4f-4a3b-b2c1-0d9e8f7a6b01';
const OTHER = '1a8b7c6d-5e4f-4a3b-b2c1-0d9e8f7a6b02';
const OFFICES = [
  { name: 'Directeur de site', isHead: true },
  { name: 'Second', priority: 50, permissions: ['manage_members'] },
  { name: 'Géomètre', priority: 20 },
  { name: 'Greffier', priority: 20 },
  { name: 'Résident', isDefault: true },
];

let server: Server;
let baseUrl: string;

async function call(path: string, method: string, body?: unknown) {
  const res = await fetch(`${baseUrl}${path}`, {
    method,
    headers: {
      'content-type': 'application/json',
      'x-test-client': 'svc-game',
      'x-test-roles': 'social:politics:write,social:politics:read',
    },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  return { status: res.status, body: await res.json().catch(() => null) };
}

const officesOf = (id: string) => db.select().from(politicalOffices).where(eq(politicalOffices.entityId, id));
const namesOf = async (id: string) => (await officesOf(id)).map((o) => o.name).sort();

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
    { playerId: NPC, displayName: 'Directeur', entityType: 'npc' },
    { playerId: OTHER, displayName: 'Habitant', entityType: 'npc' },
  ]);
});

describe('offices of a power that has its own titles', () => {
  it('replace the usual ones of an existing entity, whose members keep their place', async () => {
    const m = await createPoliticalEntity(NPC, { type: 'commune', name: 'M2' });
    await call(`/api/internal/players/${OTHER}/politics`, 'PUT', { entityId: m.id });
    const path = `/api/internal/politics/${m.id}/offices`;
    expect((await call(`/api/internal/politics/${m.id}`, 'GET')).body.headTitle).toBe('Mayor');
    expect((await call(path, 'PUT', { offices: OFFICES })).body).toEqual({ adopted: true });
    expect((await call(`/api/internal/politics/${m.id}`, 'GET')).body.headTitle).toBe('Directeur de site');
    expect(await namesOf(m.id)).toEqual(OFFICES.map((o) => o.name).sort());
    const offices = await officesOf(m.id);
    const held = await db.select().from(politicalMembers).where(eq(politicalMembers.entityId, m.id));
    const titleOf = (id: string) => offices.find((o) => o.id === held.find((h) => h.playerId === id)!.officeId)!.name;
    expect([titleOf(NPC), titleOf(OTHER)]).toEqual(['Directeur de site', 'Résident']);
    expect((await call(path, 'PUT', { offices: OFFICES })).body).toEqual({ adopted: false });
  });

  it('leave alone what somebody has changed, and are refused without one head and one default', async () => {
    const m = await createPoliticalEntity(NPC, { type: 'commune', name: 'M3' });
    await db.update(politicalOffices).set({ name: 'Sheriff' }).where(eq(politicalOffices.name, 'Deputy'));
    const path = `/api/internal/politics/${m.id}/offices`;
    expect((await call(path, 'PUT', { offices: OFFICES })).body).toEqual({ adopted: false });
    expect(await namesOf(m.id)).toContain('Sheriff');
    expect((await call(path, 'PUT', { offices: OFFICES.slice(1) })).status).toBe(400);
    expect((await call(path, 'PUT', { offices: [...OFFICES, OFFICES[2]] })).status).toBe(400);
  });
});
