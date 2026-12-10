import { describe, expect, it } from 'vitest';
import { formatCond, newCond, parseCond } from './conditions';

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

  it('writes back what it read', () => {
    for (const s of ['need.social < 40', '!at.depot', 'at.garage', 'has.quest', '!done.welcome', 'need.social <= 40'])
      expect(formatCond(parseCond(s))).toBe(s);
  });

  it('starts a new row on what the NPC has', () => {
    expect(newCond(['social'], ['depot'])).toEqual({ kind: 'need', need: 'social', op: '<', value: 50 });
    expect(newCond([], ['depot'])).toEqual({ kind: 'at', place: 'depot', not: false });
    expect(newCond([], [])).toEqual({ kind: 'other', text: '' });
  });
});
