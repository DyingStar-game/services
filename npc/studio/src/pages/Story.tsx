// The story as it goes (`#/story`): the characters' secrets, how many players were told each, and what everybody knows.
// A lead makes a secret found out, or an event, known to all.
import { useCallback, useEffect, useState } from 'react';
import { api, type JournalEntry, type Secret, type WorldFact } from '../api';
import { free } from '../character/model';
import { getLang, t } from '../i18n';
import { explain } from '../labels';
import { secretName } from '../lib/story';
import { useRights } from '../rights';
import { href } from '../router';
import { useDialogs } from '../ui/dialogs';
import { Notice, type Message } from '../ui/Notice';
import { WordsInput } from '../ui/WordsInput';

export default function Story() {
  const [story, setStory] = useState<{ secrets: Secret[]; world: WorldFact[]; journal: JournalEntry[] } | null>(null);
  const [message, setMessage] = useState<Message>(null);
  /** What a lead is about to tell the world. */
  const [draft, setDraft] = useState<WorldFact | null>(null);
  const { publishes } = useRights();
  const dialogs = useDialogs();
  const load = useCallback(async () => {
    try {
      setStory(await api.story());
    } catch (e) {
      setStory({ secrets: [], world: [], journal: [] });
      setMessage({ text: explain(e), bad: true });
    }
  }, []);
  useEffect(() => void load(), [load]);

  const tell = async (f: WorldFact) => {
    try {
      const id = f.id || free(secretName(f.about[0]), (story?.world ?? []).map((w) => w.id));
      await api.tellTheWorld(id, { text: f.text, about: f.about });
      setDraft(null);
      await load();
      setMessage({ text: t('story.told') });
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };
  const untell = async (f: WorldFact) => {
    const ok = await dialogs.confirm({ title: t('story.untellTitle'), body: t('story.untellBody', { text: f.text }), confirm: t('story.untell'), danger: true });
    if (!ok) return;
    try {
      await api.untellTheWorld(f.id);
      await load();
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };
  if (!story) return <p className="muted">{t('common.loading')}</p>;
  return (
    <section aria-labelledby="story-title">
      <header className="bar">
        <h1 id="story-title">{t('story.title')}</h1>
        <div className="grow" />
        {publishes && (
          <button type="button" className="primary" aria-expanded={!!draft} onClick={() => setDraft({ id: '', text: '', about: [] })}>
            {t('story.newFact')}
          </button>
        )}
      </header>
      <Notice message={message} onClose={() => setMessage(null)} />
      <p className="muted">{t('story.intro')}</p>
      {draft && (
        <form className="card-edit" aria-label={t('story.newFact')} onSubmit={(e) => (e.preventDefault(), void tell(draft))}>
          <p className="muted small">{t('story.factHint')}</p>
          <label>
            {t('story.factText')}
            <textarea rows={2} maxLength={300} autoFocus value={draft.text} placeholder={t('story.factExample')} onChange={(e) => setDraft({ ...draft, text: e.target.value })} />
          </label>
          <label>
            {t('narration.about')}
            <WordsInput value={draft.about} placeholder={t('narration.aboutExample')} onChange={(about) => setDraft({ ...draft, about })} />
          </label>
          <div className="row-buttons">
            <button type="submit" className="primary" disabled={!draft.text.trim() || !draft.about.length}>
              {t('story.tell')}
            </button>
            <button type="button" onClick={() => setDraft(null)}>
              {t('common.cancel')}
            </button>
          </div>
        </form>
      )}
      <h2>{t('story.secrets')}</h2>
      {story.secrets.length === 0 && <p className="muted">{t('story.noSecret')}</p>}
      <ul className="cards">
        {story.secrets.map((s) => (
          <li key={s.id} className="card" aria-label={s.id}>
            <div className="tags">
              <span className="tag">{s.id}</span>
              {(s.players > 0 || !s.public) && <span className="tag">{s.players ? t('story.players', { n: s.players }) : t('story.nobody')}</span>}
              {s.public && <span className="tag mine">{t('story.public')}</span>}
            </div>
            <p>« {s.say} »</p>
            <p className="muted small">
              {s.of.map((o, i) => (
                <span key={`${o.kind}/${o.name}`}>
                  {i ? ', ' : ''}
                  <a href={href(o.kind === 'definition' ? { page: 'characters', name: o.name } : { page: 'portraits', name: o.name })}>{o.title}</a>
                </span>
              ))}
            </p>
            {publishes && !s.public && (
              <footer>
                <button type="button" onClick={() => setDraft({ id: s.id, text: '', about: s.about })}>
                  {t('story.makePublic')}
                </button>
              </footer>
            )}
          </li>
        ))}
      </ul>
      <h2>{t('story.world')}</h2>
      {story.world.length === 0 && <p className="muted">{t('story.noFact')}</p>}
      <ul className="cards">
        {story.world.map((f) => (
          <li key={f.id} className="card" aria-label={f.text}>
            <p>{f.text}</p>
            <p className="muted small">{t('story.about', { words: f.about.join(', ') })}</p>
            {publishes && (
              <footer>
                <button type="button" className="danger" onClick={() => void untell(f)}>
                  {t('story.untell')}
                </button>
              </footer>
            )}
          </li>
        ))}
      </ul>
      <h2>{t('story.journal')}</h2>
      <p className="muted small">{t('story.journalHint')}</p>
      {story.journal.length === 0 && <p className="muted">{t('story.noNews')}</p>}
      <ul className="cards">
        {story.journal.map((e) => (
          <li key={`${e.village}/${e.kind}/${e.at}`} className="card" aria-label={getLang() === 'fr' ? e.fr : e.en}>
            <div className="tags">
              <span className="tag">{e.village}</span>
            </div>
            <p>« {getLang() === 'fr' ? e.fr : e.en} »</p>
            <p className="muted small">{new Date(e.at * 1000).toLocaleString(getLang())}</p>
          </li>
        ))}
      </ul>
    </section>
  );
}
