import { describe, expect, it } from 'vitest';
import { href, parse } from './router';

describe('the address', () => {
  it('reads and writes every place of the studio', () => {
    expect(parse('')).toEqual({ page: 'npcs' });
    expect(parse('#/npcs/a1')).toEqual({ page: 'npc', id: 'a1' });
    expect(parse('#/roles')).toEqual({ page: 'roles', name: undefined });
    expect(parse('#/minds/villager')).toEqual({ page: 'roles', name: 'villager' });
    // The lists of characters and dialogues are My NPCs now.
    expect(parse('#/dialogues/mon%20dialogue')).toEqual({ page: 'npcs' });
    expect(parse('#/characters')).toEqual({ page: 'npcs' });
    expect(parse('#/templates/garde')).toEqual({ page: 'templates', name: 'garde' });
    expect(parse('#/definitions/garde')).toEqual({ page: 'characters', name: 'garde' });
    expect(parse('#/characters/garde/dialogues/accueil')).toEqual({ page: 'characters', name: 'garde', dialogue: 'accueil' });
    expect(parse('#/nowhere')).toEqual({ page: 'npcs' });
    for (const r of [
      { page: 'npc', id: 'x' },
      { page: 'characters', name: 'garde' },
      { page: 'characters', name: 'garde', dialogue: 'accueil' },
      { page: 'templates', name: undefined },
      { page: 'templates', name: 'garde' },
      { page: 'roles', name: 'villager' },
    ] as const)
      expect(parse(href(r))).toEqual(r);
  });
});
