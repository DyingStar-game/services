import { describe, expect, it } from 'vitest';
import { formatCond, newCond, parseCond, unfinished } from './conditions';

describe('conditions', () => {
  it('reads what it knows and keeps the rest as written', () => {
    expect(parseCond('need.social < 40')).toEqual({ kind: 'need', need: 'social', op: '<', value: 40 });
    expect(parseCond('need.social>60.5')).toEqual({ kind: 'need', need: 'social', op: '>', value: 60.5 });
    expect(parseCond('!at.depot')).toEqual({ kind: 'at', place: 'depot', not: true });
    expect(parseCond('at.depot')).toEqual({ kind: 'at', place: 'depot', not: false });
    expect(parseCond(' has.quest ')).toEqual({ kind: 'other', text: 'has.quest' });
    // Something it cannot say with its lists is not rewritten.
    expect(parseCond('need.social <= 40')).toEqual({ kind: 'other', text: 'need.social <= 40' });
  });

  it('reads how far a player is with the character', () => {
    expect(parseCond('trust >= 40')).toEqual({ kind: 'trust', op: '>=', value: 40 });
    expect(parseCond('!knows.puits_7')).toEqual({ kind: 'knows', id: 'puits_7', not: true });
    expect(['knows.', ''].map(unfinished)).toEqual([true, true]);
    expect(['world.puits_7', 'has.quest'].map(unfinished)).toEqual([false, false]);
  });

  it('writes back what it read', () => {
    for (const s of ['need.social < 40', '!at.depot', 'at.garage', 'has.quest', '!done.welcome', 'trust < -10', 'stage >= 2', 'days >= 3', 'knows.puits_7', '!world.puits_7', 'days > 2', 'need.social <= 40'])
      expect(formatCond(parseCond(s))).toBe(s);
  });

  it('starts a new row on what the NPC has', () => {
    expect(newCond(['social'], ['depot'])).toEqual({ kind: 'need', need: 'social', op: '<', value: 50 });
    expect(newCond([], ['depot'])).toEqual({ kind: 'at', place: 'depot', not: false });
    expect(newCond([], [])).toEqual({ kind: 'other', text: '' });
  });
});
