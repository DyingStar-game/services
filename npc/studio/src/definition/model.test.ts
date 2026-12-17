import { describe, expect, it } from 'vitest';
import { HOURS, blankDefinition, checkDefinition, nextLetter, offDay } from './model';

describe('a definition in the studio', () => {
  it('is fine as made, and says what is wrong in plain words', () => {
    expect(checkDefinition(blankDefinition()).filter((i) => i.blocking)).toEqual([]);
    const d = { ...blankDefinition(), action_profile: [], name: '', schedule: { days: ['TT'] }, llm: { provider: 'groq' } };
    const texts = checkDefinition(d).map((i) => i.text);
    expect(texts).toContain('Le nom : 1 à 64 caractères.');
    expect(texts).toContain(`Le jour 1 n’a pas ${HOURS} heures.`);
    expect(texts).toContain('Avec un autre serveur, nommez le modèle.');
    expect(texts).toContain('Il a une personnalité mais ne sait pas parler : cochez « parler avec un modèle de langage ».');
  });

  it('cycles the letters of a day', () => {
    expect(offDay()).toHaveLength(HOURS);
    // Only what the game has: at work, off.
    expect(nextLetter('T')).toBe('.');
    expect(nextLetter('.')).toBe('T');
    expect(nextLetter('r')).toBe('T');
  });
});

describe('what is said before saving', () => {
  const base = () => ({ ...blankDefinition(), action_profile: ['llm_turn'] });
  const texts = (d: ReturnType<typeof base>, around = {}) => checkDefinition(d, around);

  it('says what the client would refuse', () => {
    const work = { ...base(), action_profile: ['going_to_work'] };
    const found = texts(work).filter((i) => i.blocking).map((i) => i.text);
    expect(found.some((x) => /lieu de travail/.test(x))).toBe(true);
    expect(found.some((x) => /emploi du temps/.test(x))).toBe(true);
    const mute = { ...base(), llm: undefined };
    expect(texts(mute).some((i) => i.blocking && /pas de personnalité/.test(i.text))).toBe(true);
  });

  it('warns of a silent or lost character without refusing it', () => {
    const d = { ...base(), dialogues: ['bonjour', 'absent'] };
    const found = texts(d, { modelOn: false, dialogues: ['bonjour'] });
    expect(found.filter((i) => i.blocking)).toEqual([]);
    expect(found.some((i) => /aucun modèle de langage n’est activé/.test(i.text))).toBe(true);
    expect(found.some((i) => /« absent »/.test(i.text))).toBe(true);
    // Nothing known of what is around: only what it says itself.
    expect(texts(d).some((i) => /absent|aucun modèle/.test(i.text))).toBe(false);
  });
});
