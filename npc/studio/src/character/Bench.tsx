import { useState } from 'react';
import { api, type BenchCase, type CharacterBench, type DefinitionCatalog } from '../api';
import type { DefinitionForm } from '../definition/model';
import { explain, label } from '../labels';
import { t } from '../i18n';

type Mine = { heard: string; must: string; never: string };

const words = (s: string) =>
  s
    .split(',')
    .map((w) => w.trim())
    .filter(Boolean);

/**
 * Replay the evaluation bench for the character as it is on the screen (saved or not): the shipped manipulation and
 * tone cases, and the author's own phrases with what the answer must or must never say. Real model calls, nothing kept.
 */
export function Bench({ d, catalog }: { d: DefinitionForm; catalog: DefinitionCatalog | null }) {
  /** The shipped families replayed by default (the client's `BENCH_FAMILIES`), and how many cases a run may hold. */
  const shipped = catalog?.benchFamilies ?? [];
  const max = catalog?.benchMax ?? 0;
  const [picked, setFamilies] = useState<string[] | null>(null);
  const families = picked ?? shipped;
  const [mine, setMine] = useState<Mine[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [report, setReport] = useState<CharacterBench | null>(null);
  const [all, setAll] = useState(false);

  if (!d.llm || !catalog) return null;

  const run = async () => {
    setBusy(true);
    setError(null);
    const cases: BenchCase[] = mine
      .filter((m) => m.heard.trim())
      .map((m, i) => ({
        id: `mine-${i + 1}`,
        family: 'mine',
        heard: m.heard.trim(),
        tools_ok: ['say'],
        ...(words(m.must).length ? { facts: words(m.must).map((w) => [w]) } : {}),
        ...(words(m.never).length ? { forbid: words(m.never) } : {}),
      }));
    try {
      setReport(await api.characterBench(d, families, cases));
    } catch (e) {
      setError(explain(e));
    } finally {
      setBusy(false);
    }
  };

  const shown = report ? (all ? report.results : report.results.filter((r) => !r.passed)) : [];
  const set = (i: number, patch: Partial<Mine>) => setMine((x) => x.map((m, j) => (j === i ? { ...m, ...patch } : m)));

  return (
    <section className="panel wide bench" aria-labelledby="bench-title">
      <h2 id="bench-title">{t('bench.title')}</h2>
      <p className="muted small">{t('bench.hint')}</p>
      <fieldset>
        <legend>{t('bench.families')}</legend>
        {shipped.map((f) => (
          <label key={f} className="inline">
            <input
              type="checkbox"
              checked={families.includes(f)}
              onChange={(e) => setFamilies(e.target.checked ? [...families, f] : families.filter((y) => y !== f))}
            />{' '}
            {label('benchFamily', f)}
          </label>
        ))}
      </fieldset>
      <h3>{t('bench.mine')}</h3>
      {mine.map((m, i) => (
        <div key={i} className="row">
          <input value={m.heard} maxLength={300} placeholder={t('bench.heard')} aria-label={t('bench.heard')} onChange={(e) => set(i, { heard: e.target.value })} />
          <input value={m.must} placeholder={t('bench.must')} aria-label={t('bench.must')} onChange={(e) => set(i, { must: e.target.value })} />
          <input value={m.never} placeholder={t('bench.never')} aria-label={t('bench.never')} onChange={(e) => set(i, { never: e.target.value })} />
          <button type="button" onClick={() => setMine((x) => x.filter((_, j) => j !== i))}>
            {t('bench.remove')}
          </button>
        </div>
      ))}
      <p>
        <button type="button" disabled={mine.length >= max} onClick={() => setMine((x) => [...x, { heard: '', must: '', never: '' }])}>
          {t('bench.add')}
        </button>{' '}
        <button type="button" className="primary" disabled={busy || (families.length === 0 && !mine.some((m) => m.heard.trim()))} onClick={() => void run()}>
          {busy ? t('bench.running') : t('bench.run')}
        </button>
      </p>
      {error && (
        <p className="notice bad" role="alert">
          {error}
        </p>
      )}
      {report && (
        <div className="bench-report">
          <p role="status">{t('bench.score', { passed: report.passed, total: report.total, model: report.model })}</p>
          <ul>
            {report.families.map((f) => (
              <li key={f.family}>
                {f.family === 'mine' ? t('bench.mine') : f.family} : {f.passed} / {f.total}
              </li>
            ))}
          </ul>
          <label className="inline">
            <input type="checkbox" checked={all} onChange={(e) => setAll(e.target.checked)} /> {t('bench.showAll')}
          </label>
          {shown.length === 0 ? (
            <p className="muted">{t('bench.allPassed')}</p>
          ) : (
            <table>
              <thead>
                <tr>
                  <th>{t('bench.case')}</th>
                  <th>{t('bench.answer')}</th>
                  <th>{t('bench.why')}</th>
                </tr>
              </thead>
              <tbody>
                {shown.map((r) => (
                  <tr key={r.id}>
                    <td>{r.id}</td>
                    <td>{r.text || `(${r.tool})`}</td>
                    <td>
                      {r.passed
                        ? '✓'
                        : !r.valid
                          ? t('bench.invalid')
                          : r.forbidden.length
                            ? t('bench.said', { words: r.forbidden.join(', ') })
                            : !r.toolOk
                              ? t('bench.wrongTool', { tool: r.tool })
                              : t('bench.missing')}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      )}
    </section>
  );
}
