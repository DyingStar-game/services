// What a character knows of the world: the subjects of the lore it is let into (`llm.knowledge`), and what it would
// find to answer a player.
import { useEffect, useState } from 'react';
import { api, type LorePage } from '../api';
import { t } from '../i18n';
import { explain, label } from '../labels';

/** The pages of the lore: `null` until they come, none on a client without a lore. */
export function useLore(): LorePage[] | null {
  const [pages, setPages] = useState<LorePage[] | null>(null);
  useEffect(() => {
    let live = true;
    api.lore().then(
      (r) => live && setPages(r.items),
      () => live && setPages([]),
    );
    return () => {
      live = false;
    };
  }, []);
  return pages;
}

/** The subjects of these pages, with how many pages each opens. */
export function subjects(pages: LorePage[]): { tag: string; name: string; pages: number }[] {
  const tags = new Map<string, number>();
  // What is public is known to all: its subject opens nothing more.
  for (const p of pages) for (const tag of p.tags) tags.set(tag, (tags.get(tag) ?? 0) + (p.level === 'public' ? 0 : 1));
  return [...tags].map(([tag, n]) => ({ tag, name: label('loreTag', tag), pages: n })).sort((a, b) => a.name.localeCompare(b.name));
}

export function Knowledge({ value, onChange }: { value: string[]; onChange: (v: string[] | undefined) => void }) {
  const pages = useLore();
  const [asked, setAsked] = useState('');
  const [found, setFound] = useState<{ text: string }[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  if (!pages?.length) return null;
  const all = subjects(pages);
  // Kept as written, one the lore does not have now.
  const others = value.filter((v) => !all.some((s) => s.tag === v));
  const toggle = (tag: string, on: boolean) => {
    const next = on ? [...value, tag] : value.filter((v) => v !== tag);
    onChange(next.length ? next : undefined);
    setFound(null);
  };
  const search = async () => {
    setError(null);
    try {
      setFound((await api.searchLore(asked.trim(), value)).items);
    } catch (e) {
      setError(explain(e));
    }
  };
  return (
    <section className="card-edit" aria-labelledby="knowledge-title">
      <h2 id="knowledge-title">{t('knowledge.title')}</h2>
      <p className="muted small">{t('knowledge.hint', { n: pages.filter((p) => p.level === 'public').length })}</p>
      <div className="subjects">
        {[...all.filter((s) => s.pages > 0 || value.includes(s.tag)), ...others.map((tag) => ({ tag, name: tag, pages: 0 }))].map((s) => (
          <label key={s.tag} className="check">
            <input type="checkbox" checked={value.includes(s.tag)} onChange={(e) => toggle(s.tag, e.target.checked)} /> {s.name}
            {s.pages > 0 && <span className="muted small"> {t('knowledge.pages', { n: s.pages })}</span>}
          </label>
        ))}
      </div>
      <form
        className="row"
        onSubmit={(e) => {
          e.preventDefault();
          if (asked.trim()) void search();
        }}
      >
        <input value={asked} maxLength={300} aria-label={t('knowledge.ask')} placeholder={t('knowledge.askExample')} onChange={(e) => setAsked(e.target.value)} />
        <button type="submit" disabled={!asked.trim()}>
          {t('knowledge.see')}
        </button>
      </form>
      {error && (
        <p className="notice bad" role="alert">
          {error}
        </p>
      )}
      {found && (
        <div role="status">
          {found.length === 0 && <p className="muted">{t('knowledge.nothing')}</p>}
          <ul>
            {found.map((p, i) => (
              <li key={i} className="small">
                {p.text}
              </li>
            ))}
          </ul>
        </div>
      )}
    </section>
  );
}
