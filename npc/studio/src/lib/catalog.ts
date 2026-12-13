import { useEffect, useState } from 'react';
import { api, type DefinitionCatalog } from '../api';

/**
 * What the client says a character may use (actions, tools, emotes, bark occasions, bench families, how a feeling is
 * worded): asked once per page that shows it, `null` until it comes. The studio copies none of these lists.
 */
export function useDefinitionCatalog(): DefinitionCatalog | null {
  const [catalog, setCatalog] = useState<DefinitionCatalog | null>(null);
  useEffect(() => {
    let live = true;
    api.definitionCatalog().then(
      (c) => live && setCatalog(c),
      () => {},
    );
    return () => {
      live = false;
    };
  }, []);
  return catalog;
}

/** The band of `feelings` a score falls in (the last one past all of them). */
export function feelingOf(feelings: DefinitionCatalog['affinity']['feelings'], score: number): string {
  return (feelings.find((f) => score <= f.upTo) ?? feelings[feelings.length - 1])?.id ?? 'neutral';
}
