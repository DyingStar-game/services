/**
 * The creator of a player mission is told when another player accepts it; a mission a service
 * made tells nobody. Social is mocked; the database is an in-process PGlite.
 */
import type { Server } from 'http';
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';

import { startTestApp } from './helpers/testApp.js';

const A = '9a8b7c6d-5e4f-4a3b-b2c1-0d9e8f7a6b5c';
const B = '1b2c3d4e-5f6a-4b7c-8d9e-0f1a2b3c4d5e';

const social = vi.hoisted(() => ({ notifyPlayer: vi.fn() }));

vi.mock('../src/db/connection.js', async () => (await import('./helpers/testDb.js')).createTestDb());
vi.mock('../src/services/social.client.js', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../src/services/social.client.js')>()),
  notifyPlayer: social.notifyPlayer,
}));

const { eq } = await import('drizzle-orm');
const { db } = await import('../src/db/connection.js');
const { missions, missionAssignments } = await import('../src/db/schema/index.js');
const { playerCreatorOf } = await import('../src/services/assignments.service.js');

let server: Server;
let baseUrl: string;

/** A one-slot manual mission, made through the internal API (so by a service). */
async function aMission(): Promise<string> {
  const res = await fetch(`${baseUrl}/api/internal/missions`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'x-test-roles': 'mission:read,mission:write' },
    body: JSON.stringify({
      title: 'Save me',
      category: 'divers',
      maxAssignees: 1,
      autoComplete: false,
      objectives: [{ type: 'manual', title: 'Come', targetQuantity: 1 }],
    }),
  });
  return ((await res.json()) as { mission: { id: string } }).mission.id;
}

async function accept(player: string, id: string): Promise<number> {
  const res = await fetch(`${baseUrl}/api/missions/${id}/accept`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'x-test-player-id': player },
    body: '{}',
  });
  return res.status;
}

beforeAll(async () => {
  ({ server, baseUrl } = await startTestApp());
});
afterAll(() => server?.close());
beforeEach(async () => {
  await db.delete(missionAssignments);
  social.notifyPlayer.mockReset().mockResolvedValue(undefined);
});

describe('the creator of a player mission', () => {
  it('is told who accepted it', async () => {
    const id = await aMission();
    await db.update(missions).set({ createdBy: A }).where(eq(missions.id, id));
    expect(await accept(B, id)).toBe(201);
    expect(social.notifyPlayer).toHaveBeenCalledWith(A, {
      type: 'mission.accepted',
      data: { missionId: id, title: 'Save me', playerId: B, holderType: 'player' },
    });
  });

  it('is nobody when a service made the mission', async () => {
    const id = await aMission();
    expect(await accept(B, id)).toBe(201);
    expect(social.notifyPlayer).not.toHaveBeenCalledWith(expect.anything(), expect.objectContaining({ type: 'mission.accepted' }));
  });

  it('is read from a player id only', () => {
    expect(playerCreatorOf({ createdBy: A })).toBe(A);
    expect(playerCreatorOf({ createdBy: 'svc-godotserver' })).toBeNull();
    expect(playerCreatorOf({ createdBy: null })).toBeNull();
  });
});
