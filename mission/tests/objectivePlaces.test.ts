/**
 * An objective naming a drop-off point carries the point's place (`locationTo`), written at creation:
 * the player who took a player's "bring me there" mission could not read the creator's point, and
 * "Locate on the chart" showed nothing (playtest report 2026-12-11).
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';

const inventory = vi.hoisted(() => {
  process.env.INVENTORY_API_URL = 'http://inventory.test';
  process.env.INVENTORY_INTERNAL_API_KEY = 'test-key';
  return { resolvePois: vi.fn() };
});

vi.mock('../src/services/inventory.client.js', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../src/services/inventory.client.js')>()),
  resolvePois: inventory.resolvePois,
}));

const { placeZoneObjectives } = await import('../src/services/objectivePlaces.service.js');
import type { ValidatedObjective } from '../src/services/spec.service.js';

const POI = '11111111-1111-4111-8111-111111111111';
const PASSENGER = '22222222-2222-4222-9222-222222222222';

function passengerObjective(extra: Partial<ValidatedObjective> = {}): ValidatedObjective {
  return {
    type: 'transport_passenger',
    title: 'Sauver moi',
    targetQuantity: 1,
    order: 0,
    weight: 1,
    isBonus: false,
    params: { passengerId: PASSENGER, zone: { kind: 'poi', poiId: POI } },
    ...extra,
  } as ValidatedObjective;
}

beforeEach(() => {
  inventory.resolvePois.mockReset();
  inventory.resolvePois.mockResolvedValue(
    new Map([[POI, { id: POI, name: 'M0001', system: 'tarsis', scene: 'Tarsis3', x: 1, y: 2, z: 3, radiusM: 50 }]]),
  );
});

describe('placeZoneObjectives', () => {
  it('writes the drop-off point as where the objective goes', async () => {
    const objective = passengerObjective();
    await placeZoneObjectives([objective]);
    expect(objective.locationTo).toEqual({
      name: 'M0001',
      scene: 'Tarsis3',
      poiUuid: POI,
      position: { x: 1, y: 2, z: 3 },
      radiusM: 50,
    });
  });

  it('keeps a place the creator already gave', async () => {
    const objective = passengerObjective({ locationTo: { scene: 'Sandbox' } });
    await placeZoneObjectives([objective]);
    expect(objective.locationTo).toEqual({ scene: 'Sandbox' });
    expect(inventory.resolvePois).not.toHaveBeenCalled();
  });

  it('leaves the objective as it is when the inventory does not answer', async () => {
    inventory.resolvePois.mockRejectedValue(new Error('down'));
    const objective = passengerObjective();
    await placeZoneObjectives([objective]);
    expect(objective.locationTo).toBeUndefined();
  });
});
