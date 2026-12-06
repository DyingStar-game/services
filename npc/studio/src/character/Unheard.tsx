import { useCallback, useEffect, useState } from 'react';
import { api } from '../api';
import { t } from '../i18n';
import { explain } from '../labels';
import type { DialogueFile } from '../dialogue/model';

type Line = { npc: string; text: string; key: string; times: number };

/**
 * What players said to this character's NPCs that none of its dialogues took (a week, the
 * most said first): what players really type. One click turns a sentence into a keyword
 * that opens a dialogue, the one the owner picks; or forgets it.
 */
export function Unheard({
  name,
  dialogues,
  dirty,
  onChanged,
}: {
  name: string;
  dialogues: string[];
  /** The open dialogue has changes not saved: a keyword added now would be lost or lose them. */
  dirty: boolean;
  /** A dialogue was changed here: the editor shows it again. */
  onChanged: () => void;
}) {
  const [lines, setLines] = useState<Line[] | null>(null);
  const [target, setTarget] = useState(dialogues[0] ?? '');
  const [words, setWords] = useState<Record<string, string>>({});
  const [problem, setProblem] = useState<string | null>(null);

  const read = useCallback(async () => {
    try {
      const npcs = (await api.npcs()).items.filter((n) => n.definition === name);
      const all = await Promise.all(npcs.map((n) => api.unheard(n.id).then((r) => r.items.map((i) => ({ ...i, npc: n.id })))));
      const merged = new Map<string, Line>();
      for (const l of all.flat()) {
        const old = merged.get(l.key);
        merged.set(l.key, old ? { ...old, times: old.times + l.times } : l);
      }
      setLines([...merged.values()].sort((a, b) => b.times - a.times));
    } catch {
      setLines([]);
    }
  }, [name]);
  useEffect(() => {
    void read();
  }, [read]);
  useEffect(() => {
    if (!dialogues.includes(target)) setTarget(dialogues[0] ?? '');
  }, [dialogues, target]);

  const forget = async (l: Line) => {
    await api.forgetUnheard(l.npc, l.key).catch(() => undefined);
    await read();
  };
  const addKeyword = async (l: Line) => {
    const word = (words[l.key] ?? l.key).trim();
    if (!word || !target) return;
    setProblem(null);
    try {
      const file = await api.get<DialogueFile>('dialogues', target);
      const form = file.form;
      if (!form) return;
      const match = form.start.match ?? [];
      if (!match.includes(word)) form.start.match = [...match, word];
      await api.save('dialogues', target, { form, note: t('unheard.note', { w: word }) });
      await forget(l);
      onChanged();
    } catch (e) {
      setProblem(explain(e));
    }
  };

  if (lines === null || lines.length === 0) return null;
  return (
    <section className="panel wide unheard" aria-labelledby="unheard-title">
      <h2 id="unheard-title">{t('unheard.title')}</h2>
      <p className="muted small">{t('unheard.hint')}</p>
      {dirty && <p className="muted small">{t('unheard.saveFirst')}</p>}
      {problem && <p role="alert" className="notice bad">{problem}</p>}
      <label>
        {t('unheard.openWith')}
        <select value={target} onChange={(e) => setTarget(e.target.value)}>
          {dialogues.map((d) => (
            <option key={d} value={d}>
              {d}
            </option>
          ))}
        </select>
      </label>
      <ul className="unheard-list">
        {lines.slice(0, 20).map((l) => (
          <li key={l.key}>
            <span>
              « {l.text} » {l.times > 1 && <span className="tag">×{l.times}</span>}
            </span>
            <input
              aria-label={t('unheard.keyword', { w: l.text })}
              value={words[l.key] ?? l.key}
              onChange={(e) => setWords({ ...words, [l.key]: e.target.value })}
            />
            <button type="button" className="small" disabled={dirty || !target} onClick={() => void addKeyword(l)}>
              {t('unheard.add')}
            </button>
            <button type="button" className="icon" title={t('unheard.forget')} onClick={() => void forget(l)}>
              ×
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}
