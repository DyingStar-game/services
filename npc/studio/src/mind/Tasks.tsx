// The tasks of a mind: how it reaches a goal, step by step.
import { label } from '../labels';
import { type MindCatalog } from '../api';
import { t } from '../i18n';
import { Conditions } from '../ui/Conditions';
import { NameField, rename } from './fields';
import { STEP_LABELS, makeStep, stepKind, type Method, type MindForm, type Step, type StepKind } from './model';

// ─── Tasks ───────────────────────────────────────────────────────────────────

export function StepEditor({ s, onChange, tasks, catalog }: { s: Step; onChange: (s: Step) => void; tasks: string[]; catalog: MindCatalog | null }) {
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
              {label('goal', t)}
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
              {label('action', a)}
            </option>
          ))}
        </select>
      )}
      {kind === 'routine' && (
        <>
          <input
            value={((value as { actions?: string[] }).actions ?? []).join(', ')}
            placeholder={t('mind.actionsSeparatedCommas')}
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
          placeholder={t('mind.atDepotNearby')}
          onChange={(e) => onChange({ achieve: e.target.value.split(',').map((x) => x.trim()).filter(Boolean) })}
        />
      )}
    </div>
  );
}

export function Tasks({ m, onChange, catalog }: { m: MindForm; onChange: (m: MindForm) => void; catalog: MindCatalog | null }) {
  const tasks = m.tasks ?? {};
  const names = Object.keys(tasks);
  const setMethods = (n: string, methods: Method[]) => onChange({ ...m, tasks: { ...tasks, [n]: methods } });
  return (
    <div className="form">
      <p className="muted">
        {t('mind.taskSaysHowReach')}
      </p>
      {Object.entries(tasks).map(([n, methods]) => (
        <div key={n} className="card-edit">
          <div className="row head">
            <NameField value={n} taken={names} onRename={(to) => onChange({ ...m, tasks: rename(tasks, n, to), goals: Object.fromEntries(Object.entries(m.goals).map(([k, g]) => [k, g.task === n ? { ...g, task: to } : g])) })} />
            <button className="danger small" onClick={() => onChange({ ...m, tasks: Object.fromEntries(Object.entries(tasks).filter(([k]) => k !== n)) })}>
              {t('common.remove')}
            </button>
          </div>
          {methods.map((meth, i) => (
            <div key={i} className="method">
              <div className="label">
                {methods.length > 1 ? t('mind.wayNo', { v1: i + 1 }) : t('mind.steps')}
                {methods.length > 1 && (
                  <button className="icon" title={t('mind.removeWay')} onClick={() => setMethods(n, methods.filter((_, j) => j !== i))}>
                    {t('common.text')}
                  </button>
                )}
              </div>
              {(methods.length > 1 || (meth.when ?? []).length > 0) && (
                <div className="field">
                  <span className="label">{t('mind.if')}</span>
                  <Conditions
                    value={meth.when ?? []}
                    needs={Object.keys(m.needs ?? {})}
                    places={catalog?.inputs.find((i) => i.prefix === 'at')?.names ?? []}
                    example={t('mind.conditionExample')}
                    onChange={(when) => setMethods(n, methods.map((x, j) => (j === i ? { ...x, when } : x)))}
                  />
                </div>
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
                  <button className="icon" title={t('common.remove')} onClick={() => setMethods(n, methods.map((x, j) => (j === i ? { ...x, do: x.do.filter((_, q) => q !== k) } : x)))}>
                    {t('common.text')}
                  </button>
                </div>
              ))}
              <button className="small" onClick={() => setMethods(n, methods.map((x, j) => (j === i ? { ...x, do: [...x.do, { wait: 600 }] } : x)))}>
                {t('mind.step')}
              </button>
            </div>
          ))}
          <button className="small" onClick={() => setMethods(n, [...methods, { when: [], do: [{ wait: 600 }] }])}>
            {t('mind.anotherWayDoing')}
          </button>
        </div>
      ))}
      <button
        onClick={() => {
          let i = 1;
          while (tasks[`task_${i}`]) i++;
          onChange({ ...m, tasks: { ...tasks, [`task_${i}`]: [{ do: [{ wait: 600 }] }] } });
        }}
      >
        {t('mind.task')}
      </button>
    </div>
  );
}
