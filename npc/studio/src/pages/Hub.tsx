import { useEffect, useRef, useState } from 'react';
import { api, download, live, type Definition, type Npc, type Status } from '../api';
import { explain, goal, role, status as statusLabel } from '../labels';
import { t } from '../i18n';
import { href } from '../router';
import { useDialogs } from '../ui/dialogs';
import { Notice, type Message } from '../ui/Notice';

/** The NPCs this client plays, live; declare, pause, hand over, let go. */
export default function Hub({ status }: { status: Status | null }) {
  const [npcs, setNpcs] = useState<Npc[]>([]);
  const [defs, setDefs] = useState<Definition[]>([]);
  const [message, setMessage] = useState<Message>(null);
  const [creating, setCreating] = useState(false);
  const importInput = useRef<HTMLInputElement>(null);
  const dialogs = useDialogs();

  useEffect(() => {
    api.npcs().then((r) => setNpcs(r.items), (e) => say(explain(e), true));
    api.definitions().then((r) => setDefs(r.items.filter((d) => !d.npc)), () => {});
    return live(setNpcs, () => {});
  }, []);

  const say = (text: string, bad = false) => setMessage({ text, bad });
  const act = async (f: () => Promise<unknown>, done: string) => {
    try {
      await f();
      say(done);
      setNpcs((await api.npcs()).items);
    } catch (e) {
      say(explain(e), true);
    }
  };

  const handOver = async (n: Npc) => {
    try {
      const pkg = await api.exportNpc(n.id);
      download(`pnj-${n.name.replace(/\s+/g, '-').toLowerCase()}.json`, JSON.stringify(pkg, null, 2));
      say(t('hub.fileDownloadedWhoeverReceives', { name: n.name, v2: n.name }));
    } catch (e) {
      say(explain(e), true);
    }
  };

  const importFile = async (file: File) => {
    try {
      const pkg = JSON.parse(await file.text());
      const n = await api.importNpc(pkg);
      say(t('hub.nowYours', { name: n.name }));
      setNpcs((await api.npcs()).items);
    } catch (e) {
      say(e instanceof SyntaxError ? t('hub.fileNotExportedNpc') : explain(e), true);
    }
  };

  /** Deleted for good: its name typed back first, since its memory goes with it. */
  const release = async (n: Npc) => {
    const ok = await dialogs.confirm({
      title: t('hub.deleteTitle', { name: n.name }),
      body: t('hub.deleteBody'),
      confirm: t('hub.deleteForGood'),
      danger: true,
      typeToConfirm: n.name,
    });
    if (ok) await act(() => api.release(n.id), t('hub.nameDeleted', { name: n.name }));
  };

  const full = status ? status.npcs.held >= status.npcs.max : false;

  return (
    <section aria-labelledby="hub-title">
      <header className="bar">
        <h1 id="hub-title">{t('common.myNpcs')}</h1>
        <div className="grow" />
        <button type="button" onClick={() => importInput.current?.click()}>{t('hub.receiveNpc')}</button>
        <input
          ref={importInput}
          type="file"
          accept=".json"
          hidden
          onChange={(e) => {
            const f = e.target.files?.[0];
            e.target.value = '';
            if (f) void importFile(f);
          }}
        />
        <button type="button" className="primary" aria-expanded={creating} disabled={full} title={full ? t('hub.maximumNumberNpcsReached') : ''} onClick={() => setCreating(true)}>
          {t('hub.newNpc')}
        </button>
      </header>
      <Notice message={message} onClose={() => setMessage(null)} />
      {creating && (
        <Create
          defs={defs}
          onCancel={() => setCreating(false)}
          onDone={(n) => {
            setCreating(false);
            say(
              n.definition
                ? t('hub.wasCreatedEntersGame', { name: n.name, definition: n.definitionName ?? n.definition })
                : t('hub.createdEntersGame', { name: n.name }),
            );
            api.npcs().then((r) => setNpcs(r.items));
          }}
          onError={(e) => say(explain(e), true)}
        />
      )}
      {npcs.length === 0 && <p className="muted">{t('hub.noNpcYetCreate')}</p>}
      <ul className="cards" aria-label={t('common.myNpcs')}>
        {npcs.map((n) => (
          <li key={n.id} className={`card ${n.playing ? 'live' : ''}`} aria-labelledby={`npc-${n.id}`}>
            <h2 id={`npc-${n.id}`}>
              <a href={href({ page: 'npc', id: n.id })}>{n.name}</a>
            </h2>
            <div className="tags">
              {n.role && <span className="tag">{role(n.role.role)}</span>}
              {n.definition && (
                <a className="tag link-tag" href={href({ page: 'characters', name: n.definition })} title={t('hub.openCharacter')}>
                  {n.definitionName ?? n.definition}
                </a>
              )}
              {n.paused && <span className="tag warn">{t('hub.paused')}</span>}
              {!n.mayPlay && <span className="tag warn">{t('hub.blockedGame')}</span>}
            </div>
            <p className="now">
              {n.playing ? statusLabel(n.status) : n.paused ? t('hub.pausedNow') : t('hub.outGame')}
              {n.playing && goal(n.goal) && <span className="muted"> {t('hub.wants')} {goal(n.goal)}</span>}
            </p>
            <footer>
              {n.paused ? (
                <button type="button" aria-label={t('hub.resumeOf', { name: n.name })} onClick={() => act(() => api.resume(n.id), t('hub.resumes', { name: n.name }))}>
                  {t('hub.resume')}
                </button>
              ) : (
                <button type="button" aria-label={t('hub.pauseOf', { name: n.name })} onClick={() => act(() => api.pause(n.id), t('hub.namePaused', { name: n.name }))}>
                  {t('hub.pause')}
                </button>
              )}
              <button type="button" aria-label={t('hub.giveOf', { name: n.name })} onClick={() => handOver(n)}>
                {t('hub.give')}
              </button>
              <button type="button" className="danger" aria-label={t('hub.deleteOf', { name: n.name })} onClick={() => void release(n)}>
                {t('common.delete')}
              </button>
            </footer>
          </li>
        ))}
      </ul>
    </section>
  );
}

function Create(props: { defs: Definition[]; onCancel: () => void; onDone: (n: Npc) => void; onError: (e: unknown) => void }) {
  const [first, setFirst] = useState('');
  const [last, setLast] = useState('');
  const [random, setRandom] = useState(false);
  const [definition, setDefinition] = useState('');
  const [busy, setBusy] = useState(false);
  const submit = async () => {
    setBusy(true);
    try {
      props.onDone(
        await api.declare({
          firstName: random ? undefined : first.trim(),
          lastName: random ? undefined : last.trim(),
          definition: definition || undefined,
        }),
      );
    } catch (e) {
      props.onError(e);
    } finally {
      setBusy(false);
    }
  };
  return (
    <form
      className="panel"
      aria-labelledby="create-title"
      onSubmit={(e) => {
        e.preventDefault();
        if (!busy && (random || (first.trim() && last.trim()))) void submit();
      }}
    >
      <h2 id="create-title">{t('hub.newNpc')}</h2>
      <label className="check">
        <input type="checkbox" checked={random} onChange={(e) => setRandom(e.target.checked)} /> {t('hub.letGamePickName')}
      </label>
      {!random && (
        <div className="row">
          <label>
            {t('hub.firstName')}
            <input value={first} onChange={(e) => setFirst(e.target.value)} autoComplete="off" autoFocus />
          </label>
          <label>
            {t('hub.lastName')}
            <input value={last} onChange={(e) => setLast(e.target.value)} />
          </label>
        </div>
      )}
      <label>
        {t('hub.whatDoes')}
        <select value={definition} onChange={(e) => setDefinition(e.target.value)}>
          <option value="">{t('hub.roleGivenClientVillager')}</option>
          {props.defs.map((d) => (
            <option key={d.key} value={d.key}>
              {d.name}
            </option>
          ))}
        </select>
      </label>
      <footer>
        <button type="button" onClick={props.onCancel}>
          {t('common.cancel')}
        </button>
        <button type="submit" className="primary" disabled={busy || (!random && (!first.trim() || !last.trim()))}>
          {busy ? t('hub.creating') : t('hub.create')}
        </button>
      </footer>
    </form>
  );
}
