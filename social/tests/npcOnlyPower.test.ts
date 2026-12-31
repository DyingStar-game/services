/** A power may keep its offices and companies for NPCs; players still live there. In-process PGlite. */
import type { Server } from 'http';
import { eq } from 'drizzle-orm';
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';

import { startTestApp } from './helpers/testApp.js';

vi.mock('../src/db/connection.js', async () => (await import('./helpers/testDb.js')).createTestDb());

const { db } = await import('../src/db/connection.js');
const { corporations, playerProfiles, politicalEntities, politicalOffices } = await import('../src/db/schema/index.js');
const politics = await import('../src/services/politics.service.js');
const { addCorporationMember, ensureWorldCorporation } = await import('../src/services/corporations.service.js');

const NPC = '1a8b7c6d-5e4f-4a3b-b2c1-0d9e8f7a6b01';
const CLERK = '1a8b7c6d-5e4f-4a3b-b2c1-0d9e8f7a6b02';
const PLAYER = '1a8b7c6d-5e4f-4a3b-b2c1-0d9e8f7a6b03';

let server: Server;
let baseUrl: string;

async function call(path: string, method: string, body?: unknown) {
  const res = await fetch(`${baseUrl}/api/internal${path}`, {
    method,
    headers: { 'content-type': 'application/json', 'x-test-client': 'svc-game', 'x-test-roles': 'social:politics:write' },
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
  await db.delete(corporations);
  await db.delete(politicalEntities);
  await db.delete(playerProfiles);
  await db.insert(playerProfiles).values([
    { playerId: NPC, displayName: 'Chef', entityType: 'npc' },
    { playerId: CLERK, displayName: 'Greffière', entityType: 'npc' },
    { playerId: PLAYER, displayName: 'Joueur' },
  ]);
});

/** A village under a power, headed by an NPC. */
async function village(npcOnly: boolean) {
  const power = await politics.createPoliticalEntity(null, { type: 'federation', name: 'ARES' });
  const site = await politics.createPoliticalEntity(NPC, { type: 'commune', name: 'M1' });
  await politics.setPoliticalEntityParentAsSystem(site.id, power.id);
  expect((await call(`/politics/${power.id}/npc-only`, 'PUT', { npcOnly })).body.npcOnly).toBe(npcOnly);
  const offices = await db.select().from(politicalOffices).where(eq(politicalOffices.entityId, site.id));
  return { power, site, deputy: offices.find((o) => o.name === 'Deputy')! };
}

describe('a power that keeps its offices for NPCs', () => {
  it('has players as residents, never in an office', async () => {
    const { site, deputy } = await village(true);
    await expect(politics.addPoliticalMember(site.id, NPC, PLAYER, deputy.id)).rejects.toMatchObject({ status: 403 });
    await politics.addPoliticalMember(site.id, NPC, PLAYER);
    await expect(politics.setPoliticalMemberOffice(site.id, NPC, PLAYER, deputy.id)).rejects.toMatchObject({ status: 403 });
    await expect(politics.transferPoliticalHead(site.id, NPC, PLAYER)).rejects.toMatchObject({ status: 403 });
  });

  it('is not joined with a commune of players', async () => {
    const { power } = await village(true);
    const mine = await politics.createPoliticalEntity(PLAYER, { type: 'commune', name: 'À nous' });
    await expect(politics.setPoliticalEntityParent(mine.id, PLAYER, power.id)).rejects.toMatchObject({ status: 403 });
  });

  it('has no player in its companies', async () => {
    const { power } = await village(true);
    const { corporation } = await ensureWorldCorporation('AMIN', { name: 'ARES Mining', politicalEntityId: power.id });
    await expect(addCorporationMember(corporation.id, PLAYER, PLAYER)).rejects.toMatchObject({ status: 403 });
  });

  it('gives its offices to NPCs, by title', async () => {
    const { site } = await village(true);
    const named = await call(`/players/${CLERK}/politics`, 'PUT', { entityId: site.id, office: 'Deputy' });
    expect(named.status).toBe(200);
    expect((await politics.getPoliticalMembership(site.id, CLERK))?.office.name).toBe('Deputy');
    expect((await call(`/players/${NPC}/politics`, 'PUT', { entityId: site.id, office: 'Nobody' })).status).toBe(409);
  });

  it('any other power is open to players', async () => {
    const { site, deputy } = await village(false);
    await politics.addPoliticalMember(site.id, NPC, PLAYER, deputy.id);
    expect((await politics.transferPoliticalHead(site.id, NPC, PLAYER)).headId).toBe(PLAYER);
  });
});
