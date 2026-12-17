import { describe, expect, it } from 'vitest';
import { blankMind, checkMind, curveValue, describeStep, makeCurve } from './model';

describe('a mind in the studio', () => {
  it('computes its curves as the client does', () => {
    expect(curveValue('bool', 1, 'nearby.npc')).toBe(1);
    expect(curveValue('not', 1, 'nearby.npc')).toBe(0);
    expect(curveValue('linear', 50, 'need.hunger')).toBeCloseTo(0.5);
    expect(curveValue('inverse', 25, 'need.social')).toBeCloseTo(0.75);
    expect(curveValue({ linear: { from: -1, to: 1 } }, 0.5, 'trait.curious')).toBeCloseTo(0.75);
    expect(curveValue({ logistic: { mid: 65, steep: 0.15 } }, 65, 'need.hunger')).toBeCloseTo(0.5);
    expect(curveValue({ threshold: 18 }, 19, 'hour')).toBe(1);
    expect(makeCurve('logistic', 'need.hunger')).toEqual({ logistic: { mid: 60, steep: 0.15 } });
  });

  it('says its steps in words', () => {
    expect(describeStep({ walk_to: 'canteen' })).toBe('marcher jusqu’à canteen');
    expect(describeStep({ wait: 900 })).toBe('attendre 15 min');
    expect(describeStep('have_a_meal')).toBe('faire « have a meal »');
  });

  it('tells what is wrong in plain words', () => {
    expect(checkMind(blankMind()).filter((i) => i.blocking)).toEqual([]);
    const m = blankMind();
    m.goals.chat.task = 'nothing';
    m.goals.wander.consider = [{ input: 'need.thirst', curve: 'linear' }];
    const texts = checkMind(m).map((i) => i.text);
    expect(texts).toContain('La tâche « nothing » n’existe pas.');
    expect(texts).toContain('Il regarde le besoin « thirst », qui n’existe pas.');
    expect(texts).toContain('Aucun but ni aucune tâche ne s’en sert.');
  });

  it('checks its rules against the mind', () => {
    const m = blankMind();
    m.rules = {
      accueil: { on: { meets: 'player' }, then: [{ say: 'Salut' }] },
      soir: { on: { becomes: 'hour >= 0.75' }, then: [{ want: { goal: 'fly' } }, { dialogue: 'absent' }, { set: { 'need.hunger': 3 } }] },
      muet: { on: { hears: [] }, then: [] },
    };
    const texts = checkMind(m).map((i) => i.text);
    expect(texts).toContain('Le but « fly » n’existe pas.');
    expect(texts).toContain('Le dialogue « absent » n’est pas coché dans l’onglet Dialogues.');
    expect(texts).toContain('Il ne retient que des faits « has.… ».');
    expect(texts).toContain('Quels mots le joueur doit-il dire ?');
    expect(texts).toContain('Elle ne fait rien : ajoutez un effet.');
    expect(checkMind({ ...m, rules: { accueil: m.rules.accueil } }).filter((i) => i.blocking)).toEqual([]);
  });
});
