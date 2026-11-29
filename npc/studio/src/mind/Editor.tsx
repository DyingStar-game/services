import { useEffect, useMemo, useRef, useState } from 'react';
import { api, type Bench, type MindCatalog, type Version } from '../api';
import { explain, goal as goalLabel } from '../labels';
import {
  EFFECTS,
  TRIGGERS,
  effectKind,
  makeEffect,
  makeTrigger,
  triggerKind,
  type EffectKind,
  type RuleDef,
  type RuleEffect,
  type TriggerKind,
  STEP_LABELS,
  checkMind,
  curveKind,
  curveValue,
  makeCurve,
  makeStep,
  range,
  stepKind,
  type Consider,
  type Curve,
  type CurveKind,
  type Goal,
  type Method,
  type MindForm,
  type Need,
  type Step,
  type StepKind,
  type TraitDef,
} from './model';
import { t, tx } from '../i18n';

type Tab = 'needs' | 'traits' | 'goals' | 'tasks' | 'rules' | 'dialogues' | 'advanced';
const TABS: [Tab, string][] = [
  ['needs', tx('Besoins')],
  ['traits', tx('Caractère')],
  ['goals', tx('Buts')],
  ['tasks', tx('Tâches')],
  ['rules', tx('Règles')],
  ['dialogues', tx('Dialogues')],
  ['advanced', tx('Avancé')],
];

const CURVES: [CurveKind, string][] = [
  ['bool', tx('dès qu’il y en a')],
  ['not', tx('seulement quand il n’y en a pas')],
  ['linear', tx('plus il y en a, plus ça compte')],
  ['inverse', tx('moins il y en a, plus ça compte')],
  ['logistic', tx('bascule autour d’une valeur')],
  ['threshold', tx('à partir d’une valeur')],
];

/** A mind: its needs, its character, its goals and their tasks, with a test bench. */
export default function MindEditor({ name, fresh, onClose }: { name: string; fresh: MindForm | null; onClose: () => void }) {
  const [m, setM] = useState<MindForm | null>(fresh);
  const [from, setFrom] = useState<'own' | 'template' | 'new'>(fresh ? 'new' : 'own');
  const [version, setVersion] = useState<number | null>(null);
  const [dirty, setDirty] = useState(!!fresh);
  const [tab, setTab] = useState<Tab>('goals');
  const [note, setNote] = useState('');
  const [message, setMessage] = useState<{ text: string; bad?: boolean } | null>(null);
  const [catalog, setCatalog] = useState<MindCatalog | null>(null);
  const [history, setHistory] = useState<Version[] | null>(null);

  const load = async (v?: number) => {
    try {
      const r = await api.get<MindForm>('minds', name, v);
      setM(r.form);
      setFrom(r.from);
      setVersion(r.version);
      setDirty(false);
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };
  useEffect(() => {
    if (!fresh) load();
    api.mindCatalog().then(setCatalog, () => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [name]);

  const change = (next: MindForm) => {
    setM(next);
    setDirty(true);
  };
  const issues = useMemo(() => (m ? checkMind(m) : []), [m]);
  const blocking = issues.filter((i) => i.blocking);

  const save = async () => {
    if (!m) return;
    try {
      const r = await api.save('minds', name, { form: m, note: note.trim() || undefined });
      setVersion(r.version);
      setFrom('own');
      setDirty(false);
      setNote('');
      setHistory(null);
      setMessage({ text: t('Enregistré (version {version}). Les PNJ qui ont cet esprit le prennent à leur prochaine entrée en jeu.', { version: r.version }) });
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };

  if (!m) return <section className="muted">{message ? message.text : t('Chargement…')}</section>;
  const tasks = Object.keys(m.tasks ?? {});

  return (
    <section className="editor">
      <header className="bar">
        <button onClick={() => (!dirty || confirm(t('Quitter sans enregistrer vos modifications ?'))) && onClose()}>{t('← Esprits')}</button>
        <h1>{name}</h1>
        {from === 'template' && <span className="tag">{t('modèle')}</span>}
        {version && <span className="tag mine">{t('version')} {version}</span>}
        {dirty && <span className="tag warn">{t('non enregistré')}</span>}
        <div className="grow" />
        <button onClick={async () => setHistory((await api.history('minds', name)).items)}>{t('Versions')}</button>
        <input className="note" placeholder={t('Note pour cette version (facultatif)')} value={note} onChange={(e) => setNote(e.target.value)} />
        <button className="primary" disabled={!dirty || blocking.length > 0} title={blocking.map((b) => `${b.where} : ${b.text}`).join('\n')} onClick={save}>
          {t('Enregistrer')}
        </button>
      </header>
      {from === 'template' && (
        <div className="notice">{t('Cet esprit est un modèle fourni avec le client. En l’enregistrant, vous créez votre version, qui le remplace pour vos PNJ.')}</div>
      )}
      {message && (
        <div className={`notice ${message.bad ? 'bad' : ''}`} onClick={() => setMessage(null)}>
          {message.text}
        </div>
      )}
      {history && (
        <div className="panel">
          <h2>{t('Versions')}</h2>
          {history.length === 0 && <p className="muted">{t('Pas encore de version enregistrée.')}</p>}
          {history.map((v) => (
            <div key={v.version} className="version">
              <div>
                <strong>{t('Version')} {v.version}</strong> <span className="muted small">{new Date(v.at).toLocaleString('fr-FR')}</span>
                {v.note && <div className="small">{v.note}</div>}
              </div>
              {!v.deleted && v.version !== version && (
                <button
                  onClick={async () => {
                    const r = await api.restore('minds', name, v.version);
                    await load(r.version);
                    setHistory(null);
                    setMessage({ text: t('Version {version} rétablie.', { version: v.version }) });
                  }}
                >
                  {t('Rétablir')}
                </button>
              )}
            </div>
          ))}
          <footer>
            <button onClick={() => setHistory(null)}>{t('Fermer')}</button>
          </footer>
        </div>
      )}
      <div className="workspace">
        <div className="sheet">
          <div className="tabs">
            {TABS.map(([key, label]) => (
              <button key={key} className={tab === key ? 'on' : ''} onClick={() => setTab(key)}>
                {t(label)}
              </button>
            ))}
          </div>
          {issues.length > 0 && (
            <div className="issues">
              {issues.map((i, k) => (
                <div key={k} className="issue">
                  ⚠ {i.where} : {i.text}
                </div>
              ))}
            </div>
          )}
          {tab === 'needs' && <Needs m={m} onChange={change} />}
          {tab === 'traits' && <Traits m={m} onChange={change} />}
          {tab === 'goals' && <Goals m={m} onChange={change} catalog={catalog} tasks={tasks} />}
          {tab === 'tasks' && <Tasks m={m} onChange={change} catalog={catalog} />}
          {tab === 'rules' && <Rules m={m} onChange={change} />}
          {tab === 'dialogues' && <Dialogues m={m} onChange={change} catalog={catalog} />}
          {tab === 'advanced' && <Advanced m={m} onChange={change} />}
        </div>
        <aside className="inspector bench">
          <BenchPanel m={m} broken={blocking.length > 0} />
        </aside>
      </div>
    </section>
  );
}

// ─── Small pieces ────────────────────────────────────────────────────────────

const clean = (s: string) =>
  s
    .toLowerCase()
    .normalize('NFD')
    .replace(/[̀-ͯ]/g, '')
    .replace(/[^a-z0-9_]/g, '_');

function rename<T>(map: Record<string, T>, from: string, to: string): Record<string, T> {
  const out: Record<string, T> = {};
  for (const [k, v] of Object.entries(map)) out[k === from ? to : k] = v;
  return out;
}

function NameField({ value, taken, onRename }: { value: string; taken: string[]; onRename: (n: string) => void }) {
  const [v, setV] = useState(value);
  useEffect(() => setV(value), [value]);
  const ok = v && v !== value && !taken.includes(v);
  return (
    <input
      className="name"
      value={v}
      onChange={(e) => setV(clean(e.target.value))}
      onBlur={() => (ok ? onRename(v) : setV(value))}
      onKeyDown={(e) => e.key === 'Enter' && (e.target as HTMLInputElement).blur()}
    />
  );
}

function Slider(props: { label: string; value: number; min: number; max: number; step?: number; onChange: (v: number) => void; hint?: string }) {
  return (
    <label>
      <span className="slider-head">
        {props.label} <strong>{Number.isInteger(props.step ?? 1) ? props.value : props.value.toFixed(2)}</strong>
      </span>
      <input type="range" min={props.min} max={props.max} step={props.step ?? 1} value={props.value} onChange={(e) => props.onChange(Number(e.target.value))} />
      {props.hint && <small>{props.hint}</small>}
    </label>
  );
}

// ─── Needs ───────────────────────────────────────────────────────────────────

function Needs({ m, onChange }: { m: MindForm; onChange: (m: MindForm) => void }) {
  const needs = m.needs ?? {};
  const set = (n: string, patch: Partial<Need>) => onChange({ ...m, needs: { ...needs, [n]: { ...needs[n], ...patch } } });
  return (
    <div className="form">
      <p className="muted">
        {t('Un besoin monte ou descend avec le temps (0 à 100). Les buts le regardent pour décider : à 80 de faim, « manger » passe devant le reste.')}
      </p>
      {Object.entries(needs).map(([n, d]) => (
        <div key={n} className="card-edit">
          <div className="row head">
            <NameField value={n} taken={Object.keys(needs)} onRename={(to) => onChange({ ...m, needs: rename(needs, n, to) })} />
            <button className="danger small" onClick={() => onChange({ ...m, needs: Object.fromEntries(Object.entries(needs).filter(([k]) => k !== n)) })}>
              {t('Retirer')}
            </button>
          </div>
          <Slider label={t('Au départ')} value={d.start ?? 0} min={0} max={100} onChange={(v) => set(n, { start: v })} />
          <Slider
            label={t('Par heure de jeu')}
            value={d.per_hour ?? 0}
            min={-20}
            max={20}
            step={0.5}
            onChange={(v) => set(n, { per_hour: v })}
            hint={(d.per_hour ?? 0) >= 0 ? t('Il monte avec le temps (la faim, la fatigue).') : t('Il descend avec le temps (l’envie de compagnie se vide).')}
          />
          <div className="row">
            <label>
              {t('Quand il est haut, le PNJ ressent')}
              <input value={d.high ?? ''} placeholder={t('tu as faim')} onChange={(e) => set(n, { high: e.target.value || undefined })} />
            </label>
            <label>
              {t('Quand il est bas')}
              <input value={d.low ?? ''} placeholder={t('tu te sens seul')} onChange={(e) => set(n, { low: e.target.value || undefined })} />
            </label>
          </div>
        </div>
      ))}
      <button
        onClick={() => {
          let i = 1;
          while (needs[`besoin_${i}`]) i++;
          onChange({ ...m, needs: { ...needs, [`besoin_${i}`]: { start: 20, per_hour: 2 } } });
        }}
      >
        {t('+ Besoin')}
      </button>
    </div>
  );
}

// ─── Character ───────────────────────────────────────────────────────────────

function Traits({ m, onChange }: { m: MindForm; onChange: (m: MindForm) => void }) {
  const traits = m.traits ?? {};
  const set = (n: string, t: TraitDef) => onChange({ ...m, traits: { ...traits, [n]: t } });
  return (
    <div className="form">
      <p className="muted">
        {t('Chaque PNJ tire son caractère dans ces fourchettes, toujours le même pour un même PNJ. Le modèle de langage l’apprend en mots (« bavard et chaleureux »), et les buts peuvent en dépendre.')}
      </p>
      {Object.entries(traits).map(([n, def]) => {
        const r = typeof def === 'number' ? { min: def, max: def } : def;
        return (
          <div key={n} className="card-edit">
            <div className="row head">
              <NameField value={n} taken={Object.keys(traits)} onRename={(to) => onChange({ ...m, traits: rename(traits, n, to) })} />
              <button className="danger small" onClick={() => onChange({ ...m, traits: Object.fromEntries(Object.entries(traits).filter(([k]) => k !== n)) })}>
                {t('Retirer')}
              </button>
            </div>
            <div className="row">
              <Slider label={t('Au moins')} value={r.min ?? 0} min={0} max={1} step={0.05} onChange={(v) => set(n, { ...r, min: v })} />
              <Slider label={t('Au plus')} value={r.max ?? 1} min={0} max={1} step={0.05} onChange={(v) => set(n, { ...r, max: v })} />
            </div>
            <div className="row">
              <label>
                {t('Fort, il est')}
                <input value={r.high ?? ''} placeholder={t('bavard et chaleureux')} onChange={(e) => set(n, { ...r, high: e.target.value || undefined })} />
              </label>
              <label>
                {t('Faible, il est')}
                <input value={r.low ?? ''} placeholder={t('réservé')} onChange={(e) => set(n, { ...r, low: e.target.value || undefined })} />
              </label>
            </div>
          </div>
        );
      })}
      <button
        onClick={() => {
          let i = 1;
          while (traits[`trait_${i}`]) i++;
          onChange({ ...m, traits: { ...traits, [`trait_${i}`]: { min: 0.2, max: 0.8 } } });
        }}
      >
        {t('+ Trait')}
      </button>
    </div>
  );
}

// ─── Goals ───────────────────────────────────────────────────────────────────

function inputChoices(m: MindForm, catalog: MindCatalog | null): { value: string; label: string }[] {
  const out: { value: string; label: string }[] = [];
  for (const n of Object.keys(m.needs ?? {})) out.push({ value: `need.${n}`, label: t('besoin : {n}', { n }) });
  for (const n of Object.keys(m.traits ?? {})) out.push({ value: `trait.${n}`, label: t('caractère : {n}', { n: n }) });
  out.push({ value: 'nearby.npc', label: t('un autre PNJ est près') });
  out.push({ value: 'nearby.player', label: t('un joueur est près') });
  out.push({ value: 'invited', label: t('un PNJ vient lui parler') });
  out.push({ value: 'hour', label: t('l’heure de sa planète') });
  for (const s of ['work', 'meal', 'mandatory', 'off']) out.push({ value: `shift.${s}`, label: t('emploi du temps : {s}', { s: s }) });
  out.push({ value: 'money', label: t('son argent') });
  for (const g of Object.keys(m.goals ?? {})) out.push({ value: `want.${g}`, label: t('il a promis : {g}', { g: g }) });
  void catalog;
  return out;
}

function CurveGraph({ curve, input, mark }: { curve: Curve | undefined; input: string; mark?: number }) {
  const [lo, hi] = range(input);
  const W = 140;
  const H = 54;
  const pts = Array.from({ length: 41 }, (_, i) => {
    const x = lo + ((hi - lo) * i) / 40;
    return `${(i / 40) * W},${H - curveValue(curve, x, input) * (H - 4) - 2}`;
  }).join(' ');
  const mx = mark === undefined ? null : ((Math.min(hi, Math.max(lo, mark)) - lo) / (hi - lo)) * W;
  return (
    <svg className="curve" width={W} height={H} viewBox={`0 0 ${W} ${H}`} role="img" aria-label={t('courbe')}>
      <line x1={0} y1={H - 2} x2={W} y2={H - 2} className="axis" />
      <polyline points={pts} className="line" />
      {mx !== null && <line x1={mx} y1={0} x2={mx} y2={H} className="mark" />}
      <text x={0} y={H - 4} className="tick">
        {lo}
      </text>
      <text x={W} y={H - 4} className="tick" textAnchor="end">
        {hi}
      </text>
    </svg>
  );
}

function CurveEditor({ c, onChange }: { c: Consider; onChange: (c: Consider) => void }) {
  const kind = curveKind(c.curve);
  const curve = c.curve;
  const num = (v: string) => (v === '' ? 0 : Number(v));
  return (
    <div className="curve-edit">
      <select value={kind} onChange={(e) => onChange({ ...c, curve: makeCurve(e.target.value as CurveKind, c.input) })}>
        {CURVES.map(([k, label]) => (
          <option key={k} value={k}>
            {t(label)}
          </option>
        ))}
      </select>
      {typeof curve === 'object' && 'logistic' in curve && (
        <div className="row">
          <label>
            {t('autour de')}
            <input type="number" value={curve.logistic.mid} onChange={(e) => onChange({ ...c, curve: { logistic: { ...curve.logistic, mid: num(e.target.value) } } })} />
          </label>
          <label>
            {t('netteté')}
            <input type="number" step={0.01} value={curve.logistic.steep} onChange={(e) => onChange({ ...c, curve: { logistic: { ...curve.logistic, steep: num(e.target.value) } } })} />
          </label>
        </div>
      )}
      {typeof curve === 'object' && 'threshold' in curve && (
        <label>
          {t('à partir de')}
          <input type="number" value={curve.threshold} onChange={(e) => onChange({ ...c, curve: { threshold: num(e.target.value) } })} />
        </label>
      )}
      {(kind === 'linear' || kind === 'inverse') && (
        <details>
          <summary>{t('Bornes')}</summary>
          <div className="row">
            {(['from', 'to'] as const).map((k) => {
              const span = typeof curve === 'object' && ('linear' in curve || 'inverse' in curve) ? (curve as Record<string, { from: number; to: number }>)[kind] : null;
              const [lo, hi] = range(c.input);
              const val = span ? span[k] : k === 'from' ? lo : hi;
              return (
                <label key={k}>
                  {k === 'from' ? 'de' : 'à'}
                  <input
                    type="number"
                    value={val}
                    onChange={(e) => {
                      const s = { from: span?.from ?? lo, to: span?.to ?? hi, [k]: num(e.target.value) };
                      onChange({ ...c, curve: (kind === 'linear' ? { linear: s } : { inverse: s }) as Curve });
                    }}
                  />
                </label>
              );
            })}
          </div>
        </details>
      )}
    </div>
  );
}

function Goals({ m, onChange, catalog, tasks }: { m: MindForm; onChange: (m: MindForm) => void; catalog: MindCatalog | null; tasks: string[] }) {
  const goals = m.goals ?? {};
  const set = (n: string, patch: Partial<Goal>) => onChange({ ...m, goals: { ...goals, [n]: { ...goals[n], ...patch } } });
  const choices = inputChoices(m, catalog);
  return (
    <div className="form">
      <p className="muted">
        {t('À chaque instant, le PNJ donne une note à chaque but selon ce qui le motive, et suit le meilleur. Le banc d’essai, à droite, montre qui gagne et pourquoi.')}
      </p>
      {Object.entries(goals).map(([n, g]) => (
        <div key={n} className="card-edit">
          <div className="row head">
            <NameField value={n} taken={Object.keys(goals)} onRename={(to) => onChange({ ...m, goals: rename(goals, n, to) })} />
            <button className="danger small" onClick={() => onChange({ ...m, goals: Object.fromEntries(Object.entries(goals).filter(([k]) => k !== n)) })}>
              {t('Retirer')}
            </button>
          </div>
          <label>
            {t('Ce que c’est, en quelques mots')}
            <input value={g.about ?? ''} placeholder={t('aller manger')} onChange={(e) => set(n, { about: e.target.value || undefined })} />
          </label>
          <div className="label">{t('Ce qui le motive')}</div>
          {(g.consider ?? []).map((c, i) => (
            <div key={i} className="consider">
              <div className="consider-main">
                <select value={c.input} onChange={(e) => set(n, { consider: (g.consider ?? []).map((x, j) => (j === i ? { input: e.target.value, curve: x.curve } : x)) })}>
                  {!choices.some((x) => x.value === c.input) && <option value={c.input}>{c.input}</option>}
                  {choices.map((x) => (
                    <option key={x.value} value={x.value}>
                      {t(x.label)}
                    </option>
                  ))}
                </select>
                <CurveEditor c={c} onChange={(nc) => set(n, { consider: (g.consider ?? []).map((x, j) => (j === i ? nc : x)) })} />
              </div>
              <CurveGraph curve={c.curve} input={c.input} />
              <button className="icon" title={t('Retirer')} onClick={() => set(n, { consider: (g.consider ?? []).filter((_, j) => j !== i) })}>
                {t('×')}
              </button>
            </div>
          ))}
          <button className="small" onClick={() => set(n, { consider: [...(g.consider ?? []), { input: choices[0]?.value ?? 'nearby.npc', curve: 'linear' }] })}>
            {t('+ Motivation')}
          </button>
          <div className="row">
            <Slider label={t('Importance')} value={g.weight ?? 1} min={0} max={2} step={0.05} onChange={(v) => set(n, { weight: v })} hint={t('Multiplie sa note : 0,2 pour un passe-temps.')} />
            <label>
              {t('Pour cela, il fait')}
              <select value={g.task} onChange={(e) => set(n, { task: e.target.value })}>
                {!tasks.includes(g.task) && <option value={g.task}>{g.task} {t('(introuvable)')}</option>}
                {tasks.map((t) => (
                  <option key={t} value={t}>
                    {t.replace(/_/g, ' ')}
                  </option>
                ))}
              </select>
            </label>
          </div>
          <label className="check">
            <input type="checkbox" checked={!!g.urgent} onChange={(e) => set(n, { urgent: e.target.checked || undefined })} /> {t('Urgent : interrompt ce qu’il fait dès qu’il passe devant')}
          </label>
          <label className="check">
            <input type="checkbox" checked={!!g.promise} onChange={(e) => set(n, { promise: e.target.checked || undefined })} /> {t('Le modèle de langage peut le lui faire promettre à quelqu’un')}
          </label>
        </div>
      ))}
      <button
        onClick={() => {
          let i = 1;
          while (goals[`but_${i}`]) i++;
          onChange({ ...m, goals: { ...goals, [`but_${i}`]: { about: '', consider: [], task: tasks[0] ?? '' } } });
        }}
      >
        {t('+ But')}
      </button>
    </div>
  );
}

// ─── Tasks ───────────────────────────────────────────────────────────────────

function StepEditor({ s, onChange, tasks, catalog }: { s: Step; onChange: (s: Step) => void; tasks: string[]; catalog: MindCatalog | null }) {
  const kind = stepKind(s);
  const value = typeof s === 'string' ? s : Object.values(s)[0];
  const minutes = (x: unknown) => Math.round(Number(x ?? 0) / 60);
  return (
    <div className="step">
      <select value={kind} onChange={(e) => onChange(makeStep(e.target.value as StepKind, tasks))}>
        {(Object.keys(STEP_LABELS) as StepKind[]).map((k) => (
          <option key={k} value={k}>
            {t(STEP_LABELS[k])}
          </option>
        ))}
      </select>
      {kind === 'named' && (
        <select value={s as string} onChange={(e) => onChange(e.target.value)}>
          {tasks.map((t) => (
            <option key={t} value={t}>
              {t.replace(/_/g, ' ')}
            </option>
          ))}
        </select>
      )}
      {(kind === 'walk_to' || kind === 'meet') && <input value={String(value)} onChange={(e) => onChange({ [kind]: e.target.value })} />}
      {(kind === 'wait' || kind === 'chat') && (
        <input type="number" min={0} value={minutes(value)} onChange={(e) => onChange({ [kind]: Number(e.target.value) * 60 })} />
      )}
      {kind === 'stroll' && <input type="number" min={1} value={Number(value)} onChange={(e) => onChange({ stroll: Number(e.target.value) })} />}
      {kind === 'action' && (
        <select value={String(value)} onChange={(e) => onChange({ action: e.target.value })}>
          {(catalog?.actions ?? [String(value)]).map((a) => (
            <option key={a} value={a}>
              {a}
            </option>
          ))}
        </select>
      )}
      {kind === 'routine' && (
        <>
          <input
            value={((value as { actions?: string[] }).actions ?? []).join(', ')}
            placeholder={t('actions, séparées par des virgules')}
            onChange={(e) => onChange({ routine: { ...(value as object), actions: e.target.value.split(',').map((x) => x.trim()).filter(Boolean) } })}
          />
          <input
            type="number"
            min={1}
            value={minutes((value as { seconds?: number }).seconds)}
            onChange={(e) => onChange({ routine: { ...(value as object), seconds: Number(e.target.value) * 60 } })}
          />
        </>
      )}
      {kind === 'achieve' && (
        <input
          value={(value as string[]).join(', ')}
          placeholder={t('at.cantine, has.repas')}
          onChange={(e) => onChange({ achieve: e.target.value.split(',').map((x) => x.trim()).filter(Boolean) })}
        />
      )}
    </div>
  );
}

function Tasks({ m, onChange, catalog }: { m: MindForm; onChange: (m: MindForm) => void; catalog: MindCatalog | null }) {
  const tasks = m.tasks ?? {};
  const names = Object.keys(tasks);
  const setMethods = (n: string, methods: Method[]) => onChange({ ...m, tasks: { ...tasks, [n]: methods } });
  return (
    <div className="form">
      <p className="muted">
        {t('Une tâche dit comment atteindre un but, étape par étape. Elle peut avoir plusieurs façons de se faire : la première dont les conditions tiennent est suivie. Les trajets oubliés sont ajoutés tout seuls : « manger » à la cantine y fait d’abord marcher le PNJ.')}
      </p>
      {Object.entries(tasks).map(([n, methods]) => (
        <div key={n} className="card-edit">
          <div className="row head">
            <NameField value={n} taken={names} onRename={(to) => onChange({ ...m, tasks: rename(tasks, n, to), goals: Object.fromEntries(Object.entries(m.goals).map(([k, g]) => [k, g.task === n ? { ...g, task: to } : g])) })} />
            <button className="danger small" onClick={() => onChange({ ...m, tasks: Object.fromEntries(Object.entries(tasks).filter(([k]) => k !== n)) })}>
              {t('Retirer')}
            </button>
          </div>
          {methods.map((meth, i) => (
            <div key={i} className="method">
              <div className="label">
                {methods.length > 1 ? t('Façon n° {v1}', { v1: i + 1 }) : t('Étapes')}
                {methods.length > 1 && (
                  <button className="icon" title={t('Retirer cette façon')} onClick={() => setMethods(n, methods.filter((_, j) => j !== i))}>
                    {t('×')}
                  </button>
                )}
              </div>
              {(methods.length > 1 || (meth.when ?? []).length > 0) && (
                <label>
                  {t('Si')}
                  <input
                    value={(meth.when ?? []).join(', ')}
                    placeholder={t('at.cantine, need.faim > 50')}
                    onChange={(e) => setMethods(n, methods.map((x, j) => (j === i ? { ...x, when: e.target.value.split(',').map((w) => w.trim()).filter(Boolean) } : x)))}
                  />
                </label>
              )}
              {meth.do.map((s, k) => (
                <div key={k} className="step-row">
                  <span className="muted">{k + 1}.</span>
                  <StepEditor
                    s={s}
                    tasks={names.filter((t) => t !== n)}
                    catalog={catalog}
                    onChange={(ns) => setMethods(n, methods.map((x, j) => (j === i ? { ...x, do: x.do.map((y, q) => (q === k ? ns : y)) } : x)))}
                  />
                  <button className="icon" title={t('Retirer')} onClick={() => setMethods(n, methods.map((x, j) => (j === i ? { ...x, do: x.do.filter((_, q) => q !== k) } : x)))}>
                    {t('×')}
                  </button>
                </div>
              ))}
              <button className="small" onClick={() => setMethods(n, methods.map((x, j) => (j === i ? { ...x, do: [...x.do, { wait: 600 }] } : x)))}>
                {t('+ Étape')}
              </button>
            </div>
          ))}
          <button className="small" onClick={() => setMethods(n, [...methods, { when: [], do: [{ wait: 600 }] }])}>
            {t('+ Une autre façon de faire')}
          </button>
        </div>
      ))}
      <button
        onClick={() => {
          let i = 1;
          while (tasks[`tache_${i}`]) i++;
          onChange({ ...m, tasks: { ...tasks, [`tache_${i}`]: [{ do: [{ wait: 600 }] }] } });
        }}
      >
        {t('+ Tâche')}
      </button>
    </div>
  );
}

// ─── Rules ───────────────────────────────────────────────────────────────────

const list = (s: string) =>
  s
    .split(',')
    .map((w) => w.trim())
    .filter(Boolean);

function Rules({ m, onChange }: { m: MindForm; onChange: (m: MindForm) => void }) {
  const rules = m.rules ?? {};
  const set = (n: string, patch: Partial<RuleDef>) => onChange({ ...m, rules: { ...rules, [n]: { ...rules[n], ...patch } } });
  const setEffect = (n: string, i: number, e: RuleEffect) => set(n, { then: rules[n].then.map((x, j) => (j === i ? e : x)) });
  return (
    <div className="form">
      <p className="muted">
        {t('Une règle ajoute un réflexe :')} <strong>{t('quand')}</strong> {t('quelque chose arrive,')} <strong>{t('si')}</strong> {t('la situation s’y prête,')}{' '}
        <strong>{t('alors')}</strong> {t('le PNJ dit quelque chose, ouvre un dialogue, a envie d’un de ses buts ou retient un fait. Une envie ne le commande pas : son esprit la pèse avec sa faim, sa fatigue, son travail.')}
      </p>
      {Object.entries(rules).map(([n, r]) => {
        const tk = triggerKind(r.on);
        return (
          <div key={n} className="card-edit rule">
            <div className="row head">
              <NameField value={n} taken={Object.keys(rules)} onRename={(to) => onChange({ ...m, rules: rename(rules, n, to) })} />
              <button className="danger small" onClick={() => onChange({ ...m, rules: Object.fromEntries(Object.entries(rules).filter(([k]) => k !== n)) })}>
                {t('Retirer')}
              </button>
            </div>
            <input value={r.about ?? ''} placeholder={t('ce que fait cette règle, en quelques mots')} onChange={(e) => set(n, { about: e.target.value || undefined })} />
            <div className="chain">
              <div className="node when-node">
                <div className="node-title">{t('Quand')}</div>
                <select value={tk} onChange={(e) => set(n, { on: makeTrigger(e.target.value as TriggerKind) })}>
                  {TRIGGERS.map(([k, label]) => (
                    <option key={k} value={k}>
                      {t(label)}
                    </option>
                  ))}
                </select>
                {'hears' in r.on && (
                  <input value={r.on.hears.join(', ')} placeholder={t('du travail, une mission')} onChange={(e) => set(n, { on: { hears: list(e.target.value) } })} />
                )}
                {'becomes' in r.on && (
                  <input value={r.on.becomes} placeholder={t('need.faim > 80')} onChange={(e) => set(n, { on: { becomes: e.target.value } })} />
                )}
              </div>
              <div className="arrow">→</div>
              <div className="node if-node">
                <div className="node-title">{t('Si')}</div>
                <input value={(r.when ?? []).join(', ')} placeholder={t('toujours (ou : !shift.work, need.faim < 50)')} onChange={(e) => set(n, { when: list(e.target.value) })} />
                <small className="muted">{t('Conditions sur sa situation, séparées par des virgules.')}</small>
              </div>
              <div className="arrow">→</div>
              <div className="node then-node">
                <div className="node-title">{t('Alors')}</div>
                {r.then.map((e, i) => (
                  <EffectEditor
                    key={i}
                    e={e}
                    m={m}
                    onChange={(x) => setEffect(n, i, x)}
                    onRemove={() => set(n, { then: r.then.filter((_, j) => j !== i) })}
                  />
                ))}
                <select
                  value=""
                  onChange={(e) => e.target.value && set(n, { then: [...r.then, makeEffect(e.target.value as EffectKind, m)] })}
                >
                  <option value="">{t('+ ajouter un effet…')}</option>
                  {EFFECTS.map(([k, label]) => (
                    <option key={k} value={k}>
                      {t(label)}
                    </option>
                  ))}
                </select>
              </div>
            </div>
            <Slider
              label={t('Pas plus d’une fois toutes les (minutes)')}
              value={Math.round((r.cooldown ?? 60) / 60)}
              min={0}
              max={240}
              onChange={(v) => set(n, { cooldown: v * 60 })}
              hint={tk === 'meets_player' || tk === 'hears' ? t('Compté pour chaque joueur.') : undefined}
            />
          </div>
        );
      })}
      <button
        onClick={() => {
          let i = 1;
          while (rules[`regle_${i}`]) i++;
          onChange({ ...m, rules: { ...rules, [`regle_${i}`]: { about: '', on: { meets: 'player' }, then: [{ say: t('Bonjour !') }], cooldown: 300 } } });
        }}
      >
        {t('+ Règle')}
      </button>
    </div>
  );
}

function EffectEditor({ e, m, onChange, onRemove }: { e: RuleEffect; m: MindForm; onChange: (e: RuleEffect) => void; onRemove: () => void }) {
  const k = effectKind(e);
  return (
    <div className="effect">
      <span className="effect-kind">{t(EFFECTS.find(([x]) => x === k)?.[1] ?? '')}</span>
      {'say' in e && <input value={e.say} placeholder={t('Bienvenue au village !')} onChange={(x) => onChange({ say: x.target.value })} />}
      {'dialogue' in e && (
        <select value={e.dialogue} onChange={(x) => onChange({ dialogue: x.target.value })}>
          {(m.dialogues ?? []).length === 0 && <option value="">{t('cochez d’abord un dialogue (onglet Dialogues)')}</option>}
          {(m.dialogues ?? []).map((d) => (
            <option key={d} value={d}>
              {d}
            </option>
          ))}
        </select>
      )}
      {'want' in e && (
        <>
          <select value={e.want.goal} onChange={(x) => onChange({ want: { ...e.want, goal: x.target.value } })}>
            {Object.entries(m.goals).map(([g, def]) => (
              <option key={g} value={g}>
                {def.about || g}
              </option>
            ))}
          </select>
          <input
            type="number"
            min={0}
            max={100}
            title={t('force de l’envie (%)')}
            value={Math.round((e.want.strength ?? 0.6) * 100)}
            onChange={(x) => onChange({ want: { ...e.want, strength: Number(x.target.value) / 100 } })}
          />
          <span className="muted small">%</span>
        </>
      )}
      {'set' in e && (
        <input
          value={Object.keys(e.set).join(', ')}
          placeholder="has.a_vu_le_joueur"
          onChange={(x) => onChange({ set: Object.fromEntries(list(x.target.value).map((f) => [f.startsWith('has.') ? f : `has.${f}`, true])) })}
        />
      )}
      <button className="icon" title={t('Retirer')} onClick={onRemove}>
        {t('×')}
      </button>
    </div>
  );
}

// ─── Dialogues and the rest ──────────────────────────────────────────────────

function Dialogues({ m, onChange, catalog }: { m: MindForm; onChange: (m: MindForm) => void; catalog: MindCatalog | null }) {
  const has = new Set(m.dialogues ?? []);
  return (
    <div className="form">
      <p className="muted">{t('Les dialogues que savent mener les PNJ qui ont cet esprit.')}</p>
      {(catalog?.dialogues ?? []).map((d) => (
        <label key={d} className="check">
          <input
            type="checkbox"
            checked={has.has(d)}
            onChange={(e) => onChange({ ...m, dialogues: e.target.checked ? [...has, d] : [...has].filter((x) => x !== d) })}
          />{' '}
          {d}
        </label>
      ))}
      {catalog && catalog.dialogues.length === 0 && <p className="muted">{t('Aucun dialogue pour l’instant.')}</p>}
    </div>
  );
}

function Advanced({ m, onChange }: { m: MindForm; onChange: (m: MindForm) => void }) {
  const [text, setText] = useState(JSON.stringify(m.operators ?? {}, null, 2));
  const [bad, setBad] = useState(false);
  return (
    <div className="form">
      <p className="muted">
        {t('Les opérations sont des étapes que le planificateur peut enchaîner tout seul pour remplir une condition (« obtenir ») : ce qu’il faut avant, ce que ça change, ce que ça coûte. Réservé aux auteurs avertis.')}
      </p>
      <textarea
        rows={16}
        className={bad ? 'bad' : ''}
        value={text}
        onChange={(e) => {
          setText(e.target.value);
          try {
            onChange({ ...m, operators: JSON.parse(e.target.value) });
            setBad(false);
          } catch {
            setBad(true);
          }
        }}
      />
      {bad && <div className="issue">{t('Ce texte n’est pas encore du JSON valide.')}</div>}
    </div>
  );
}

// ─── The bench ───────────────────────────────────────────────────────────────

function BenchPanel({ m, broken }: { m: MindForm; broken: boolean }) {
  const [set, setSet] = useState<Record<string, number>>({});
  const [bench, setBench] = useState<Bench | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const [event, setEvent] = useState<{ kind: '' | 'player' | 'npc' | 'hears'; text: string }>({ kind: '', text: 'bonjour' });
  const timer = useRef<number | undefined>(undefined);

  useEffect(() => {
    if (broken) return;
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(async () => {
      try {
        const ev =
          event.kind === 'hears' ? { hears: event.text } : event.kind === 'player' || event.kind === 'npc' ? { meets: event.kind } : undefined;
        setBench(await api.tryMind(m, set, ev));
        setError(null);
      } catch (e) {
        setError(explain(e));
      }
    }, 250);
    return () => window.clearTimeout(timer.current);
  }, [m, set, broken, event]);

  const value = (k: string, fallback: number) => set[k] ?? bench?.inputs[k] ?? fallback;
  const put = (k: string, v: number) => setSet({ ...set, [k]: v });
  const best = bench?.goals[0]?.score ?? 0;

  return (
    <div className="form">
      <h2>{t('Banc d’essai')}</h2>
      <p className="muted small">{t('Réglez une situation : le PNJ choisit comme en jeu.')}</p>
      {Object.keys(m.needs ?? {}).map((n) => (
        <Slider key={n} label={n} value={value(`need.${n}`, 0)} min={0} max={100} onChange={(v) => put(`need.${n}`, v)} />
      ))}
      {Object.keys(m.traits ?? {}).map((n) => (
        <Slider key={n} label={n} value={value(`trait.${n}`, 0.5)} min={0} max={1} step={0.05} onChange={(v) => put(`trait.${n}`, v)} />
      ))}
      <label className="check">
        <input type="checkbox" checked={value('nearby.npc', 0) > 0} onChange={(e) => put('nearby.npc', e.target.checked ? 1 : 0)} /> {t('un autre PNJ près de lui')}
      </label>
      <label className="check">
        <input type="checkbox" checked={value('nearby.player', 0) > 0} onChange={(e) => put('nearby.player', e.target.checked ? 1 : 0)} /> {t('un joueur près de lui')}
      </label>
      <label className="check">
        <input type="checkbox" checked={value('invited', 0) > 0} onChange={(e) => put('invited', e.target.checked ? 1 : 0)} /> {t('un PNJ vient lui parler')}
      </label>
      <Slider label={t('heure')} value={value('hour', 12)} min={0} max={25} step={0.5} onChange={(v) => put('hour', v)} />
      {Object.keys(m.rules ?? {}).length > 0 && (
        <label>
          {t('Il se passe')}
          <select value={event.kind} onChange={(e) => setEvent({ ...event, kind: e.target.value as typeof event.kind })}>
            <option value="">{t('rien de particulier')}</option>
            <option value="player">{t('un joueur arrive')}</option>
            <option value="npc">{t('un autre PNJ arrive')}</option>
            <option value="hears">{t('un joueur dit…')}</option>
          </select>
          {event.kind === 'hears' && <input value={event.text} onChange={(e) => setEvent({ ...event, text: e.target.value })} />}
        </label>
      )}
      {Object.keys(set).length > 0 && (
        <button className="small" onClick={() => setSet({})}>
          {t('Remettre la situation de départ')}
        </button>
      )}
      {broken && <div className="issue">{t('Corrigez les erreurs de l’esprit pour l’essayer.')}</div>}
      {error && <div className="issue">{error}</div>}
      {bench && !broken && (
        <>
          {bench.rules.length > 0 && (
            <div className="fired">
              {bench.rules.map((r) => (
                <div key={r.rule}>
                  {t('Règle « {rule} » : il {effects}', { rule: r.about || r.rule, effects: r.effects.join(', ') })}
                </div>
              ))}
            </div>
          )}
          <h2>{bench.winner ? t('Il choisit : {v1}', { v1: goalLabel(bench.winner) }) : t('Il n’a envie de rien')}</h2>
          <div className="scores">
            {bench.goals.map((g) => (
              <div key={g.goal} className={`score ${g.goal === bench.winner ? 'win' : ''}`} onClick={() => setOpen(open === g.goal ? null : g.goal)}>
                <div className="score-head">
                  <span>{g.about || g.goal}</span>
                  <span>{g.score.toFixed(2)}</span>
                </div>
                <div className="bar">
                  <div style={{ width: `${best > 0 ? (g.score / best) * 100 : 0}%` }} />
                </div>
                {open === g.goal && (
                  <div className="why small">
                    {g.considered.length === 0 && <div>{t('Rien ne le motive : il vaut son importance ({weight}).', { weight: g.weight })}</div>}
                    {g.considered.map((c) => (
                      <div key={c.input}>
                        {c.input} = {Number.isInteger(c.value) ? c.value : c.value.toFixed(2)} → {c.score.toFixed(2)}
                      </div>
                    ))}
                    {g.weight !== 1 && <div>{t('× importance')} {g.weight}</div>}
                    {g.urgent && <div>{t('urgent')}</div>}
                  </div>
                )}
              </div>
            ))}
          </div>
          {bench.winner && (
            <>
              <h2>{t('Son plan')}</h2>
              {bench.plan ? (
                <ol className="plan">
                  {bench.plan.map((s, i) => (
                    <li key={i}>{s.text}</li>
                  ))}
                </ol>
              ) : (
                <div className="issue">{t('Aucune façon de faire ne marche dans cette situation : il laissera ce but de côté.')}</div>
              )}
            </>
          )}
        </>
      )}
    </div>
  );
}
