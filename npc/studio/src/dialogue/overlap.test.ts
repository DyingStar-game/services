import { describe, expect, it } from 'vitest';
import { anyOverlap, freeSpot, overlaps, spread, type Box } from './overlap';

const card = (id: string, x: number, y: number): Box => ({ id, x, y, w: 230, h: 100 });

describe('cards apart', () => {
  it('leaves a card where it is when the place is free', () => {
    expect(freeSpot(card('b', 400, 0), [card('a', 0, 0)])).toEqual({ x: 400, y: 0 });
  });

  it('moves a card put down on another to the nearest free place', () => {
    const a = card('a', 0, 0);
    const at = freeSpot(card('b', 20, 10), [a]);
    expect(overlaps({ ...card('b', 0, 0), ...at }, a)).toBe(false);
    expect(Math.hypot(at.x - 20, at.y - 10)).toBeLessThan(300);
  });

  it('spreads a pile of cards', () => {
    const pile = [card('a', 0, 0), card('b', 5, 5), card('c', 10, 10), card('d', 600, 0)];
    const laid = spread(pile);
    expect(laid.a).toEqual([0, 0]);
    expect(laid.d).toEqual([600, 0]);
    expect(anyOverlap(pile.map((b) => ({ ...b, x: laid[b.id][0], y: laid[b.id][1] })))).toBe(false);
  });
});
