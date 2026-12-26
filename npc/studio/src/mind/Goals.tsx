// The goals of a mind: what it weighs (curves) to want each.
import { label } from '../labels';
import { type MindCatalog } from '../api';
import { t, tx, type Key } from '../i18n';
import { useMode } from '../mode';
import { NameField, Slider, rename } from './fields';
import {
  curveKind,
  curveValue,
  makeCurve,
  range,
  type Consider,
  type Curve,
  type CurveKind,
  type Goal,
  type MindForm,
} from './model';

export const CURVES: [CurveKind, Key][] = [
  ['bool', tx('mind.soonThereSome')],
  ['not', tx('mind.onlyWhenThereNone')],
  ['linear', tx('mind.moreThereMoreCounts')],
  ['inverse', tx('mind.lessThereMoreCounts')],
  ['logistic', tx('mind.switchesAroundValue')],
  ['threshold', tx('mind.value')],
];


// ─── Goals ───────────────────────────────────────────────────────────────────

export function inputChoices(m: MindForm, catalog: MindCatalog | null): { value: string; label: string }[] {
  const out: { value: string; label: string }[] = [];
  for (const n of Object.keys(m.needs ?? {})) out.push({ value: `need.${n}`, label: t('mind.inputNeed', { n: label('need', n) }) });
  for (const n of Object.keys(m.traits ?? {})) out.push({ value: `trait.${n}`, label: t('mind.inputTrait', { n: label('trait', n) }) });
  out.push({ value: 'nearby.npc', label: t('mind.anotherNpcNear') });
  out.push({ value: 'nearby.player', label: t('mind.playerNear') });
  out.push({ value: 'alarm.on', label: t('mind.alarmOn') });
  out.push({ value: 'alarm.warning', label: t('mind.alarmWarning') });
  out.push({ value: 'alarm.during', label: t('mind.alarmDuring') });
  out.push({ value: 'invited', label: t('mind.npcComesTalk') });
  out.push({ value: 'hour', label: t('mind.planetHour') });
  for (const s of ['work', 'off']) out.push({ value: `shift.${s}`, label: t('mind.timetable', { s: label('activity', s) }) });
  out.push({ value: 'money', label: label('input', 'money') });
  for (const g of Object.keys(m.goals ?? {})) out.push({ value: `want.${g}`, label: t('mind.promised', { g: label('goal', g) }) });
  void catalog;
  return out;
}

/** The curve in words: how much it counts at the low end, the middle and the high end. */
export function curveSentence(curve: Curve | undefined, input: string): string {
  const [lo, hi] = range(input);
  const word = (y: number) => (y < 0.15 ? t('mind.countsNot') : y < 0.45 ? t('mind.countsLittle') : y < 0.8 ? t('mind.countsHalf') : t('mind.countsMuch'));
  const at = (x: number) => `${t('mind.atValue', { x: Math.round(x) })} : ${word(curveValue(curve, x, input))}`;
  return [at(lo), at((lo + hi) / 2), at(hi)].join(' · ');
}

export function CurveGraph({ curve, input, mark }: { curve: Curve | undefined; input: string; mark?: number }) {
  const [lo, hi] = range(input);
  const W = 140;
  const H = 54;
  const pts = Array.from({ length: 41 }, (_, i) => {
    const x = lo + ((hi - lo) * i) / 40;
    return `${(i / 40) * W},${H - curveValue(curve, x, input) * (H - 4) - 2}`;
  }).join(' ');
  const mx = mark === undefined ? null : ((Math.min(hi, Math.max(lo, mark)) - lo) / (hi - lo)) * W;
  return (
    <svg className="curve" width={W} height={H} viewBox={`0 0 ${W} ${H}`} role="img" aria-label={t('mind.curve')}>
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

export function CurveEditor({ c, onChange }: { c: Consider; onChange: (c: Consider) => void }) {
  const advanced = useMode() === 'advanced';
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
        <div className="row" title={t('mind.fineHint')}>
          <label>
            {t('mind.around')}
            <input type="number" value={curve.logistic.mid} onChange={(e) => onChange({ ...c, curve: { logistic: { ...curve.logistic, mid: num(e.target.value) } } })} />
          </label>
          {advanced && (
          <label>
            {t('mind.sharpness')}
            <input type="number" step={0.01} value={curve.logistic.steep} onChange={(e) => onChange({ ...c, curve: { logistic: { ...curve.logistic, steep: num(e.target.value) } } })} />
          </label>
          )}
        </div>
      )}
      {typeof curve === 'object' && 'threshold' in curve && (
        <label>
          {t('mind.text')}
          <input type="number" value={curve.threshold} onChange={(e) => onChange({ ...c, curve: { threshold: num(e.target.value) } })} />
        </label>
      )}
      {advanced && (kind === 'linear' || kind === 'inverse') && (
        <details>
          <summary>{t('mind.bounds')}</summary>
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

export function Goals({ m, onChange, catalog, tasks }: { m: MindForm; onChange: (m: MindForm) => void; catalog: MindCatalog | null; tasks: string[] }) {
  const goals = m.goals ?? {};
  const set = (n: string, patch: Partial<Goal>) => onChange({ ...m, goals: { ...goals, [n]: { ...goals[n], ...patch } } });
  const choices = inputChoices(m, catalog);
  return (
    <div className="form">
      <p className="muted">
        {t('mind.everyMomentNpcScores')}
      </p>
      {Object.entries(goals).map(([n, g]) => (
        <div key={n} className="card-edit">
          <div className="row head">
            <NameField value={n} taken={Object.keys(goals)} onRename={(to) => onChange({ ...m, goals: rename(goals, n, to) })} />
            <button className="danger small" onClick={() => onChange({ ...m, goals: Object.fromEntries(Object.entries(goals).filter(([k]) => k !== n)) })}>
              {t('common.remove')}
            </button>
          </div>
          <label>
            {t('mind.whatFewWords')}
            <input value={g.about ?? ''} placeholder={t('common.wander')} onChange={(e) => set(n, { about: e.target.value || undefined })} />
          </label>
          <div className="label">{t('mind.whatDrives')}</div>
          {(g.consider ?? []).map((c, i) => (
            <div key={i} className="consider">
              <div className="consider-main">
                <select value={c.input} onChange={(e) => set(n, { consider: (g.consider ?? []).map((x, j) => (j === i ? { input: e.target.value, curve: x.curve } : x)) })}>
                  {!choices.some((x) => x.value === c.input) && <option value={c.input}>{c.input}</option>}
                  {choices.map((x) => (
                    <option key={x.value} value={x.value}>
                      {x.label}
                    </option>
                  ))}
                </select>
                <CurveEditor c={c} onChange={(nc) => set(n, { consider: (g.consider ?? []).map((x, j) => (j === i ? nc : x)) })} />
              </div>
              <div className="curve-box">
                <CurveGraph curve={c.curve} input={c.input} />
                <small className="muted">{curveSentence(c.curve, c.input)}</small>
              </div>
              <button className="icon" title={t('common.remove')} onClick={() => set(n, { consider: (g.consider ?? []).filter((_, j) => j !== i) })}>
                {t('common.text')}
              </button>
            </div>
          ))}
          <button className="small" onClick={() => set(n, { consider: [...(g.consider ?? []), { input: choices[0]?.value ?? 'nearby.npc', curve: 'linear' }] })}>
            {t('mind.motivation')}
          </button>
          <div className="row">
            <Slider label={t('mind.importance')} value={g.weight ?? 1} min={0} max={2} step={0.05} onChange={(v) => set(n, { weight: v })} hint={t('mind.weightHint')} />
            <label>
              {t('mind.does')}
              <select value={g.task} onChange={(e) => set(n, { task: e.target.value })}>
                {!tasks.includes(g.task) && <option value={g.task}>{g.task} {t('mind.notFound')}</option>}
                {tasks.map((t) => (
                  <option key={t} value={t}>
                    {t.replace(/_/g, ' ')}
                  </option>
                ))}
              </select>
            </label>
          </div>
          <label className="check">
            <input type="checkbox" checked={!!g.urgent} onChange={(e) => set(n, { urgent: e.target.checked || undefined })} /> {t('mind.urgentInterruptsWhatDoing')}
          </label>
          <label className="check">
            <input type="checkbox" checked={!!g.promise} onChange={(e) => set(n, { promise: e.target.checked || undefined })} /> {t('mind.languageModelCanMake')}
          </label>
        </div>
      ))}
      <button
        onClick={() => {
          let i = 1;
          while (goals[`goal_${i}`]) i++;
          onChange({ ...m, goals: { ...goals, [`goal_${i}`]: { about: '', consider: [], task: tasks[0] ?? '' } } });
        }}
      >
        {t('mind.goal')}
      </button>
    </div>
  );
}
