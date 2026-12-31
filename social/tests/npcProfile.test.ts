/**
 * An NPC reads its own profile with its own account (`GET /me`): its verified token has the realm role `npc`, so the
 * profile is an NPC's. Kept as a player's, it could hold no office: no mayor was ever appointed.
 */
import type { Server } from 'http';
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';

import { startTestApp } from './helpers/testApp.js';

vi.mock('../src/db/connection.js', async () => (await import('./helpers/testDb.js')).createTestDb());

const { db } = await import('../src/db/connection.js');
const { playerProfiles, politicalEntities } = await import('../src/db/schema/index.js');
const { ensureProfile, entityTypeOf } = await import('../src/services/profiles.service.js');
const { createPoliticalEntity } = await import('../src/services/politics.service.js');

const NPC = '1a8b7c6d-5e4f-4a3b-b2c1-0d9e8f7a6b11';
const PLAYER = '1a8b7c6d-5e4f-4a3b-b2c1-0d9e8f7a6b12';

let server: Server;
let baseUrl: string;

beforeAll(async () => {
  ({ baseUrl, server } = await startTestApp());
});

afterAll(() => {
  server.close();
});

beforeEach(async () => {
  await db.delete(politicalEntities);
  await db.delete(playerProfiles);
});

describe('the profile of an NPC that comes with its own account', () => {
  it('tells an NPC by the realm role of its token', () => {
    expect(entityTypeOf(['offline_access', 'npc'])).toBe('npc');
    expect(entityTypeOf(['offline_access'])).toBe('player');
  });

  it('is an NPC profile, also when it was first kept as a player', async () => {
    expect((await ensureProfile(NPC, 'Maire', 'npc')).entityType).toBe('npc');
    expect((await ensureProfile(PLAYER, 'Marchand')).entityType).toBe('player');
    expect((await ensureProfile(PLAYER, 'Marchand', 'npc')).entityType).toBe('npc');
    expect((await ensureProfile(PLAYER, 'Marchand')).entityType).toBe('npc');
  });

  it('may then hold an office', async () => {
    const entity = await createPoliticalEntity(null, { name: 'Commune', type: 'commune' });
    await ensureProfile(NPC, 'Maire');
    const call = () =>
      fetch(`${baseUrl}/api/internal/players/${NPC}/politics`, {
        method: 'PUT',
        headers: { 'content-type': 'application/json', 'x-test-client': 'svc-npc-client', 'x-test-roles': 'social:politics:write' },
        body: JSON.stringify({ entityId: entity.id }),
      });
    expect((await call()).status).toBe(400);
    await ensureProfile(NPC, 'Maire', 'npc');
    expect((await call()).status).toBe(200);
  });
});
