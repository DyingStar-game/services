// The lore (`#/lore`): what the characters may know of the world, page by page, and who knows it. Read only: it is
// written in the lore's own files; a secret page is not here.
import { useMemo, useState } from 'react';
import { subjects, useLore } from '../definition/Knowledge';
import { t } from '../i18n';
import { label } from '../labels';
import { href } from '../router';

const plain = (s: string) => s.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase();

export default function Lore() {
  const pages = useLore();
  const [q, setQ] = useState('');
  const [tag, setTag] = useState('');
  const tags = useMemo(() => subjects(pages ?? []), [pages]);
  const words = plain(q).split(/\s+/).filter(Boolean);
  const shown = (pages ?? []).filter((p) => (!tag || p.tags.includes(tag)) && words.every((w) => plain(p.text).includes(w)));
  return (
    <section aria-labelledby="lore-title">
      <header className="bar">
        <h1 id="lore-title">{t('lore.title')}</h1>
      </header>
      <p className="muted">{t('lore.intro')}</p>
      {pages === null && <p className="muted">{t('common.loading')}</p>}
      {pages?.length === 0 && <p className="muted">{t('lore.none')}</p>}
      {!!pages?.length && (
        <div className="filters" role="search" aria-label={t('lore.search')}>
          <input type="search" value={q} placeholder={t('lore.search')} aria-label={t('lore.search')} onChange={(e) => setQ(e.target.value)} />
          <select value={tag} aria-label={t('lore.subject')} onChange={(e) => setTag(e.target.value)}>
            <option value="">{t('lore.allSubjects')}</option>
            {tags.map((s) => (
              <option key={s.tag} value={s.tag}>
                {s.name}
              </option>
            ))}
          </select>
          <span className="muted small" role="status">
            {t('hub.shownOf', { n: shown.length, total: pages.length })}
          </span>
        </div>
      )}
      <ul className="lore-pages">
        {shown.map((p) => (
          <li key={p.id} className="card">
            <div className="tags">
              <span className={`tag ${p.level === 'hearsay' ? 'warn' : p.level === 'public' ? 'mine' : ''}`}>{t(`lore.${p.level}`)}</span>
              {p.tags.map((x) => (
                <span key={x} className="tag">
                  {label('loreTag', x)}
                </span>
              ))}
            </div>
            <p>{p.text}</p>
            {p.level !== 'public' && <p className="muted small">
              {p.knownBy.length === 0
                ? t('lore.knownByNone')
                : p.knownBy.map((w, i) => (
                    <span key={w.key}>
                      {i ? ', ' : `${t('lore.knownBy')} `}
                      <a href={href({ page: 'characters', name: w.key })}>{w.name}</a>
                    </span>
                  ))}
            </p>}
          </li>
        ))}
      </ul>
    </section>
  );
}
