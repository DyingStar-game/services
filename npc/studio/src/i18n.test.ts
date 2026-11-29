import { afterEach, describe, expect, it } from 'vitest';
import { fromServer, setLang, t } from './i18n';
import { en } from './locales/en';
import { fr, type Key } from './locales/fr';

/** Every key the sources name (`t('…')`, `tx('…')`), not the tests nor the dictionaries. */
function named(): Set<string> {
  const sources = import.meta.glob(['./**/*.{ts,tsx}', '!./**/*.test.{ts,tsx}', '!./locales/fr.ts', '!./locales/en.ts'], {
    query: '?raw',
    import: 'default',
    eager: true,
  }) as Record<string, string>;
  const out = new Set<string>();
  for (const src of Object.values(sources)) for (const m of src.matchAll(/(?<![\w.])tx?\(\s*'([\w.]+)'/g)) out.add(m[1]);
  return out;
}

describe('i18n', () => {
  afterEach(() => setLang('fr'));

  it('has no key left unused', () => {
    const used = named();
    expect(used.size).toBeGreaterThan(400);
    expect(Object.keys(fr).filter((k) => !used.has(k))).toEqual([]);
  });

  it('keeps the slots of each text in both languages', () => {
    const slots = (s: string) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort().join();
    const broken = (Object.keys(fr) as Key[]).filter((k) => slots(fr[k]) !== slots(en[k]));
    expect(broken).toEqual([]);
  });

  it('speaks the language chosen', () => {
    expect(t('common.myNpcs')).toBe('Mes PNJ');
    setLang('en');
    expect(t('common.myNpcs')).toBe('My NPCs');
    expect(t('hub.namePaused', { name: 'Zoé' })).toBe('Zoé is paused.');
  });

  it("translates the client's French words it knows", () => {
    setLang('en');
    expect(fromServer('son argent')).toBe('its money');
    expect(fromServer('un mot inconnu')).toBe('un mot inconnu');
  });
});
