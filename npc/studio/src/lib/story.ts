// The story the narration follows (`GET /api/story`), and the names it uses.
import { useEffect, useState } from 'react';
import { api } from '../api';

/** A secret's name as conditions take it: lower case, no accent, `_` for the rest (« Puits 7 » → `puits_7`). */
export const secretName = (s: string): string =>
  s
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '_')
    .slice(0, 64);

/** The names in the game of the NPCs it plays, to choose from. */
export function usePeople(): string[] {
  const [names, setNames] = useState<string[]>([]);
  useEffect(() => {
    let live = true;
    api.npcs().then(
      (all) => live && setNames([...new Set(all.items.map((n) => n.name))].sort()),
      () => {},
    );
    return () => {
      live = false;
    };
  }, []);
  return names;
}

/** The names of the secrets in use and of what everybody knows, to choose from; none for who may not read them. */
export function useSecrets(): string[] {
  const [names, setNames] = useState<string[]>([]);
  useEffect(() => {
    let live = true;
    api.story().then(
      (s) => live && setNames([...s.secrets.map((x) => x.id), ...s.world.map((f) => f.id)]),
      () => {},
    );
    return () => {
      live = false;
    };
  }, []);
  return names;
}
