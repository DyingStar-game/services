// Situations kept to be replayed: what the mind makes of each now, against an earlier version.
import { useState } from 'react';
import { api, type Version } from '../api';
import { t } from '../i18n';
import { explain, goal as goalLabel } from '../labels';
import { type MindForm } from './model';

export type Situation = { set: Record<string, number>; event?: { hears?: string; meets?: 'player' | 'npc' } };
export type Scenario = { name: string; situation: Situation };
type Row = { name: string; before: string | null; now: string | null };

const keyOf = (mind: string) => `studio.scenarios.${mind}`;

export function loadScenarios(mind: string): Scenario[] {
  try {
    const raw = JSON.parse(localStorage.getItem(keyOf(mind)) ?? '[]');
    return Array.isArray(raw) ? raw.filter((s) => s && typeof s.name === 'string' && s.situation) : [];
  } catch {
    return [];
  }
}

function keep(mind: string, list: Scenario[]) {
  try {
    localStorage.setItem(keyOf(mind), JSON.stringify(list));
  } catch {
    /* no storage */
  }
}

/** The goal a mind chooses in a situation (null: none). */
async function winner(form: unknown, s: Situation): Promise<string | null> {
  return (await api.tryMind(form, s.set, s.event)).winner ?? null;
}

/**
 * The situations of the bench kept under a name, replayed on the mind as it is and on an
 * earlier version of it: a change that moves what the NPC chooses shows at once.
 */
export function Scenarios({ mind, m, current, onLoad }: { mind: string; m: MindForm; current: Situation; onLoad: (s: Situation) => void }) {
  const [list, setList] = useState<Scenario[]>(() => loadScenarios(mind));
  const [name, setName] = useState('');
  const [versions, setVersions] = useState<Version[] | null>(null);
  const [against, setAgainst] = useState<number | null>(null);
  const [rows, setRows] = useState<Row[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  const save = (next: Scenario[]) => {
    setList(next);
    keep(mind, next);
  };
  const add = () => {
    const n = name.trim();
    if (!n) return;
    save([...list.filter((s) => s.name !== n), { name: n, situation: current }]);
    setName('');
  };
  const prepare = async () => {
    try {
      const h = await api.history('minds', mind);
      const v = h.items.filter((x) => !x.deleted);
      setVersions(v);
      setAgainst(v[0]?.version ?? null);
    } catch (e) {
      setError(explain(e));
    }
  };
  const replay = async () => {
    if (against === null) return;
    try {
      const old = await api.get<MindForm>('minds', mind, against);
      if (!old.form) throw new Error(t('scenarios.noForm'));
      const out: Row[] = [];
      for (const s of list) out.push({ name: s.name, before: await winner(old.form, s.situation), now: await winner(m, s.situation) });
      setRows(out);
      setError(null);
    } catch (e) {
      setError(explain(e));
    }
  };

  return (
    <details className="scenarios">
      <summary>{t('scenarios.title', { n: list.length })}</summary>
      <p className="muted small">{t('scenarios.intro')}</p>
      <div className="row">
        <input aria-label={t('scenarios.name')} placeholder={t('scenarios.name')} value={name} onChange={(e) => setName(e.target.value)} />
        <button type="button" className="small" disabled={!name.trim()} onClick={add}>
          {t('scenarios.keep')}
        </button>
      </div>
      <ul>
        {list.map((s) => (
          <li key={s.name}>
            <button type="button" className="link" onClick={() => onLoad(s.situation)}>
              {s.name}
            </button>{' '}
            <button type="button" className="icon" aria-label={t('scenarios.forget', { name: s.name })} onClick={() => save(list.filter((x) => x !== s))}>
              ×
            </button>
          </li>
        ))}
      </ul>
      {list.length > 0 &&
        (versions === null ? (
          <button type="button" className="small" onClick={() => void prepare()}>
            {t('scenarios.compare')}
          </button>
        ) : versions.length === 0 ? (
          <p className="muted small">{t('scenarios.noEarlier')}</p>
        ) : (
          <div className="row">
            <label>
              {t('scenarios.against')}
              <select value={against ?? ''} onChange={(e) => setAgainst(Number(e.target.value))}>
                {versions.map((v) => (
                  <option key={v.version} value={v.version}>
                    {t('scenarios.version', { n: v.version, at: new Date(v.at).toLocaleString() })}
                  </option>
                ))}
              </select>
            </label>
            <button type="button" className="small" onClick={() => void replay()}>
              {t('scenarios.replay')}
            </button>
          </div>
        ))}
      {error && <div className="issue">{error}</div>}
      {rows && (
        <table className="compare" aria-label={t('scenarios.result')}>
          <thead>
            <tr>
              <th>{t('scenarios.situation')}</th>
              <th>{t('scenarios.before')}</th>
              <th>{t('scenarios.now')}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((r) => (
              <tr key={r.name} className={r.before === r.now ? '' : 'differs'}>
                <td>{r.name}</td>
                <td>{(r.before && goalLabel(r.before)) || t('scenarios.nothing')}</td>
                <td>
                  {(r.now && goalLabel(r.now)) || t('scenarios.nothing')}
                  {r.before !== r.now && <strong> ≠</strong>}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </details>
  );
}
