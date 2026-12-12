import { useRef, useState } from 'react';
import { api, type CharacterPrompt } from '../api';
import type { DefinitionForm } from '../definition/model';
import { explain } from '../labels';
import { t } from '../i18n';

type Line = { who: 'player' | 'npc'; text: string };

/**
 * Talk to the character without it being in game: its model answers as it would to a
 * player, with its persona as it is are on the screen (saved or not). Nothing is
 * kept. Its written dialogues have their own trial, on their canvas.
 */
export function Talk({ d }: { d: DefinitionForm }) {
  const [lines, setLines] = useState<Line[]>([]);
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [prompt, setPrompt] = useState<CharacterPrompt | null>(null);
  const [meta, setMeta] = useState<{ model: string; ms: number } | null>(null);
  const end = useRef<HTMLDivElement>(null);

  if (!d.llm) return <p className="muted">{t('talk.noPersonality')}</p>;

  const send = async () => {
    const said = text.trim();
    if (!said || busy) return;
    setBusy(true);
    setError(null);
    const history = lines.map((l) => [l.who, l.text] as [string, string]);
    setLines((x) => [...x, { who: 'player', text: said }]);
    setText('');
    try {
      const r = await api.talk(d, said, history);
      setLines((x) => [...x, { who: 'npc', text: r.say ?? t('talk.keepsQuiet') }]);
      setMeta({ model: r.model, ms: r.latencyMs });
    } catch (e) {
      setError(explain(e));
    } finally {
      setBusy(false);
      requestAnimationFrame(() => end.current?.scrollIntoView?.({ block: 'nearest' }));
    }
  };

  const showPrompt = async () => {
    setError(null);
    try {
      const lastPlayer = [...lines].reverse().find((l) => l.who === 'player')?.text ?? text.trim();
      setPrompt(await api.characterPrompt(d, lastPlayer || t('talk.promptSample'), lines.map((l) => [l.who, l.text] as [string, string])));
    } catch (e) {
      setError(explain(e));
    }
  };

  return (
    <section className="panel wide talk" aria-labelledby="talk-title">
      <h2 id="talk-title">{t('talk.title', { name: d.name })}</h2>
      <p className="muted small">{t('talk.hint')}</p>
      <div className="talk-log" role="log" aria-live="polite" aria-label={t('talk.log')}>
        {lines.length === 0 && <p className="muted">{t('talk.empty')}</p>}
        {lines.map((l, i) => (
          <p key={i} className={`line ${l.who}`}>
            <strong>{l.who === 'player' ? t('talk.you') : d.name}</strong> {l.text}
          </p>
        ))}
        <div ref={end} />
      </div>
      {error && (
        <p className="notice bad" role="alert">
          {error}
        </p>
      )}
      <form
        className="row"
        onSubmit={(e) => {
          e.preventDefault();
          void send();
        }}
      >
        <input value={text} maxLength={300} placeholder={t('talk.placeholder')} aria-label={t('talk.placeholder')} onChange={(e) => setText(e.target.value)} />
        <button type="submit" className="primary" disabled={busy || !text.trim()}>
          {busy ? t('talk.thinking') : t('talk.send')}
        </button>
        <button type="button" disabled={!lines.length} onClick={() => (setLines([]), setMeta(null), setError(null))}>
          {t('talk.restart')}
        </button>
      </form>
      {meta && <p className="muted small">{t('talk.answered', { model: meta.model, ms: meta.ms })}</p>}
      <p>
        <button type="button" onClick={() => void showPrompt()}>
          {t('talk.showPrompt')}
        </button>
      </p>
      {prompt && (
        <div className="prompt-preview">
          <p className="muted small">{t('talk.promptHint', { model: prompt.model, version: prompt.promptVersion, lore: prompt.lore })}</p>
          <h3>{t('talk.promptSystem')}</h3>
          <pre>{prompt.system}</pre>
          <h3>{t('talk.promptUser')}</h3>
          <pre>{prompt.user}</pre>
        </div>
      )}
    </section>
  );
}
