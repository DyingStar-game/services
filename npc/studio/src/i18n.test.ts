import { afterEach, describe, expect, it } from 'vitest';
import { setLang, t } from './i18n';
import { en } from './locales/en';

/** Every `t('…')` / `tx('…')` text of the sources (not the tests, not the dictionaries). */
function keys(): string[] {
  const sources = import.meta.glob(['./**/*.{ts,tsx}', '!./**/*.test.{ts,tsx}', '!./locales/en.ts'], {
    query: '?raw',
    import: 'default',
    eager: true,
  }) as Record<string, string>;
  const out: string[] = [];
  for (const src of Object.values(sources))
    for (const m of src.matchAll(/(?<![\w.])tx?\(\s*'((?:[^'\\]|\\.)*)'/g)) out.push(m[1].replace(/\\(.)/g, '$1'));
  return out;
}

describe('i18n', () => {
  afterEach(() => setLang('fr'));

  it('has every text of the interface in English', () => {
    expect(keys().length).toBeGreaterThan(400);
    const missing = [...new Set(keys())].filter((k) => !(k in en));
    expect(missing).toEqual([]);
  });

  it('keeps the slots of each text', () => {
    const slots = (s: string) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();
    const broken = Object.entries(en).filter(([fr, e]) => slots(fr).join() !== slots(e).join());
    expect(broken).toEqual([]);
  });

  it('speaks the language chosen, French when a text has no English', () => {
    expect(t('Mes PNJ')).toBe('Mes PNJ');
    setLang('en');
    expect(t('Mes PNJ')).toBe('My NPCs');
    expect(t('{name} est en pause.', { name: 'Zoé' })).toBe('Zoé is paused.');
    expect(t('pas encore traduit')).toBe('pas encore traduit');
  });
});
