/** Stacks of many holders read at once, as the simulator reads its warehouses at each step. */
import { expect, it, vi } from 'vitest';

vi.mock('../src/db/connection.js', async () => (await import('./helpers/testDb.js')).createTestDb());

const { createHold, creditStack, getHolderInventory, getStacksOf } = await import('../src/services/inventory.service.js');

const id = (n: number) => `${n}2222222-2222-4222-8222-222222222222`;
const warehouse = (n: number) => ({ holderType: 'warehouse' as const, holderId: id(n) });

it('gives each holder its own stacks, less what is held', async () => {
  await creditStack(warehouse(1), 'water', 100);
  await creditStack(warehouse(1), 'ore.iron', 5);
  await creditStack(warehouse(2), 'water', 70);
  await createHold(warehouse(1), { kind: 'stack', goodType: 'water', quantity: 30, refType: 'supply_order', refId: 'o1' } as never);
  const stacks = await getStacksOf('warehouse', [id(1), id(2), id(3)]);
  expect(stacks.map((s) => [s.holderId, s.goodType, s.quantity, s.held, s.available])).toEqual([
    [id(1), 'ore.iron', 5, 0, 5],
    [id(1), 'water', 100, 30, 70],
    [id(2), 'water', 70, 0, 70],
  ]);
  expect((await getHolderInventory(warehouse(1), 1, 0)).stacks).toEqual(stacks.slice(0, 2));
  expect(await getStacksOf('player', [id(1)])).toEqual([]);
});
