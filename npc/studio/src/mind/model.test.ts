import { describe, expect, it } from 'vitest';
import { blankMind, checkMind, curveValue, describeStep, makeCurve } from './model';

describe('a mind in the studio', () => {
  it('computes its curves as the client does', () => {
    expect(curveValue('bool', 1, 'nearby.npc')).toBe(1);
    expect(curveValue('not', 1, 'nearby.npc')).toBe(0);
    expect(curveValue('linear', 50, 'need.faim')).toBeCloseTo(0.5);
    expect(curveValue('inverse', 25, 'need.social')).toBeCloseTo(0.75);
    expect(curveValue({ linear: { from: -1, to: 1 } }, 0.5, 'trait.curieux')).toBeCloseTo(0.75);
    expect(curveValue({ logistic: { mid: 65, steep: 0.15 } }, 65, 'need.faim')).toBeCloseTo(0.5);
    expect(curveValue({ threshold: 18 }, 19, 'hour')).toBe(1);
    expect(makeCurve('logistic', 'need.faim')).toEqual({ logistic: { mid: 60, steep: 0.15 } });
  });

  it('says its steps in words', () => {
    expect(describeStep({ walk_to: 'cantine' })).toBe('marcher jusqu’à cantine');
    expect(describeStep({ wait: 900 })).toBe('attendre 15 min');
    expect(describeStep('prendre_un_repas')).toBe('faire « prendre un repas »');
  });

  it('tells what is wrong in plain words', () => {
    expect(checkMind(blankMind()).filter((i) => i.blocking)).toEqual([]);
    const m = blankMind();
    m.goals.manger.task = 'rien';
    m.goals.flaner.consider = [{ input: 'need.soif', curve: 'linear' }];
    const texts = checkMind(m).map((i) => i.text);
    expect(texts).toContain('La tâche « rien » n’existe pas.');
    expect(texts).toContain('Il regarde le besoin « soif », qui n’existe pas.');
    expect(texts).toContain('Aucun but ni aucune tâche ne s’en sert.');
  });
});
