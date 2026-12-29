/**
 * Corporation roster: every member with their rank and whether it holds one action. Economie's payroll
 * pays by it; it read its own, never-filled copy of the members and paid nobody while answering
 * "payroll done" (playtest report 2026-12-19).
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../src/db/connection.js', async () => (await import('./helpers/testDb.js')).createTestDb());

const { db } = await import('../src/db/connection.js');
const { corporationMembers, corporationRanks, corporations, playerProfiles } = await import('../src/db/schema/index.js');
const { corporationRoster } = await import('../src/services/authorize.service.js');

const CEO = '11111111-1111-4111-8111-111111111111';
const TREASURER = '22222222-2222-4222-8222-222222222222';
const MEMBER = '33333333-3333-4333-8333-333333333333';
const STAFF = '44444444-4444-4444-8444-444444444444';
const TREASURY = 'economie:treasury:manage';

let corporationId = '';

beforeEach(async () => {
  await db.delete(corporationMembers);
  await db.delete(corporationRanks);
  await db.delete(corporations);
  await db.delete(playerProfiles);
  await db.insert(playerProfiles).values([
    { playerId: CEO, displayName: 'nainsistepas' },
    { playerId: TREASURER, displayName: 'ddurieux' },
    { playerId: MEMBER, displayName: 'KiFouine' },
    { playerId: STAFF, displayName: 'Comptable', entityType: 'npc' },
  ]);
  const [corporation] = await db.insert(corporations).values({ name: "L'Exilée", ticker: 'EXIL', ceoId: CEO }).returning();
  corporationId = corporation.id;
  const [ceo, treasurer, member] = await db
    .insert(corporationRanks)
    .values([
      { corporationId, name: 'CEO', priority: 100, isCeo: true },
      { corporationId, name: 'Trésorier', priority: 50, permissions: [TREASURY] },
      { corporationId, name: 'Member', priority: 0, isDefault: true },
    ])
    .returning();
  await db.insert(corporationMembers).values([
    { corporationId, playerId: CEO, rankId: ceo.id },
    { corporationId, playerId: TREASURER, rankId: treasurer.id },
    { corporationId, playerId: MEMBER, rankId: member.id },
    { corporationId, playerId: STAFF, rankId: member.id },
  ]);
});

describe('corporation roster', () => {
  it('lists every member, highest rank first, with whether their rank holds the action', async () => {
    const roster = await corporationRoster(corporationId, TREASURY);
    expect(roster.map((m) => [m.playerId, m.leader, m.allowed])).toEqual([
      [CEO, true, true],
      [TREASURER, false, true],
      [MEMBER, false, false],
      [STAFF, false, false],
    ]);
    expect(roster[1].role).toBe('Trésorier');
  });

  it('says which members are NPCs (their wallet is not a player one)', async () => {
    const roster = await corporationRoster(corporationId, TREASURY);
    expect(roster.find((m) => m.playerId === STAFF)?.entityType).toBe('npc');
    expect(roster.find((m) => m.playerId === MEMBER)?.entityType).toBe('player');
  });

  it('is empty for a corporation nobody belongs to', async () => {
    await db.delete(corporationMembers);
    expect(await corporationRoster(corporationId, TREASURY)).toEqual([]);
  });
});
