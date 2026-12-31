import { useEffect, useMemo, useState } from 'react';
import { api, type DialogueTranslations } from '../api';
import { explain } from '../labels';
import { t } from '../i18n';
import type { DialogueFile, Translation } from './model';

type Row = DialogueTranslations['languages'][number]['rows'][number];

const split = (s: string) =>
  s
    .split(',')
    .map((w) => w.trim())
    .filter(Boolean);

/**
 * The translations of a dialogue: asked of the model once, read by the author against the source,
 * and played only once marked as read. A text whose source was changed since is outdated and waits
 * for a new translation (the source line is said in the meantime).
 */
export function TranslatePanel({ d, onChange }: { d: DialogueFile; onChange: (d: DialogueFile) => void }) {
  const [info, setInfo] = useState<DialogueTranslations | null>(null);
  const [language, setLanguage] = useState('');
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const snapshot = useMemo(() => JSON.stringify(d), [d]);

  useEffect(() => {
    let live = true;
    api
      .dialogueTranslations(JSON.parse(snapshot))
      .then((r) => live && setInfo(r))
      .catch((e) => live && setError(explain(e)));
    return () => {
      live = false;
    };
  }, [snapshot]);

  const set = (lang: string, tr: Translation | null) => {
    const translations = { ...(d.translations ?? {}) };
    if (tr) translations[lang] = tr;
    else delete translations[lang];
    onChange({ ...d, translations });
  };

  const translate = async (lang: string) => {
    setBusy(lang);
    setError(null);
    try {
      const r = await api.translateDialogue(d, lang);
      set(r.language, r.translation as unknown as Translation);
      setLanguage('');
    } catch (e) {
      setError(explain(e));
    } finally {
      setBusy(null);
    }
  };

  const edit = (lang: string, row: Row, value: string) => {
    const tr = d.translations?.[lang];
    const e = tr?.entries[row.key];
    if (!tr || !e) return;
    const entry = Array.isArray(row.source) ? { ...e, words: split(value) } : { ...e, text: value };
    set(lang, { ...tr, entries: { ...tr.entries, [row.key]: entry } });
  };

  return (
    <div className="form">
      <h2>{t('translate.title')}</h2>
      <p className="muted small">{t('translate.intro')}</p>
      <label>
        {t('translate.glossary')}
        <input
          value={(d.glossary ?? []).join(', ')}
          onChange={(e) => onChange({ ...d, glossary: split(e.target.value) })}
          placeholder={t('translate.glossaryHint')}
        />
      </label>
      {error && <div className="issue">{error}</div>}
      {info?.languages.length === 0 && <p className="muted">{t('translate.none')}</p>}
      {info?.languages.map((l) => (
        <div key={l.language} className="card">
          <strong>{l.language}</strong>{' '}
          <span className={l.reviewed ? 'badge ok' : 'badge'}>{l.reviewed ? t('translate.reviewed') : t('translate.draft')}</span>
          <div className="muted small">{t('translate.upToDate', { ok: l.total - l.stale, total: l.total })}</div>
          <div className="row">
            {l.stale > 0 && (
              <button onClick={() => translate(l.language)} disabled={busy !== null}>
                {busy === l.language ? t('translate.working') : t('translate.redo', { n: l.stale })}
              </button>
            )}
            <button onClick={() => setOpen(open === l.language ? null : l.language)}>{t('translate.read')}</button>
            <button
              className={l.reviewed ? '' : 'primary'}
              onClick={() => d.translations?.[l.language] && set(l.language, { ...d.translations[l.language], reviewed: !l.reviewed })}
            >
              {l.reviewed ? t('translate.backToDraft') : t('translate.markReviewed')}
            </button>
            <button onClick={() => set(l.language, null)}>{t('translate.remove')}</button>
          </div>
          {open === l.language && (
            <div className="rows">
              {l.rows.map((r) => (
                <label key={r.key} className={r.fresh ? '' : 'outdated'}>
                  <span className="muted small">
                    {Array.isArray(r.source) ? r.source.join(', ') : String(r.source)}
                    {!r.fresh && ` — ${t('translate.outdated')}`}
                  </span>
                  <input
                    value={r.words.length ? r.words.join(', ') : (r.text ?? '')}
                    onChange={(e) => edit(l.language, r, e.target.value)}
                  />
                </label>
              ))}
            </div>
          )}
        </div>
      ))}
      <label>
        {t('translate.add')}
        <input value={language} onChange={(e) => setLanguage(e.target.value)} placeholder={t('translate.addHint')} />
      </label>
      <button className="primary" disabled={busy !== null || language.trim().length < 2} onClick={() => translate(language.trim())}>
        {busy && busy === language.trim() ? t('translate.working') : t('translate.translate')}
      </button>
    </div>
  );
}
