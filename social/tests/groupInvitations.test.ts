/**
 * Squad invitations: the invitee is notified at once (playtest 2026-11-28: the invitation only showed
 * in the DataPad, with no notification), and the owner can list who is already invited, so the
 * invite button can say "pending" instead of offering to invite them again.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../src/db/connection.js', async () => (await import('./helpers/testDb.js')).createTestDb());

const notified = vi.hoisted(() => [] as { playerId: string; type: string; data: Record<string, unknown> }[]);
vi.mock('../src/services/notifications.service.js', () => ({
  notifyPlayer: async (playerId: string, notification: { type: string; data: Record<string, unknown> }) => {
    notified.push({ playerId, ...notification });
  },
}));

const { db } = await import('../src/db/connection.js');
const { groupInvitations, groupMembers, groups, playerProfiles } = await import('../src/db/schema/index.js');
const { createGroup, inviteGroupPlayer, listGroupInvitations } = await import('../src/services/groups.service.js');

const OWNER = '11111111-1111-4111-8111-111111111111';
const FRIEND = '22222222-2222-4222-8222-222222222222';
const OTHER = '33333333-3333-4333-8333-333333333333';

beforeEach(async () => {
  notified.length = 0;
  await db.delete(groupInvitations);
  await db.delete(groupMembers);
  await db.delete(groups);
  await db.delete(playerProfiles);
  await db.insert(playerProfiles).values([
    { playerId: OWNER, displayName: 'The_Moye' },
    { playerId: FRIEND, displayName: 'ddurieux' },
    { playerId: OTHER, displayName: 'nainsistepas' },
  ]);
});

describe('squad invitations', () => {
  it('notifies the invitee, naming who invites and to which squad', async () => {
    const group = await createGroup(OWNER, { name: "Les Ninjas de l'Amour" });
    const invitation = await inviteGroupPlayer(group.id, OWNER, FRIEND);
    await new Promise((resolve) => setImmediate(resolve));
    expect(notified).toEqual([
      {
        playerId: FRIEND,
        type: 'group_invitation_received',
        data: { fromPlayerId: OWNER, groupId: group.id, groupName: "Les Ninjas de l'Amour", invitationId: invitation.id },
      },
    ]);
  });

  it('lists the pending invitations of a squad to its owner, with the invitees names', async () => {
    const group = await createGroup(OWNER, { name: 'Escouade' });
    await inviteGroupPlayer(group.id, OWNER, FRIEND);
    await inviteGroupPlayer(group.id, OWNER, OTHER);
    const sent = await listGroupInvitations(group.id, OWNER, 20, 0);
    expect(sent.total).toBe(2);
    expect(sent.items.map((i) => [i.playerId, i.displayName])).toEqual([
      [FRIEND, 'ddurieux'],
      [OTHER, 'nainsistepas'],
    ]);
  });

  it('keeps the list to the owner', async () => {
    const group = await createGroup(OWNER, { name: 'Escouade' });
    await expect(listGroupInvitations(group.id, FRIEND, 20, 0)).rejects.toMatchObject({ status: 403 });
  });
});
