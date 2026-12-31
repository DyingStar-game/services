import { afterEach, describe, expect, it } from 'vitest';
import { setLang, t } from './i18n';
import { label } from './labels';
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
    // The words of the client's ids are used through `label(category, id)`, those of a condition's kinds and of a
    // page's level by their name.
    const byId = /^(action|tool|place|activity|status|role|goal|need|trait|input|emote|feeling|benchFamily|bark|loreTag)\.|^cond\.(trust|days|stage|knows|world|done)(Hint)?$|^lore\.(public|local|hearsay)$/;
    expect(Object.keys(fr).filter((k) => !used.has(k) && !byId.test(k))).toEqual([]);
  });

  it('gives no example of a need or a place the game does not have', () => {
    // Hunger, meals and the canteen were taken out; the help must not teach them.
    const gone = /faim|hunger|\bmeal\b|\bcanteen\b|\beat\b|manger|cantine/i;
    const help = /^(mind|dialogue)\./;
    const found: string[] = [];
    for (const [lang, dict] of [['fr', fr], ['en', en]] as const)
      for (const [k, v] of Object.entries(dict as Record<string, string>)) if (help.test(k) && gone.test(v)) found.push(`${lang}:${k}`);
    expect(found).toEqual([]);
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
    expect(t('hub.namePaused', { name: 'Zoé' })).toBe('Zoé is off: it leaves the game.');
  });

  it("words the client's ids per category, and shows unknown ones as written", () => {
    setLang('en');
    expect(label('place', 'depot')).toBe('the cargo depot');
    expect(label('activity', 'off')).toBe('off');
    setLang('fr');
    expect(label('action', 'take_a_walk')).toBe('se promener');
    expect(label('need', 'thirst_for_glory')).toBe('thirst for glory');
  });
});
