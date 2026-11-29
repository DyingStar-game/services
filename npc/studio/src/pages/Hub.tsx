import { useEffect, useRef, useState } from 'react';
import { api, download, live, type Definition, type Npc, type Status } from '../api';
import { explain, goal, role, status as statusLabel } from '../labels';
import { t } from '../i18n';

/** The NPCs this client plays, live; declare, pause, hand over, let go. */
export default function Hub({ status }: { status: Status | null }) {
  const [npcs, setNpcs] = useState<Npc[]>([]);
  const [defs, setDefs] = useState<Definition[]>([]);
  const [message, setMessage] = useState<{ text: string; bad?: boolean } | null>(null);
  const [creating, setCreating] = useState(false);
  const importInput = useRef<HTMLInputElement>(null);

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
      say(t('Fichier de {name} téléchargé : la personne qui le reçoit a 15 minutes pour l’importer. {v2} reste à vous jusque-là.', { name: n.name, v2: n.name }));
    } catch (e) {
      say(explain(e), true);
    }
  };

  const importFile = async (file: File) => {
    try {
      const pkg = JSON.parse(await file.text());
      const n = await api.importNpc(pkg);
      say(t('{name} est maintenant à vous.', { name: n.name }));
      setNpcs((await api.npcs()).items);
    } catch (e) {
      say(e instanceof SyntaxError ? t('Ce fichier n’est pas un PNJ exporté.') : explain(e), true);
    }
  };

  const full = status ? status.npcs.held >= status.npcs.max : false;

  return (
    <section>
      <header className="bar">
        <h1>{t('Mes PNJ')}</h1>
        <div className="grow" />
        <button onClick={() => importInput.current?.click()}>{t('Recevoir un PNJ…')}</button>
        <input ref={importInput} type="file" accept=".json" hidden onChange={(e) => e.target.files?.[0] && importFile(e.target.files[0])} />
        <button className="primary" disabled={full} title={full ? t('Nombre maximum de PNJ atteint') : ''} onClick={() => setCreating(true)}>
          {t('Nouveau PNJ')}
        </button>
      </header>
      {message && (
        <div className={`notice ${message.bad ? 'bad' : ''}`} onClick={() => setMessage(null)}>
          {message.text}
        </div>
      )}
      {creating && (
        <Create
          defs={defs}
          onCancel={() => setCreating(false)}
          onDone={(n) => {
            setCreating(false);
            say(
              n.definition
                ? t('{name} a été créé avec « {definition} ». Il entre en jeu dans quelques instants.', { name: n.name, definition: n.definition })
                : t('{name} a été créé. Il entre en jeu dans quelques instants.', { name: n.name }),
            );
            api.npcs().then((r) => setNpcs(r.items));
          }}
          onError={(e) => say(explain(e), true)}
        />
      )}
      {npcs.length === 0 && <p className="muted">{t('Aucun PNJ pour l’instant. Créez-en un, ou recevez-en un d’un autre joueur.')}</p>}
      <div className="cards">
        {npcs.map((n) => (
          <article key={n.id} className={`card ${n.playing ? 'live' : ''}`}>
            <h2>{n.name}</h2>
            <div className="tags">
              {n.role && <span className="tag">{role(n.role.role)}</span>}
              {n.definition && <span className="tag">{n.definition}</span>}
              {n.paused && <span className="tag warn">{t('en pause')}</span>}
              {!n.mayPlay && <span className="tag warn">{t('bloqué par le jeu')}</span>}
            </div>
            <p className="now">
              {n.playing ? statusLabel(n.status) : n.paused ? t('En pause') : t('Hors jeu')}
              {n.playing && goal(n.goal) && <span className="muted"> {t('— envie :')} {goal(n.goal)}</span>}
            </p>
            <footer>
              {n.paused ? (
                <button onClick={() => act(() => api.resume(n.id), t('{name} reprend.', { name: n.name }))}>{t('Reprendre')}</button>
              ) : (
                <button onClick={() => act(() => api.pause(n.id), t('{name} est en pause.', { name: n.name }))}>{t('Mettre en pause')}</button>
              )}
              <button onClick={() => handOver(n)}>{t('Donner…')}</button>
              <button
                className="danger"
                onClick={() =>
                  confirm(t('Supprimer définitivement {name} ? Sa mémoire sera perdue.', { name: n.name })) &&
                  act(() => api.release(n.id), t('{name} a été supprimé.', { name: n.name }))
                }
              >
                {t('Supprimer')}
              </button>
            </footer>
          </article>
        ))}
      </div>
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
    <div className="panel">
      <h2>{t('Nouveau PNJ')}</h2>
      <label className="check">
        <input type="checkbox" checked={random} onChange={(e) => setRandom(e.target.checked)} /> {t('Laisser le jeu lui choisir un nom')}
      </label>
      {!random && (
        <div className="row">
          <label>
            {t('Prénom')}
            <input value={first} onChange={(e) => setFirst(e.target.value)} />
          </label>
          <label>
            {t('Nom')}
            <input value={last} onChange={(e) => setLast(e.target.value)} />
          </label>
        </div>
      )}
      <label>
        {t('Ce qu’il fait')}
        <select value={definition} onChange={(e) => setDefinition(e.target.value)}>
          <option value="">{t('Un rôle donné par le client (villageois, magasinier…)')}</option>
          {props.defs.map((d) => (
            <option key={d.name} value={d.name}>
              {d.name}
            </option>
          ))}
        </select>
      </label>
      <footer>
        <button onClick={props.onCancel}>{t('Annuler')}</button>
        <button className="primary" disabled={busy || (!random && (!first.trim() || !last.trim()))} onClick={submit}>
          {busy ? t('Création…') : t('Créer')}
        </button>
      </footer>
    </div>
  );
}
