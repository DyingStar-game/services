import { describe, expect, it } from 'vitest';
import { ApiError } from './api';
import { explain } from './labels';

describe('errors in plain words', () => {
  it("names the client's own refusals", () => {
    expect(explain(new ApiError(409, 'the token may hold 5 NPCs', 'CONFLICT'))).toBe('Vous avez atteint le nombre maximum de PNJ de votre clé.');
    expect(explain(new ApiError(409, 'still used by: definition garde', 'CONFLICT'))).toBe('Impossible de supprimer : encore utilisé (definition garde).');
  });

  it('tells what kind of refusal it is otherwise', () => {
    expect(explain(new ApiError(0, 'Failed to fetch'))).toBe('Le client ne répond pas. Est-il lancé ?');
    expect(explain(new ApiError(401, 'Unauthorized'))).toMatch(/jeton d’accès/);
    expect(explain(new ApiError(403, 'Forbidden'))).toMatch(/sa propre page/);
    expect(explain(new ApiError(401, 'unknown key', 'UNAUTHORIZED'))).toMatch(/Le jeu a refusé/);
    expect(explain(new ApiError(404, 'no npc', 'NOT_FOUND'))).toMatch(/Introuvable/);
    expect(explain(new ApiError(502, 'gateway', 'UPSTREAM'))).toBe('Le jeu ne répond pas. Réessayez dans un moment.');
    expect(explain(new ApiError(400, 'count: 1 to 500', 'BAD_REQUEST'))).toBe('Le client refuse ces valeurs : count: 1 to 500');
  });
});
