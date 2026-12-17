// Cards on the dialogue canvas never cover one another: a card put down on others goes to
// the nearest free place.

export type Box = { id: string; x: number; y: number; w: number; h: number };

/** Space kept between two cards. */
export const GAP = 24;

export const overlaps = (a: Box, b: Box) =>
  a.x < b.x + b.w + GAP && b.x < a.x + a.w + GAP && a.y < b.y + b.h + GAP && b.y < a.y + a.h + GAP;

/** Steps tried around a place, nearest first (60 px across, 40 px down). */
const STEPS = (() => {
  const out: [number, number][] = [];
  for (let i = -30; i <= 30; i++) for (let j = -30; j <= 30; j++) out.push([i * 60, j * 40]);
  return out.sort((a, b) => Math.hypot(...a) - Math.hypot(...b));
})();

/** Where `box` may go among `others`: where it is when free, else the nearest free place. */
export function freeSpot(box: Box, others: Box[]): { x: number; y: number } {
  const near = others.filter((o) => o.id !== box.id);
  for (const [dx, dy] of STEPS) {
    const at = { ...box, x: box.x + dx, y: box.y + dy };
    if (!near.some((o) => overlaps(at, o))) return { x: Math.round(at.x), y: Math.round(at.y) };
  }
  // Crowded beyond reach: below everything.
  return { x: box.x, y: Math.max(...near.map((o) => o.y + o.h)) + GAP };
}

/** Every card apart: from the top, each one where it is, or the nearest free place. */
export function spread(boxes: Box[]): Record<string, [number, number]> {
  const placed: Box[] = [];
  const out: Record<string, [number, number]> = {};
  for (const b of [...boxes].sort((p, q) => p.y - q.y || p.x - q.x)) {
    const at = freeSpot(b, placed);
    placed.push({ ...b, ...at });
    out[b.id] = [at.x, at.y];
  }
  return out;
}

export const anyOverlap = (boxes: Box[]) => boxes.some((a, i) => boxes.slice(i + 1).some((b) => overlaps(a, b)));
