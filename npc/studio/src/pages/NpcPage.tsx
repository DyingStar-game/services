import { useCallback, useEffect, useRef, useState } from 'react';
import { api, type LogLevel, type LogLine, type NewTask, type Task, type TaskKinds } from '../api';
import { explain, goal, role, status as statusLabel, label, postLabel } from '../labels';
import { fallbackReason, parseWhy, whySentences } from '../why';
import { t, tx, type Key } from '../i18n';
import { feelingOf, useDefinitionCatalog } from '../lib/catalog';
import { href, navigate } from '../router';
import { useDialogs } from '../ui/dialogs';
import { Notice, type Message } from '../ui/Notice';
import { Tabs } from '../ui/Tabs';
import { moderationLink } from '../admin';

type Tab = 'logs' | 'tasks' | 'relations' | 'measures';
type Detail = Awaited<ReturnType<typeof api.npc>>;

/** One NPC (`#/npcs/<id>`): what it does now, what it logs, the tasks given by hand. */
export default function NpcPage({ id }: { id: string }) {
  const [npc, setNpc] = useState<Detail | null>(null);
  const [missing, setMissing] = useState<string | null>(null);
  const [tab, setTab] = useState<Tab>('logs');
  const [message, setMessage] = useState<Message>(null);

  const load = useCallback(
    () =>
      api.npc(id).then(
        (n) => (setNpc(n), setMissing(null)),
        (e) => setMissing(explain(e)),
      ),
    [id],
  );
  useEffect(() => {
    void load();
    const every = setInterval(load, 5000);
    return () => clearInterval(every);
  }, [load]);

  const toggle = async () => {
    if (!npc) return;
    try {
      await (npc.paused ? api.resume(id) : api.pause(id));
      setMessage({ text: npc.paused ? t('hub.resumes', { name: npc.name }) : t('hub.namePaused', { name: npc.name }) });
      await load();
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };

  if (!npc)
    return (
      <section>
        <a href="#/npcs">{t('npc.back')}</a>
        <p className="muted" role={missing ? 'alert' : 'status'}>
          {missing ?? t('common.loading')}
        </p>
      </section>
    );

  return (
    <section className="npc-page" aria-labelledby="npc-title">
      <header className="bar">
        <button type="button" onClick={() => navigate({ page: 'npcs' })}>
          {t('npc.back')}
        </button>
        <h1 id="npc-title">{npc.name}</h1>
        {npc.role && <span className="tag">{role(npc.role.role)}</span>}
        {npc.post && <span className="tag mine">{postLabel(npc.post)}</span>}
        {npc.citizen && <span className="tag">{t('npc.citizen')}</span>}
        {npc.definition && (
          <a className="tag link-tag" href={href({ page: 'characters', name: npc.definition })} title={t('hub.openCharacter')}>
            {npc.definitionName ?? npc.definition}
          </a>
        )}
        {npc.paused && <span className="tag warn">{t('hub.paused')}</span>}
        <div className="grow" />
        {moderationLink(id) && (
          <a className="link-tag" href={moderationLink(id) ?? undefined} target="_blank" rel="noopener" title={t('common.newTab')}>
            {t('npc.moderateInPanel')} ↗
          </a>
        )}
        <button type="button" onClick={() => void toggle()}>
          {npc.paused ? t('hub.resume') : t('hub.pause')}
        </button>
      </header>
      <Notice message={message} onClose={() => setMessage(null)} />
      <dl className="facts">
        <dt>{t('npc.now')}</dt>
        <dd>{npc.playing ? statusLabel(npc.status) : npc.paused ? t('hub.pausedNow') : t('hub.outGame')}</dd>
        <dt>{t('npc.wants')}</dt>
        <dd>{goal(npc.goal) ?? '—'}</dd>
        <dt>{t('npc.doing')}</dt>
        <dd>{npc.doing ?? '—'}</dd>
      </dl>
      <Tabs<Tab>
        label={t('npc.sections')}
        tabs={[
          ['logs', t('npc.logs')],
          ['tasks', t('npc.tasks')],
          ['relations', t('npc.relations')],
          ['measures', t('npc.measures')],
        ]}
        value={tab}
        onChange={setTab}
      >
        {tab === 'logs' ? (
          <Logs id={id} />
        ) : tab === 'tasks' ? (
          <Tasks id={id} onMessage={setMessage} />
        ) : tab === 'relations' ? (
          <>
            <Relations npc={npc} />
            <Promises npc={npc} />
          </>
        ) : (
          <Measures id={id} />
        )}
      </Tabs>
    </section>
  );
}

/** What its conversations show (counts only, kept 90 days), by prompt version and model. */
export function Measures({ id }: { id: string }) {
  const [m, setM] = useState<Awaited<ReturnType<typeof api.measures>> | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    api.measures(id).then(setM, (e) => setError(explain(e)));
  }, [id]);
  if (error)
    return (
      <p className="notice bad" role="alert">
        {error}
      </p>
    );
  if (!m) return <p className="muted">{t('common.loading')}</p>;
  if (m.turns === 0) return <p className="muted">{t('npc.noMeasures', { days: m.days })}</p>;
  return (
    <div className="measures">
      <p className="muted small">{t('npc.measuresHelp', { days: m.days })}</p>
      <dl className="facts">
        <dt>{t('npc.mConversations')}</dt>
        <dd>{m.conversations}</dd>
        <dt>{t('npc.mPlayers')}</dt>
        <dd>
          {m.players} ({t('npc.mReturning', { n: m.returning })})
        </dd>
        <dt>{t('npc.mTurns')}</dt>
        <dd>
          {m.turns} ({t('npc.mFallbacks', { n: m.fallbacks })})
        </dd>
        <dt>{t('npc.mAverage')}</dt>
        <dd>{m.averageSeconds} s</dd>
      </dl>
      <table>
        <thead>
          <tr>
            <th>{t('npc.mVersion')}</th>
            <th>{t('npc.mConversations')}</th>
            <th>{t('npc.mTurns')}</th>
            <th>{t('npc.mFallbacksTitle')}</th>
          </tr>
        </thead>
        <tbody>
          {m.byVersion.map((v) => (
            <tr key={v.version}>
              <td>{v.version}</td>
              <td>{v.conversations}</td>
              <td>{v.turns}</td>
              <td>{v.fallbacks}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** Below this, a meeting is « now » (the client's « dans un instant »). */
const SOON_S = 90;

/** « 10 min », « 3 h », « 2 j » for a delay in seconds: the steps and rounding of the client's `promise::delay_label`
 *  (which words it for the model). */
export function delayText(secs: number): string {
  if (secs < 5400) return t('npc.delayMinutes', { n: Math.max(1, Math.round(secs / 60)) });
  if (secs < 129_600) return t('npc.delayHours', { n: Math.round(secs / 3600) });
  return t('npc.delayDays', { n: Math.round(secs / 86_400) });
}

/** What it has promised, and when it will keep it (a meeting « in three days » waits for its date). */
export function Promises({ npc }: { npc: Detail }) {
  const now = Math.floor(Date.now() / 1000);
  const list = npc.promises ?? [];
  return (
    <div className="promises">
      <h3>{t('npc.promises')}</h3>
      {list.length === 0 ? (
        <p className="muted">{t('npc.noPromises')}</p>
      ) : (
        <table>
          <thead>
            <tr>
              <th>{t('npc.promiseTo')}</th>
              <th>{t('npc.promiseGoal')}</th>
              <th>{t('npc.promiseWhen')}</th>
            </tr>
          </thead>
          <tbody>
            {list.map((p) => {
              const wait = (p.not_before ?? 0) - now;
              return (
                <tr key={p.goal}>
                  <td title={p.to}>{p.to_name ?? p.to.slice(0, 8)}</td>
                  <td>
                    {p.goal}
                    {p.place ? ` (${p.place.id})` : ''}
                  </td>
                  <td>{wait >= SOON_S ? t('npc.promiseIn', { delay: delayText(wait) }) : t('npc.promiseNow')}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
    </div>
  );
}

/** What it feels for each player it has met (`affinity`), with who it knows by name. */
export function Relations({ npc }: { npc: Detail }) {
  const catalog = useDefinitionCatalog();
  const now = Math.floor(Date.now() / 1000);
  const names = new Map<string, string>();
  const known = (npc.knowledge ?? {}) as { friends?: { id: string; name: string }[] };
  for (const f of known.friends ?? []) names.set(f.id, f.name);
  const rows = Object.entries(npc.affinity ?? {}).sort((a, b) => (b[1].score ?? 0) - (a[1].score ?? 0));
  if (!catalog) return <p className="muted">{t('common.loading')}</p>;
  const { dayCap, feelings } = catalog.affinity;
  const feeling = (score: number) => label('feeling', feelingOf(feelings, score));
  return (
    <div className="relations">
      <p className="muted small">{t('npc.relationsHelp')}</p>
      {rows.length === 0 ? (
        <p className="muted">{t('npc.noRelations')}</p>
      ) : (
        <table>
          <thead>
            <tr>
              <th>{t('npc.relationPlayer')}</th>
              <th>{t('npc.relationFeeling')}</th>
              <th>{t('npc.relationToday')}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map(([who, e]) => (
              <tr key={who}>
                <td title={who}>{names.get(who) ?? who.slice(0, 8)}</td>
                <td>
                  <meter min={-100} max={100} value={e.score ?? 0} aria-label={feeling(e.score ?? 0)} /> {e.score ?? 0} ·{' '}
                  {feeling(e.score ?? 0)}
                </td>
                <td>{(e.gains ?? []).filter(([at]) => now - (at ?? 0) < 86_400).reduce((n, [, g]) => n + (g ?? 0), 0)} / {dayCap}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}

const LEVELS: [LogLevel, Key][] = [
  ['error', tx('npc.levelError')],
  ['warn', tx('npc.levelWarn')],
  ['info', tx('npc.levelInfo')],
  ['debug', tx('npc.levelDebug')],
];
/** Lines kept on screen (the client keeps its own last ones). */
const SHOWN = 500;

/** Its log lines, newest last, read again every 2 s from where it stopped. */
export function Logs({ id }: { id: string }) {
  const [level, setLevel] = useState<LogLevel>('info');
  const [lines, setLines] = useState<LogLine[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [paused, setPaused] = useState(false);
  const last = useRef(0);

  useEffect(() => {
    last.current = 0;
    setLines([]);
    let stop = false;
    const read = async () => {
      try {
        const r = await api.logs(id, last.current, level);
        if (stop) return;
        last.current = r.lastSeq;
        if (r.items.length) setLines((l) => [...l, ...r.items].slice(-SHOWN));
        setError(null);
      } catch (e) {
        if (!stop) setError(explain(e));
      }
    };
    void read();
    if (paused) return () => void (stop = true);
    const every = setInterval(read, 2000);
    return () => {
      stop = true;
      clearInterval(every);
    };
  }, [id, level, paused]);

  return (
    <div className="logs">
      <div className="bar">
        <label className="inline">
          {t('npc.minLevel')}
          <select value={level ?? 'info'} onChange={(e) => setLevel(e.target.value as LogLevel)}>
            {LEVELS.map(([l, label]) => (
              <option key={l} value={l}>
                {t(label)}
              </option>
            ))}
          </select>
        </label>
        <button type="button" aria-pressed={paused} onClick={() => setPaused((p) => !p)}>
          {paused ? t('npc.followAgain') : t('npc.stopFollowing')}
        </button>
        <span className="muted small">{t('npc.logsKeptInMemory')}</span>
      </div>
      {error && (
        <p className="notice bad" role="alert">
          {error}
        </p>
      )}
      {lines.length === 0 ? (
        <p className="muted">{t('npc.noLogs')}</p>
      ) : (
        <ol className="log-lines" aria-label={t('npc.logs')}>
          {lines.map((l) => (
            <li key={l.seq} className={`lvl-${l.level.toLowerCase()}`}>
              <time dateTime={l.ts}>{new Date(l.ts).toLocaleTimeString()}</time> <span className="lvl">{l.level}</span> {parseWhy(l.fields.why) ? t('why.title') : l.message}
              {fallbackReason(l.fields.kind) && <span className="why-fallback"> — {fallbackReason(l.fields.kind)}</span>}
              {parseWhy(l.fields.why) && (
                <ul className="why">
                  {whySentences(parseWhy(l.fields.why)!).map((x) => (
                    <li key={x}>{x}</li>
                  ))}
                </ul>
              )}
              {Object.keys(l.fields).filter((k) => k !== 'why').length > 0 && <code className="muted"> {JSON.stringify(Object.fromEntries(Object.entries(l.fields).filter(([k]) => k !== 'why')))}</code>}
            </li>
          ))}
        </ol>
      )}
    </div>
  );
}

const STATUS: Record<Task['status'], Key> = {
  pending: tx('npc.taskPending'),
  running: tx('npc.taskRunning'),
  done: tx('npc.taskDone'),
  failed: tx('npc.taskFailed'),
  timeout: tx('npc.taskTimeout'),
  cancelled: tx('npc.taskCancelled'),
};
const KINDS: [NewTask['kind'], Key][] = [
  ['wait', tx('npc.kindWait')],
  ['go_to_position', tx('npc.kindGoTo')],
  ['run_action', tx('npc.kindAction')],
];
const open = (task: Task) => task.status === 'pending' || task.status === 'running';

/** What a task asks for, in words. */
function describe(task: Task): string {
  const p = task.params as Record<string, unknown>;
  if (task.kind === 'wait') return t('npc.describeWait', { s: p.seconds });
  if (task.kind === 'run_action') return t('npc.describeAction', { action: label('action', String(p.action)) });
  const at = p.position as { x?: number; y?: number; z?: number } | undefined;
  return t('npc.describeGoTo', { x: at?.x, y: at?.y, z: at?.z });
}

/** The tasks given by hand: open first; give one, cancel one. */
function Tasks({ id, onMessage }: { id: string; onMessage: (m: Message) => void }) {
  const [tasks, setTasks] = useState<Task[] | null>(null);
  const [kinds, setKinds] = useState<TaskKinds | null>(null);
  const dialogs = useDialogs();

  const load = useCallback(() => api.tasks(id).then((r) => setTasks(r.items), (e) => onMessage({ text: explain(e), bad: true })), [id, onMessage]);
  useEffect(() => {
    void load();
    api.taskKinds().then(setKinds, () => setKinds(null));
    const every = setInterval(load, 3000);
    return () => clearInterval(every);
  }, [load]);

  const cancel = async (task: Task) => {
    const ok = await dialogs.confirm({ title: t('npc.cancelTitle'), body: describe(task), confirm: t('npc.cancelTask'), danger: true });
    if (!ok) return;
    try {
      await api.cancelTask(id, task.id);
      onMessage({ text: t('npc.cancelled') });
      await load();
    } catch (e) {
      onMessage({ text: explain(e), bad: true });
    }
  };

  return (
    <div className="tasks">
      <NewTaskForm
        actions={kinds?.actions ?? []}
        onGive={async (task) => {
          try {
            await api.createTask(id, task);
            onMessage({ text: t('npc.given') });
            await load();
            return true;
          } catch (e) {
            onMessage({ text: explain(e), bad: true });
            return false;
          }
        }}
      />
      {tasks?.length === 0 && <p className="muted">{t('npc.noTasks')}</p>}
      {!!tasks?.length && (
        <table className="list">
          <caption className="sr-only">{t('npc.tasks')}</caption>
          <thead>
            <tr>
              <th scope="col">{t('npc.colTask')}</th>
              <th scope="col">{t('npc.colStatus')}</th>
              <th scope="col">{t('npc.colGiven')}</th>
              <th scope="col">
                <span className="sr-only">{t('library.colActions')}</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {tasks.map((task) => (
              <tr key={task.id}>
                <td>{describe(task)}</td>
                <td>
                  {t(STATUS[task.status])}
                  {task.error && <div className="small bad">{task.error}</div>}
                </td>
                <td className="muted small">
                  <time dateTime={task.createdAt}>{new Date(task.createdAt).toLocaleString()}</time>
                  {task.createdBy && ` · ${task.createdBy}`}
                </td>
                <td className="actions">
                  {open(task) && (
                    <button type="button" className="danger" onClick={() => void cancel(task)}>
                      {t('npc.cancelTask')}
                    </button>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}

/** A task to give: what kind, and what it needs. */
function NewTaskForm({ actions, onGive }: { actions: string[]; onGive: (task: NewTask) => Promise<boolean> }) {
  const [kind, setKind] = useState<NewTask['kind']>('wait');
  const [seconds, setSeconds] = useState('60');
  const [pos, setPos] = useState({ x: '', y: '', z: '' });
  const [action, setAction] = useState('');
  const [duration, setDuration] = useState('300');
  const [forceOnline, setForceOnline] = useState(false);
  const num = (v: string) => (v.trim() === '' ? NaN : Number(v));

  const task = (): NewTask | null => {
    if (kind === 'wait') {
      const s = num(seconds);
      return s > 0 && s <= 3600 ? { kind, params: { seconds: s }, forceOnline } : null;
    }
    if (kind === 'go_to_position') {
      const [x, y, z] = [num(pos.x), num(pos.y), num(pos.z)];
      return [x, y, z].every(Number.isFinite) ? { kind, params: { position: { x, y, z } }, forceOnline } : null;
    }
    const d = num(duration);
    return action && d > 0 ? { kind, params: { action, duration_s: d }, forceOnline } : null;
  };
  const ready = task();

  return (
    <form
      className="panel"
      aria-labelledby="new-task"
      onSubmit={async (e) => {
        e.preventDefault();
        if (ready && (await onGive(ready))) setPos({ x: '', y: '', z: '' });
      }}
    >
      <h2 id="new-task">{t('npc.newTask')}</h2>
      <p className="muted small">{t('npc.newTaskHint')}</p>
      <label>
        {t('npc.kind')}
        <select value={kind} onChange={(e) => setKind(e.target.value as NewTask['kind'])}>
          {KINDS.map(([k, label]) => (
            <option key={k} value={k}>
              {t(label)}
            </option>
          ))}
        </select>
      </label>
      {kind === 'wait' && (
        <label>
          {t('npc.seconds')}
          <input type="number" min={1} max={3600} value={seconds} onChange={(e) => setSeconds(e.target.value)} />
        </label>
      )}
      {kind === 'go_to_position' && (
        <fieldset className="row">
          <legend>{t('npc.position')}</legend>
          {(['x', 'y', 'z'] as const).map((c) => (
            <label key={c}>
              {c}
              <input type="number" step="any" value={pos[c]} onChange={(e) => setPos({ ...pos, [c]: e.target.value })} />
            </label>
          ))}
        </fieldset>
      )}
      {kind === 'run_action' && (
        <div className="row">
          <label>
            {t('npc.action')}
            <select value={action} onChange={(e) => setAction(e.target.value)}>
              <option value="">{t('npc.chooseAction')}</option>
              {actions.map((a) => (
                <option key={a} value={a}>
                  {label('action', a)}
                </option>
              ))}
            </select>
          </label>
          <label>
            {t('npc.duration')}
            <input type="number" min={1} value={duration} onChange={(e) => setDuration(e.target.value)} />
          </label>
        </div>
      )}
      <label className="check">
        <input type="checkbox" checked={forceOnline} onChange={(e) => setForceOnline(e.target.checked)} /> {t('npc.forceOnline')}
      </label>
      <footer>
        <button type="submit" className="primary" disabled={!ready}>
          {t('npc.give')}
        </button>
      </footer>
    </form>
  );
}
