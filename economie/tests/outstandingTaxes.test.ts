/** Who still owes taxes: grouped by taxpayer and entity, without what was paid. */
import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../src/db/connection.js', async () => (await import('./helpers/testDb.js')).createTestDb());

const { db } = await import('../src/db/connection.js');
const { politicalTaxDebts } = await import('../src/db/schema/index.js');
const { listOutstandingTaxes } = await import('../src/services/taxation.service.js');

const id = (n: number) => `aaaaaaaa-aaaa-4aaa-8aaa-00000000000${n}`;
const [CITY, TOWN, PLAYER, CORP] = [1, 2, 3, 4].map(id);
const debt = (run: number, entityId: string, debtorId: string, amount: number, status: 'due' | 'paid' = 'due') => ({
  assessmentId: id(run),
  entityId,
  debtorType: debtorId === CORP ? ('corporation' as const) : ('player' as const),
  debtorId,
  currency: 'credits',
  amount,
  taxType: debtorId === CORP ? ('corporate_tax' as const) : ('income_tax' as const),
  status,
  createdAt: new Date(Date.UTC(2026, 0, run)),
});

beforeEach(async () => {
  await db.delete(politicalTaxDebts);
  await db.insert(politicalTaxDebts).values([
    debt(5, CITY, PLAYER, 30),
    debt(6, CITY, PLAYER, 40),
    debt(7, CITY, PLAYER, 999, 'paid'),
    debt(9, TOWN, PLAYER, 5),
    debt(8, CITY, CORP, 500),
  ]);
});

describe('listOutstandingTaxes', () => {
  it('adds up what each one owes to each entity, the largest first', async () => {
    const result = await listOutstandingTaxes({ limit: 20, offset: 0 });
    expect(result.items.map((i) => [i.debtorId, i.entityId, i.amount, i.debts])).toEqual([
      [CORP, CITY, 500, 1],
      [PLAYER, CITY, 70, 2],
      [PLAYER, TOWN, 5, 1],
    ]);
    expect(result.items[1].since).toBe('2026-01-05T00:00:00.000Z');
    expect(result).toMatchObject({ total: 3, owed: [{ currency: 'credits', amount: 575 }] });
  });

  it('keeps the totals whole when it gives a page, or one entity', async () => {
    const second = await listOutstandingTaxes({ limit: 1, offset: 1 });
    expect(second).toMatchObject({ total: 3, items: [{ amount: 70 }], owed: [{ amount: 575 }] });
    const town = await listOutstandingTaxes({ entityId: TOWN, limit: 20, offset: 0 });
    expect(town).toMatchObject({ total: 1, owed: [{ amount: 5 }] });
  });

  it('says nothing is owed when all is paid', async () => {
    await db.delete(politicalTaxDebts);
    expect(await listOutstandingTaxes({ limit: 20, offset: 0 })).toMatchObject({ items: [], total: 0, owed: [] });
  });
});
