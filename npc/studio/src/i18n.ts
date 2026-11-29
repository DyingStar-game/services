// Interface language. Each text has a stable key (`scope.name`, `locales/fr.ts`) and its
// words in each language (`fr.ts`, `en.ts`: the compiler checks that English has every key).
// Texts with a variable are written `{name}`.
import { useSyncExternalStore } from 'react';
import { en } from './locales/en';
import { fr, type Key } from './locales/fr';

export type { Key };

export type Lang = 'fr' | 'en';
export const LANGS: Lang[] = ['fr', 'en'];
const STORE = 'studio.lang';

function initial(): Lang {
  try {
    const kept = localStorage.getItem(STORE);
    if (kept === 'fr' || kept === 'en') return kept;
  } catch {
    /* no storage */
  }
  return typeof navigator !== 'undefined' && navigator.language?.toLowerCase().startsWith('fr') ? 'fr' : 'en';
}

let lang: Lang = initial();
if (typeof document !== 'undefined') document.documentElement.lang = lang;
const listeners = new Set<() => void>();

export const getLang = () => lang;

export function setLang(l: Lang) {
  lang = l;
  try {
    localStorage.setItem(STORE, l);
  } catch {
    /* no storage */
  }
  if (typeof document !== 'undefined') document.documentElement.lang = l;
  listeners.forEach((f) => f());
}

/** Re-renders the component when the language changes. */
export function useLang(): Lang {
  return useSyncExternalStore(
    (f) => {
      listeners.add(f);
      return () => listeners.delete(f);
    },
    () => lang,
  );
}

/** The text of a key in the interface language; `{name}` is replaced by `vars.name`. */
export function t(key: Key, vars?: Record<string, unknown>): string {
  const s = (lang === 'en' ? en : fr)[key] ?? key;
  return vars ? s.replace(/\{(\w+)\}/g, (_, k: string) => String(vars[k] ?? '')) : s;
}

/** Marks a key held in a constant, translated where it is shown: `t(CONSTANT)`. */
export const tx = (key: Key): Key => key;

const FROM_FRENCH = new Map<string, Key>((Object.entries(fr) as [Key, string][]).map(([k, v]) => [v, k]));

/** A text the client sends in French (its catalogs), in the interface language when known. */
export const fromServer = (text: string): string => {
  const key = FROM_FRENCH.get(text);
  return key ? t(key) : text;
};
