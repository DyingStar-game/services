/**
 * Radio channels: the squad's, the command's, and those a corporation makes for itself.
 */
import { eq } from 'drizzle-orm';
import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../src/db/connection.js', async () => (await import('./helpers/testDb.js')).createTestDb());

const { db } = await import('../src/db/connection.js');
const { corporationMembers, corporationRanks, corporations, groupMembers, groups, playerProfiles } = await import(
  '../src/db/schema/index.js'
);
const { createRadioChannel, deleteRadioChannel, listRadioChannels, RADIO_CHANNELS_MAX, updateRadioChannel } = await import(
  '../src/services/corporationRadio.service.js'
);
const { getRadioChannels } = await import('../src/services/radio.service.js');

const CEO = '11111111-1111-4111-8111-111111111111';
const OFFICER = '22222222-2222-4222-8222-222222222222';
const LEADER = '33333333-3333-4333-8333-333333333333';
const MEMBER = '44444444-4444-4444-8444-444444444444';
const STRANGER = '55555555-5555-4555-8555-555555555555';

let corporationId = '';
let memberRank = 0;
let officerRank = 0;

/** What a player hears: each channel's name, and whether they may speak on it. */
const heard = async (playerId: string, of?: string) =>
  (await getRadioChannels(playerId, of)).map((c) => `${c.kind} ${c.name}${c.speakers.includes(playerId) ? '' : ' (hears)'}`);

beforeEach(async () => {
  for (const table of [groupMembers, groups, corporationMembers, corporationRanks, corporations, playerProfiles]) {
    await db.delete(table);
  }
  await db
    .insert(playerProfiles)
    .values([CEO, OFFICER, LEADER, MEMBER, STRANGER].map((playerId, i) => ({ playerId, displayName: `Player ${i}` })));
  const [corporation] = await db.insert(corporations).values({ name: 'Exil', ticker: 'EXIL', ceoId: CEO }).returning();
  corporationId = corporation.id;
  const [ceo, officer, member] = await db
    .insert(corporationRanks)
    .values([
      { corporationId, name: 'CEO', priority: 100, isCeo: true },
      { corporationId, name: 'Officer', priority: 50, permissions: ['manage_members' as const] },
      { corporationId, name: 'Member', priority: 0, isDefault: true },
    ])
    .returning();
  memberRank = member.id;
  officerRank = officer.id;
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
  it('follow the chain of command', async () => {
    expect(await heard(LEADER)).toEqual(['squad Alpha', 'command Exil']);
    expect(await heard(MEMBER)).toEqual(['squad Alpha']);
    expect(await heard(OFFICER)).toEqual(['command Exil']);
    expect(await heard(STRANGER)).toEqual(['squad Outsiders']);
    const [squad, command] = await getRadioChannels(LEADER);
    expect(squad.members).toEqual([LEADER, MEMBER]);
    expect(command.members).toEqual([CEO, OFFICER, LEADER]);
  });

  it('follow the chosen corporation, and only one the player belongs to', async () => {
    const [{ id }] = await db.insert(corporations).values({ name: 'Zenith', ticker: 'ZEN', ceoId: CEO }).returning();
    const [rank] = await db.insert(corporationRanks).values({ corporationId: id, name: 'CEO', isCeo: true }).returning();
    await db.insert(corporationMembers).values({ corporationId: id, playerId: CEO, rankId: rank.id });
    expect(await heard(CEO)).toEqual(['command Exil']);
    expect(await heard(CEO, id)).toEqual(['command Zenith']);
    expect(await heard(LEADER, id)).toEqual(['squad Alpha', 'command Exil']);
  });

  it('of the corporation go to their ranks, some only to hear, and to the CEO', async () => {
    await createRadioChannel(corporationId, CEO, { name: 'Security', ranks: [{ rankId: officerRank, canSpeak: true }, { rankId: memberRank, canSpeak: false }] });
    await createRadioChannel(corporationId, CEO, { name: 'Board', ranks: [] });
    expect(await heard(CEO)).toEqual(['command Exil', 'corporation Board', 'corporation Security']);
    expect(await heard(OFFICER)).toEqual(['command Exil', 'corporation Security']);
    expect(await heard(MEMBER)).toEqual(['squad Alpha', 'corporation Security (hears)']);
    expect(await heard(STRANGER)).toEqual(['squad Outsiders']);
  });
});

describe('making a corporation channel', () => {
  const input = { name: 'Mining', ranks: [] };

  it('is for the CEO and the ranks given the right', async () => {
    await expect(createRadioChannel(corporationId, OFFICER, input)).rejects.toMatchObject({ status: 403 });
    expect((await listRadioChannels(corporationId, OFFICER)).canManage).toBe(false);
    await db.update(corporationRanks).set({ permissions: ['manage_radio'] }).where(eq(corporationRanks.id, officerRank));
    const { id } = await createRadioChannel(corporationId, OFFICER, input);
    expect(await listRadioChannels(corporationId, OFFICER)).toEqual({ items: [{ id, ...input }], canManage: true });
    await expect(listRadioChannels(corporationId, STRANGER)).rejects.toMatchObject({ status: 403 });
    for (const change of [
      () => updateRadioChannel(corporationId, MEMBER, id, { name: 'Mine' }),
      () => deleteRadioChannel(corporationId, MEMBER, id),
    ]) await expect(change()).rejects.toMatchObject({ status: 403 });
  });

  it('can be changed, each part without the other, and deleted', async () => {
    const ranks = [{ rankId: memberRank, canSpeak: true }];
    const { id } = await createRadioChannel(corporationId, CEO, { name: 'Mining', ranks });
    await updateRadioChannel(corporationId, CEO, id, { name: 'Miners' });
    expect((await listRadioChannels(corporationId, CEO)).items).toEqual([{ id, name: 'Miners', ranks }]);
    await updateRadioChannel(corporationId, CEO, id, { ranks: [] });
    expect((await listRadioChannels(corporationId, CEO)).items).toEqual([{ id, name: 'Miners', ranks: [] }]);
    await deleteRadioChannel(corporationId, CEO, id);
    expect((await listRadioChannels(corporationId, CEO)).items).toEqual([]);
    await expect(deleteRadioChannel(corporationId, CEO, id)).rejects.toMatchObject({ status: 404 });
  });

  it('refuses a name taken, a rank from elsewhere and one channel too many', async () => {
    await createRadioChannel(corporationId, CEO, input);
    await expect(createRadioChannel(corporationId, CEO, input)).rejects.toMatchObject({ status: 409 });
    await expect(createRadioChannel(corporationId, CEO, { name: 'X', ranks: [{ rankId: 999999, canSpeak: true }] })).rejects.toMatchObject({ status: 404 });
    expect((await listRadioChannels(corporationId, CEO)).items).toHaveLength(1);
    for (let i = 1; i < RADIO_CHANNELS_MAX; i++) await createRadioChannel(corporationId, CEO, { name: `C${i}`, ranks: [] });
    await expect(createRadioChannel(corporationId, CEO, { name: 'Last', ranks: [] })).rejects.toMatchObject({ status: 409 });
  });
});
