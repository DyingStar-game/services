/**
 * Where an objective sends the player, written on it when the mission is created: an objective whose
 * params name a drop-off point (`params.zone.poiId`, a passenger transport) gets that point's geometry as
 * its `locationTo` (`{name, scene, poiUuid, position, radiusM}`, the shape the game reads).
 *
 * A player's point of interest is its owner's to read: the player who took a "bring me there" mission
 * could not ask the inventory where it was, and "Locate on the chart" showed nothing (playtest report
 * 2026-12-11). This service reads every point; the objective then carries the place itself.
 */
import { resolvePois } from './inventory.client.js';
import type { ValidatedObjective } from './spec.service.js';

/** The drop-off point an objective's params name, `null` when they name none. Pure. */
export function zonePoiOf(objective: ValidatedObjective): string | null {
  const zone = (objective.params as { zone?: { kind?: unknown; poiId?: unknown } } | undefined)?.zone;
  return zone && zone.kind === 'poi' && typeof zone.poiId === 'string' ? zone.poiId : null;
}

/**
 * Writes the place of every objective that names a drop-off point and has no `locationTo` yet. An
 * objective that already says where it goes keeps it. Best effort: an unreachable inventory leaves the
 * objectives as they are (the mission is still created; the game then tries the point itself).
 * @param objectives - Validated objectives, completed in place.
 */
export async function placeZoneObjectives(objectives: ValidatedObjective[]): Promise<void> {
  const pending = objectives.filter((objective) => !objective.locationTo && zonePoiOf(objective) !== null);
  if (pending.length === 0) return;
  let pois: Awaited<ReturnType<typeof resolvePois>>;
  try {
    pois = await resolvePois(pending.map((objective) => zonePoiOf(objective)!));
  } catch {
    return;
  }
  for (const objective of pending) {
    const poiId = zonePoiOf(objective)!;
    const poi = pois.get(poiId);
    if (!poi) continue;
    objective.locationTo = {
      ...(typeof poi.name === 'string' ? { name: poi.name } : {}),
      scene: poi.scene ?? '',
      poiUuid: poiId,
      position: { x: poi.x, y: poi.y, z: poi.z },
      ...(poi.radiusM != null ? { radiusM: poi.radiusM } : {}),
    };
  }
}
