/**
 * Announcements: one ephemeral notification for everybody in game, or for those around a place.
 * Best-effort like any notification (`notifications.service`): nothing is stored, and who is not
 * there does not get it.
 */
import type { PlayerLocation } from '../db/schema/index.js';
import { publishNotification } from '../mqtt/publisher.js';
import { envelopeOf, type NotificationInput } from './notifications.service.js';
import { listOnline } from './presence.service.js';

/** A place on a body: its scene, a point in its frame, and how far around (metres). */
export interface AnnouncementArea {
  scene: string;
  position: { x: number; y: number; z: number };
  radiusM: number;
}

export interface AnnouncementResult {
  /** Players in game it was for. */
  audience: number;
  /** Those whose message the broker took. */
  delivered: number;
}

/** Messages handed to the broker at once. */
const BATCH = 100;

/** The way to a point from the centre of its body, and how far it is. */
function direction({ x, y, z }: AnnouncementArea['position']) {
  const height = Math.hypot(x, y, z);
  return height > 0 ? { x: x / height, y: y / height, z: z / height, height } : null;
}

/**
 * Whether a player is in the area, as one walks: along the ground from the point, however high
 * either is (the caller may not know the height of the ground).
 */
export function isInArea(location: PlayerLocation | null, area: AnnouncementArea): boolean {
  if (!location?.position || location.scene !== area.scene) return false;
  const here = direction(location.position);
  const there = direction(area.position);
  if (!here || !there) return false;
  // From the chord: an arc cosine loses everything under a few hundred metres.
  const chord = Math.hypot(here.x - there.x, here.y - there.y, here.z - there.z);
  return 2 * Math.asin(Math.min(1, chord / 2)) * here.height <= area.radiusM;
}

/** Players in game now, in the area when one is given. */
export async function audienceOf(area?: AnnouncementArea): Promise<string[]> {
  const online = await listOnline();
  return online.filter((p) => !area || isInArea(p.location, area)).map((p) => p.playerId);
}

/** Tells everybody concerned; the same envelope for all, so that its id names the announcement. */
export async function announce(input: NotificationInput, area?: AnnouncementArea): Promise<AnnouncementResult> {
  const payload = envelopeOf(input);
  const players = await audienceOf(area);
  let delivered = 0;
  for (let start = 0; start < players.length; start += BATCH) {
    const sent = await Promise.all(players.slice(start, start + BATCH).map((id) => publishNotification(id, payload)));
    delivered += sent.filter(Boolean).length;
  }
  return { audience: players.length, delivered };
}
