/**
 * Radio channels as a chain of command: the squad's, and the one of a corporation's leaders.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../src/db/connection.js', async () => (await import('./helpers/testDb.js')).createTestDb());

const { db } = await import('../src/db/connection.js');
const { corporationMembers, corporationRanks, corporations, groupMembers, groups, playerProfiles } = await import(
  '../src/db/schema/index.js'
);
const { getRadioChannels } = await import('../src/services/radio.service.js');

const CEO = '11111111-1111-4111-8111-111111111111';
const OFFICER = '22222222-2222-4222-8222-222222222222';
const LEADER = '33333333-3333-4333-8333-333333333333';
const MEMBER = '44444444-4444-4444-8444-444444444444';
const STRANGER = '55555555-5555-4555-8555-555555555555';

beforeEach(async () => {
  for (const table of [groupMembers, groups, corporationMembers, corporationRanks, corporations, playerProfiles]) {
    await db.delete(table);
  }
  await db
    .insert(playerProfiles)
    .values([CEO, OFFICER, LEADER, MEMBER, STRANGER].map((playerId, i) => ({ playerId, displayName: `Player ${i}` })));
  const [{ id: corporationId }] = await db.insert(corporations).values({ name: 'Exil', ticker: 'EXIL', ceoId: CEO }).returning();
  const [ceo, officer, member] = await db
    .insert(corporationRanks)
    .values([
      { corporationId, name: 'CEO', priority: 100, isCeo: true },
      { corporationId, name: 'Officer', priority: 50, permissions: ['manage_members' as const] },
      { corporationId, name: 'Member', priority: 0, isDefault: true },
    ])
    .returning();
  await db.insert(corporationMembers).values([
    { corporationId, playerId: CEO, rankId: ceo.id },
    { corporationId, playerId: OFFICER, rankId: officer.id },
    { corporationId, playerId: LEADER, rankId: member.id },
    { corporationId, playerId: MEMBER, rankId: member.id },
  ]);
  const [ours, theirs] = await db
    .insert(groups)
    .values([
      { name: 'Alpha', ownerId: LEADER },
      { name: 'Outsiders', ownerId: STRANGER },
    ])
    .returning();
  await db.insert(groupMembers).values([
    { groupId: ours.id, playerId: LEADER },
    { groupId: ours.id, playerId: MEMBER },
    { groupId: theirs.id, playerId: STRANGER },
  ]);
});

describe('radio channels', () => {
  it('puts a squad leader on both', async () => {
    const { squad, command } = await getRadioChannels(LEADER);
    expect(squad).toMatchObject({ name: 'Alpha', members: [LEADER, MEMBER] });
    expect(command).toMatchObject({ name: 'Exil', members: [CEO, OFFICER, LEADER] });
  });

  it('keeps a plain member to the squad', async () => {
    expect(await getRadioChannels(MEMBER)).toMatchObject({ squad: { name: 'Alpha' }, command: null });
  });

  it('gives an officer without a squad the command only', async () => {
    expect(await getRadioChannels(OFFICER)).toMatchObject({ squad: null, command: { name: 'Exil' } });
  });

  it('leaves a squad leader of no corporation out of the command', async () => {
    expect(await getRadioChannels(STRANGER)).toMatchObject({ squad: { members: [STRANGER] }, command: null });
  });

  it('follows the chosen corporation, and only one the player belongs to', async () => {
    const [{ id }] = await db.insert(corporations).values({ name: 'Zenith', ticker: 'ZEN', ceoId: CEO }).returning();
    const [rank] = await db.insert(corporationRanks).values({ corporationId: id, name: 'CEO', isCeo: true }).returning();
    await db.insert(corporationMembers).values({ corporationId: id, playerId: CEO, rankId: rank.id });
    expect((await getRadioChannels(CEO)).command?.name).toBe('Exil');
    expect(await getRadioChannels(CEO, id)).toMatchObject({ command: { name: 'Zenith', members: [CEO] } });
    expect((await getRadioChannels(LEADER, id)).command?.name).toBe('Exil');
  });
});
