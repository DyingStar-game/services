import { useRef, useState } from 'react';
import { api, type CharacterPrompt, type TalkAnswer } from '../api';
import type { DefinitionForm } from '../definition/model';
import { explain } from '../labels';
import { t, tx } from '../i18n';

/** `from`: how the character came to say it (its lines only). */
type Line = { who: 'player' | 'npc'; text: string; from?: TalkAnswer };

/** The languages a player's game may be in. */
const LANGUAGES = ['fr', 'en', 'es', 'de'];

/** Where a line comes from, in the author's words. */
function origin(a: TalkAnswer): string {
  const at = { dialogue: a.dialogue ?? '', node: a.node ?? '' };
  // The lines nobody wrote as a dialogue: a dodge, a secret, who is who, the news.
  if (a.source === 'written') {
    const own = a.dialogue?.match(/^(secret|dodge|who)_|^(world)$/);
    if (own) return t({ secret: tx('talk.fromSecret'), dodge: tx('talk.fromDodge'), who: tx('talk.fromWho'), world: tx('talk.fromWorld') }[(own[1] ?? own[2]) as 'who']);
  }
  const texts: Record<TalkAnswer['source'], string> = {
    written: t('talk.fromWritten', at),
    phrased: t('talk.fromPhrased', at),
    model: a.lore.length ? t('talk.fromModelLore', { n: a.lore.length }) : t('talk.fromModel'),
    quiet: t('talk.fromQuiet'),
    noModel: t('talk.fromNoModel'),
    noText: t('talk.fromNoText', at),
  };
  return texts[a.source];
}

/**
 * Talk to the character without it being in game, as a player would hear it: its saved
 * dialogues answer first, then its model, with the character as it is on the screen.
 * Each line says where it comes from. Nothing is kept. `proposalsOf`: with what this narrator
 * proposes in place of what is in use.
 */
export function Talk({ d, proposalsOf }: { d: DefinitionForm; proposalsOf?: string }) {
  const [lines, setLines] = useState<Line[]>([]);
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [prompt, setPrompt] = useState<CharacterPrompt | null>(null);
  const [lang, setLang] = useState(LANGUAGES[0]);
  const [withoutModel, setWithoutModel] = useState(false);
  /** As if the player had come this far with it. */
  const [far, setFar] = useState<{ trust?: number; days?: number; stage?: number }>({});
  const end = useRef<HTMLDivElement>(null);

  if (!d.llm && !d.dialogues?.length && !d.mind && !d.dodges?.length) return <p className="muted">{t('talk.noPersonality')}</p>;

  const last = lines[lines.length - 1]?.from;

  /** The talk so far, as the client takes it. */
  const past = () => ({
    history: lines.map((l) => [l.who, l.from ? (l.from.say ?? '') : l.text]).filter(([, text]) => text) as [string, string][],
    // One answer follows each line of the player.
    choices: lines.filter((l) => l.from).map((l) => l.from?.choice ?? null),
    lang,
    ...(proposalsOf !== undefined && { proposalsOf }),
    ...(Object.keys(far).length > 0 && { story: far }),
  });

  /** What this line brought to their story: a step, a secret told. */
  const brought = (i: number): string[] => {
    const now = lines[i].from?.story ?? {};
    const before = lines.slice(0, i).reverse().find((l) => l.from)?.from?.story ?? {};
    const out: string[] = [];
    if (now.stage && now.stage !== (before.stage ?? far.stage)) out.push(t('talk.stage', { n: now.stage, title: d.arc?.[now.stage - 1]?.title ?? '' }));
    for (const k of Object.keys(now)) if (k.startsWith('knows.') && !before[k]) out.push(t('talk.secretTold', { id: k.slice('knows.'.length) }));
    return out;
  };
  const hasStory = !!d.arc?.length || !!d.dodges?.some((x) => x.reveal);
  const howFar = (key: 'trust' | 'days' | 'stage', min: number, max: number) => (
    <label>
      {t(`cond.${key}`)}{' '}
      <input
        type="number"
        min={min}
        max={max}
        title={t(`cond.${key}Hint`)}
        value={far[key] ?? ''}
        onChange={(e) =>
          setFar(({ [key]: _, ...rest }) => (e.target.value === '' ? rest : { ...rest, [key]: Math.round(Number(e.target.value)) }))
        }
      />
    </label>
  );

  const send = async () => {
    const said = text.trim();
    if (!said || busy) return;
    setBusy(true);
    setError(null);
    const soFar = past();
    const before = lines;
    setLines((x) => [...x, { who: 'player', text: said }]);
    setText('');
    try {
      const r = await api.talk(d, said, { ...soFar, withoutModel });
      setLines((x) => [...x, { who: 'npc', text: r.say ?? t('talk.keepsQuiet'), from: r }]);
    } catch (e) {
      // Not answered: the line goes back to be said again.
      setLines(before);
      setText(said);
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
      setPrompt(await api.characterPrompt(d, lastPlayer || t('talk.promptSample'), past()));
    } catch (e) {
      setError(explain(e));
    }
  };

  return (
    <section className="panel wide talk" aria-labelledby="talk-title">
      <h2 id="talk-title">{t('talk.title', { name: d.name })}</h2>
      <p className="muted small">{t('talk.hint')}</p>
      <div className="row talk-options">
        <label>
          {t('talk.lang')}{' '}
          <select value={lang} onChange={(e) => setLang(e.target.value)}>
            {LANGUAGES.map((l) => (
              <option key={l} value={l}>
                {new Intl.DisplayNames([l], { type: 'language' }).of(l)}
              </option>
            ))}
          </select>
        </label>
        <label className="check">
          <input type="checkbox" checked={withoutModel} onChange={(e) => setWithoutModel(e.target.checked)} /> {t('talk.withoutModel')}
        </label>
      </div>
      {(hasStory || !!d.dialogues?.length) && (
        <details open={hasStory}>
          <summary>{t('talk.asIf')}</summary>
          <div className="row talk-options">
            {howFar('trust', -100, 100)}
            {howFar('days', 1, 100)}
            {!!d.arc?.length && howFar('stage', 0, d.arc.length)}
          </div>
        </details>
      )}
      <div className="talk-log" role="log" aria-live="polite" aria-label={t('talk.log')}>
        {lines.length === 0 && <p className="muted">{t('talk.empty')}</p>}
        {lines.map((l, i) => (
          <p key={i} className={`line ${l.who}`}>
            <strong>{l.who === 'player' ? t('talk.you') : d.name}</strong> {l.text}
            {l.from && (
              <small className={`origin${l.from.source === 'noText' || l.from.source === 'noModel' ? ' warn' : ''}`}>
                {origin(l.from)}
                {l.from.ended && ` ${t('talk.ended')}`}
              </small>
            )}
            {l.from &&
              brought(i).map((b) => (
                <small key={b} className="origin brought">
                  {b}
                </small>
              ))}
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
        <button type="button" disabled={!lines.length} onClick={() => (setLines([]), setError(null))}>
          {t('talk.restart')}
        </button>
      </form>
      {last?.model && last.latencyMs > 0 && <p className="muted small">{t('talk.answered', { model: last.model, ms: last.latencyMs })}</p>}
      {d.llm && (
        <p>
          <button type="button" onClick={() => void showPrompt()}>
            {t('talk.showPrompt')}
          </button>
        </p>
      )}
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
