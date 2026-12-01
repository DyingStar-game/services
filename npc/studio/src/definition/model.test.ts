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
    expect(texts).toContain('Il a une voix mais ne sait pas parler : cochez « parler avec un modèle de langage ».');
  });

  it('cycles the letters of a day', () => {
    expect(offDay()).toHaveLength(HOURS);
    // Only what the game has: at work, off.
    expect(nextLetter('T')).toBe('.');
    expect(nextLetter('.')).toBe('T');
    expect(nextLetter('r')).toBe('T');
  });
});
