/**
 * Corporate payroll pays the members Social knows. The local `corporation_members` table is a mirror
 * nothing filled for players: the payroll found nobody, paid nothing and answered "done"
 * (playtest report 2026-12-19). It now syncs the mirror from Social first, and says when nobody is paid.
 */
import { eq } from 'drizzle-orm';
import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../src/db/connection.js', async () => (await import('./helpers/testDb.js')).createTestDb());

const CORP = 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa';
const LEADER = '11111111-1111-4111-8111-111111111111';
const TREASURER = '22222222-2222-4222-8222-222222222222';
const MEMBER = '33333333-3333-4333-8333-333333333333';
const LEAVER = '44444444-4444-4444-8444-444444444444';
const STAFF = '55555555-5555-4555-8555-555555555555';

type Roster = { playerId: string; entityType: 'player' | 'npc'; role: string; leader: boolean; allowed: boolean }[];
const social = vi.hoisted(() => ({ roster: [] as Roster }));
vi.mock('../src/services/social.client.js', async (original) => ({
  ...(await original<typeof import('../src/services/social.client.js')>()),
  isSocialConfigured: () => true,
  fetchCorporationRoster: async () => social.roster,
}));

const { db } = await import('../src/db/connection.js');
const { accounts, corporationMemberSalaries, corporationMembers, corporationSalaryRoles, transactions } = await import(
  '../src/db/schema/index.js'
);
const { ensureAccount, ensureCorporationAccount } = await import('../src/services/accounts.service.js');
const { syncCorporationMembers, treasuryRoleOf } = await import('../src/services/corporations.service.js');
const { payPrime, runPayroll, setMemberSalary, setRoleSalary } = await import('../src/services/payroll.service.js');

/** Balance of a holder's credits account. */
async function balance(holderType: 'player' | 'corporation' | 'npc', holderId: string): Promise<number> {
  return (await ensureAccount(holderType, holderId, 'credits')).balance;
}

beforeEach(async () => {
  await db.delete(transactions);
  await db.delete(corporationMemberSalaries);
  await db.delete(corporationSalaryRoles);
  await db.delete(corporationMembers);
  await db.delete(accounts);
  social.roster = [
    { playerId: LEADER, entityType: 'player', role: 'CEO', leader: true, allowed: true },
    { playerId: TREASURER, entityType: 'player', role: 'Trésorier', leader: false, allowed: true },
    { playerId: MEMBER, entityType: 'player', role: 'Member', leader: false, allowed: false },
  ];
  const treasury = await ensureCorporationAccount(CORP);
  await db.update(accounts).set({ balance: 3000 }).where(eq(accounts.id, treasury.id));
});

describe('treasury role of a Social member', () => {
  it('the CEO leads, a rank holding the treasury is treasurer, the rest are members', () => {
    expect(treasuryRoleOf(social.roster[0])).toBe('leader');
    expect(treasuryRoleOf(social.roster[1])).toBe('treasurer');
    expect(treasuryRoleOf(social.roster[2])).toBe('member');
  });
});

describe('mirror sync', () => {
  it('adds the members Social lists, drops a player who left, keeps NPC staff', async () => {
    await db.insert(corporationMembers).values([
      { corporationId: CORP, playerId: LEAVER, role: 'member', holderType: 'player' },
      { corporationId: CORP, playerId: STAFF, role: 'member', holderType: 'npc' },
    ]);
    await syncCorporationMembers(CORP);
    const rows = await db.select().from(corporationMembers);
    expect(Object.fromEntries(rows.map((r) => [r.playerId, r.role]))).toEqual({
      [LEADER]: 'leader',
      [TREASURER]: 'treasurer',
      [MEMBER]: 'member',
      [STAFF]: 'member',
    });
  });
});

describe('payroll', () => {
  it('pays the leader their role salary out of the treasury (the reported case)', async () => {
    await setRoleSalary(CORP, 'leader', { amount: 100 });
    const result = await runPayroll(CORP);
    expect(result.paid).toEqual([{ playerId: LEADER, amount: 100, source: 'role' }]);
    expect(result.total).toBe(100);
    expect(await balance('corporation', CORP)).toBe(2900);
    expect(await balance('player', LEADER)).toBe(100);
  });

  it('says so when nobody has a salary, instead of "done" with nothing paid', async () => {
    await setRoleSalary(CORP, 'member', { amount: 0 });
    await expect(runPayroll(CORP)).rejects.toMatchObject({ status: 422, code: 'NO_PAYEES' });
    expect(await balance('corporation', CORP)).toBe(3000);
  });

  it('a member known only to Social gets a salary of their own and a prime', async () => {
    await setMemberSalary(CORP, MEMBER, { amount: 40 });
    await payPrime(CORP, MEMBER, 10);
    const result = await runPayroll(CORP);
    expect(result.paid).toEqual([{ playerId: MEMBER, amount: 40, source: 'member' }]);
    expect(await balance('player', MEMBER)).toBe(50);
    expect(await balance('corporation', CORP)).toBe(2950);
  });
});
