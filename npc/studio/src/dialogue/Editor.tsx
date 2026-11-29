import { useCallback, useEffect, useMemo, useState } from 'react';
import {
  Background,
  Controls,
  ReactFlow,
  ReactFlowProvider,
  type Connection,
  type Edge,
  type EdgeChange,
  type NodeChange,
} from '@xyflow/react';
import { api, download, type TryStep, type Version } from '../api';
import { explain } from '../labels';
import { LineCard, StartCard } from './Cards';
import {
  START,
  answerLabel,
  check,
  clean,
  freshId,
  removeNode,
  renameNode,
  toFlow,
  type Choice,
  type DialogueFile,
  type NodeDef,
} from './model';
import { t } from '../i18n';

const cards = { line: LineCard, start: StartCard };
type Tab = 'edit' | 'try' | 'history';

/** A dialogue on its canvas: lines as cards, answers as arrows. */
export default function Editor(props: { name: string; fresh: DialogueFile | null; onClose: () => void }) {
  return (
    <ReactFlowProvider>
      <EditorInner {...props} />
    </ReactFlowProvider>
  );
}

function EditorInner({ name, fresh, onClose }: { name: string; fresh: DialogueFile | null; onClose: () => void }) {
  const [d, setD] = useState<DialogueFile | null>(fresh);
  const [from, setFrom] = useState<'own' | 'template' | 'new'>(fresh ? 'new' : 'own');
  const [version, setVersion] = useState<number | null>(null);
  const [dirty, setDirty] = useState(!!fresh);
  const [selected, setSelected] = useState<string | null>(null);
  const [tab, setTab] = useState<Tab>('edit');
  const [message, setMessage] = useState<{ text: string; bad?: boolean } | null>(null);
  const [note, setNote] = useState('');

  const load = useCallback(
    async (v?: number) => {
      try {
        const r = await api.get<DialogueFile>('dialogues', name, v);
        if (!r.form) throw new Error(t('dialogue illisible'));
        setD(r.form);
        setFrom(r.from);
        setVersion(r.version);
        setDirty(false);
      } catch (e) {
        setMessage({ text: explain(e), bad: true });
      }
    },
    [name],
  );
  useEffect(() => {
    if (!fresh) load();
  }, [fresh, load]);

  const change = (next: DialogueFile) => {
    setD(next);
    setDirty(true);
  };

  const flow = useMemo(() => (d ? toFlow(d) : { nodes: [], edges: [] }), [d]);
  const nodes = useMemo(() => flow.nodes.map((n) => ({ ...n, selected: n.id === selected })), [flow, selected]);
  const issues = useMemo(() => (d ? check(d) : []), [d]);
  const blocking = issues.filter((i) => i.blocking);

  const onNodesChange = (changes: NodeChange[]) => {
    if (!d) return;
    let next = d;
    for (const c of changes) {
      if (c.type === 'position' && c.position) next = { ...next, layout: { ...(next.layout ?? {}), [c.id]: [Math.round(c.position.x), Math.round(c.position.y)] } };
      if (c.type === 'remove' && c.id !== START) next = removeNode(next, c.id);
      if (c.type === 'select' && c.selected) setSelected(c.id);
    }
    if (next !== d) change(next);
  };

  const onEdgesChange = (changes: EdgeChange[]) => {
    if (!d) return;
    let next = d;
    // Answers removed from last to first, so the indexes hold.
    const removed = changes.filter((c) => c.type === 'remove').map((c) => flow.edges.find((e) => e.id === c.id)).filter(Boolean) as Edge[];
    removed.sort((a, b) => Number((b.data as { index?: number })?.index ?? 0) - Number((a.data as { index?: number })?.index ?? 0));
    for (const e of removed) {
      const data = e.data as { from: string; index?: number; otherwise?: boolean } | undefined;
      if (!data) continue;
      const n = { ...next.nodes[data.from] };
      if (data.otherwise) n.otherwise = { ...n.otherwise, to: undefined };
      else n.choices = (n.choices ?? []).filter((_, i) => i !== data.index);
      next = { ...next, nodes: { ...next.nodes, [data.from]: n } };
    }
    if (next !== d) change(next);
  };

  const onConnect = (c: Connection) => {
    if (!d || !c.source || !c.target || c.target === START) return;
    if (c.source === START) return change({ ...d, start: { ...d.start, node: c.target } });
    const n = d.nodes[c.source];
    change({ ...d, nodes: { ...d.nodes, [c.source]: { ...n, end: false, choices: [...(n.choices ?? []), { match: [], to: c.target }] } } });
    setSelected(c.source);
    setTab('edit');
  };

  const addLine = () => {
    if (!d) return;
    const id = freshId(d);
    const near = selected && d.layout?.[selected];
    const at: [number, number] = near ? [near[0] + 40, near[1] + 200] : [0, 200 + Object.keys(d.nodes).length * 60];
    change({ ...d, nodes: { ...d.nodes, [id]: { say: '' } }, layout: { ...(d.layout ?? {}), [id]: at } });
    setSelected(id);
    setTab('edit');
  };

  const save = async () => {
    if (!d) return;
    try {
      const r = await api.save('dialogues', name, { form: clean(d), note: note.trim() || undefined });
      setVersion(r.version);
      setFrom('own');
      setDirty(false);
      setNote('');
      setMessage({ text: t('Enregistré (version {version}). Les PNJ en jeu qui l’utilisent l’ont déjà.', { version: r.version }) });
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };

  if (!d) return <section className="muted">{message ? message.text : t('Chargement…')}</section>;

  return (
    <section className="editor">
      <header className="bar">
        <button
          onClick={() => {
            if (!dirty || confirm(t('Quitter sans enregistrer vos modifications ?'))) onClose();
          }}
        >
          {t('← Dialogues')}
        </button>
        <h1>{name}</h1>
        {from === 'template' && <span className="tag">{t('modèle')}</span>}
        {version && <span className="tag mine">{t('version')} {version}</span>}
        {dirty && <span className="tag warn">{t('non enregistré')}</span>}
        <div className="grow" />
        <button onClick={addLine}>{t('+ Réplique')}</button>
        <input className="note" placeholder={t('Note pour cette version (facultatif)')} value={note} onChange={(e) => setNote(e.target.value)} />
        <button
          className="primary"
          disabled={!dirty || blocking.length > 0}
          title={blocking.length ? blocking.map((b) => b.text).join('\n') : ''}
          onClick={save}
        >
          {t('Enregistrer')}
        </button>
      </header>
      {from === 'template' && (
        <div className="notice">
          {t('Ce dialogue est un modèle fourni avec le client. En l’enregistrant, vous créez votre version, qui le remplace pour vos PNJ.')}
        </div>
      )}
      {message && (
        <div className={`notice ${message.bad ? 'bad' : ''}`} onClick={() => setMessage(null)}>
          {message.text}
        </div>
      )}
      <div className="workspace">
        <div className="canvas">
          <ReactFlow
            nodes={nodes}
            edges={flow.edges}
            nodeTypes={cards}
            onNodesChange={onNodesChange}
            onEdgesChange={onEdgesChange}
            onConnect={onConnect}
            onPaneClick={() => setSelected(null)}
            onEdgeClick={(_, e) => setSelected((e.data as { from?: string })?.from ?? START)}
            deleteKeyCode={['Delete']}
            fitView
            colorMode="dark"
          >
            <Background color="#2a2a3a" />
            <Controls />
          </ReactFlow>
          <div className="hint">
            {t('Glissez du bas d’une carte vers une autre pour ajouter une réponse du joueur. Sélectionnez une flèche et appuyez sur Suppr pour la retirer.')}
          </div>
        </div>
        <aside className="inspector">
          <div className="tabs">
            <button className={tab === 'edit' ? 'on' : ''} onClick={() => setTab('edit')}>
              {t('Réglages')}
            </button>
            <button className={tab === 'try' ? 'on' : ''} onClick={() => setTab('try')}>
              {t('Essayer')}
            </button>
            <button className={tab === 'history' ? 'on' : ''} onClick={() => setTab('history')}>
              {t('Versions')}
            </button>
          </div>
          {tab === 'edit' &&
            (selected && selected !== START && d.nodes[selected] ? (
              <LinePanel d={d} id={selected} onChange={change} onRename={setSelected} onRemove={() => setSelected(null)} />
            ) : (
              <StartPanel d={d} onChange={change} issues={issues.filter((i) => !i.node).map((i) => i.text)} />
            ))}
          {tab === 'try' && <TryPanel d={clean(d)} />}
          {tab === 'history' && (
            <HistoryPanel
              name={name}
              current={version}
              onRestore={async (v) => {
                try {
                  const r = await api.restore('dialogues', name, v);
                  await load(r.version);
                  setMessage({ text: t('Version {v} rétablie (devenue la version {version}).', { v: v, version: r.version }) });
                } catch (e) {
                  setMessage({ text: explain(e), bad: true });
                }
              }}
            />
          )}
        </aside>
      </div>
    </section>
  );
}

const words = (s: string) =>
  s
    .split(',')
    .map((w) => w.trim())
    .filter(Boolean);

function StartPanel({ d, onChange, issues }: { d: DialogueFile; onChange: (d: DialogueFile) => void; issues: string[] }) {
  const s = d.start;
  const set = (patch: Partial<DialogueFile['start']>) => onChange({ ...d, start: { ...s, ...patch } });
  const style = d.style ?? {};
  const setStyle = (patch: Partial<NonNullable<DialogueFile['style']>>) => onChange({ ...d, style: { ...style, ...patch } });
  return (
    <div className="form">
      <h2>{t('Ouverture')}</h2>
      {issues.map((t) => (
        <div key={t} className="issue">
          ⚠ {t}
        </div>
      ))}
      <label>
        {t('Le dialogue s’ouvre quand le joueur dit')}
        <input value={(s.match ?? []).join(', ')} placeholder={t('bonjour, salut')} onChange={(e) => set({ match: words(e.target.value) })} />
        <small>{t('Des mots ou expressions, séparés par des virgules.')}</small>
      </label>
      <label>
        {t('…ou quand il demande, en ses propres mots')}
        <input value={s.intent ?? ''} placeholder={t('il demande du travail')} onChange={(e) => set({ intent: e.target.value || undefined })} />
        <small>{t('Le modèle de langage reconnaît ce sens quand aucun mot ne correspond.')}</small>
      </label>
      <label className="check">
        <input type="checkbox" checked={!!s.once} onChange={(e) => set({ once: e.target.checked || undefined })} /> {t('Une seule fois par joueur')}
      </label>
      <h2>{t('Façon de parler')}</h2>
      <label>
        {t('Ton')}
        <input value={style.tone ?? ''} placeholder={t('bourru mais juste')} onChange={(e) => setStyle({ tone: e.target.value || undefined })} />
        <small>{t('Le modèle parle ainsi, dans ce dialogue et en dehors.')}</small>
      </label>
      <Examples examples={style.examples ?? []} onChange={(examples) => setStyle({ examples })} />
      <details>
        <summary>{t('Avancé')}</summary>
        <label>
          {t('Conditions d’ouverture')}
          <input value={(s.when ?? []).join(', ')} placeholder={t('need.hunger > 60, !done.welcome')} onChange={(e) => set({ when: words(e.target.value) })} />
          <small>{t('Toutes doivent tenir. Ex. : has.quest, need.hunger > 60, !done.welcome.')}</small>
        </label>
      </details>
    </div>
  );
}

function Examples({ examples, onChange }: { examples: { player: string; npc: string }[]; onChange: (e: { player: string; npc: string }[]) => void }) {
  return (
    <div className="examples">
      <div className="label">{t('Exemples d’échanges')}</div>
      {examples.map((x, i) => (
        <div key={i} className="example">
          <input value={x.player} placeholder={t('Le joueur dit…')} onChange={(e) => onChange(examples.map((y, j) => (j === i ? { ...y, player: e.target.value } : y)))} />
          <input value={x.npc} placeholder={t('Le PNJ répond…')} onChange={(e) => onChange(examples.map((y, j) => (j === i ? { ...y, npc: e.target.value } : y)))} />
          <button className="icon" onClick={() => onChange(examples.filter((_, j) => j !== i))} title={t('Retirer')}>
            {t('×')}
          </button>
        </div>
      ))}
      <button onClick={() => onChange([...examples, { player: '', npc: '' }])}>{t('+ Exemple')}</button>
    </div>
  );
}

function LinePanel(props: { d: DialogueFile; id: string; onChange: (d: DialogueFile) => void; onRename: (id: string) => void; onRemove: () => void }) {
  const { d, id } = props;
  const n = d.nodes[id];
  const set = (patch: Partial<NodeDef>) => props.onChange({ ...d, nodes: { ...d.nodes, [id]: { ...n, ...patch } } });
  const others = Object.keys(d.nodes);
  const byModel = n.llm !== undefined;
  const setChoice = (i: number, patch: Partial<Choice>) => set({ choices: (n.choices ?? []).map((c, j) => (j === i ? { ...c, ...patch } : c)) });
  const [newId, setNewId] = useState(id);
  useEffect(() => setNewId(id), [id]);

  return (
    <div className="form">
      <h2>{t('Réplique')}</h2>
      <div className="seg">
        <button className={!byModel ? 'on' : ''} onClick={() => set({ llm: undefined })}>
          {t('Texte exact')}
        </button>
        <button className={byModel ? 'on' : ''} onClick={() => set({ llm: n.llm ?? '' })}>
          {t('Laisser le modèle formuler')}
        </button>
      </div>
      {byModel ? (
        <>
          <label>
            {t('Consigne au modèle')}
            <textarea value={n.llm} placeholder={t('Annonce le plat du jour')} onChange={(e) => set({ llm: e.target.value })} />
            <small>{t('Ce qu’il doit dire, pas comment : il le dit avec sa voix.')}</small>
          </label>
          <label>
            {t('Ce qu’il sait pour cela')}
            <textarea
              value={(n.facts ?? []).join('\n')}
              placeholder={t('Plat du jour : ragoût de racines')}
              onChange={(e) => set({ facts: e.target.value.split('\n') })}
            />
            <small>{t('Une information par ligne ; il n’inventera rien d’autre.')}</small>
          </label>
          <label>
            {t('Sans modèle, il dit')}
            <textarea value={n.say ?? ''} onChange={(e) => set({ say: e.target.value || undefined })} />
          </label>
        </>
      ) : (
        <label>
          {t('Le PNJ dit')}
          <textarea value={n.say ?? ''} onChange={(e) => set({ say: e.target.value })} />
        </label>
      )}

      <h2>{t('Réponses du joueur')}</h2>
      {(n.choices ?? []).map((c, i) => (
        <div key={i} className="choice">
          <label>
            {t('S’il dit')}
            <input value={(c.match ?? []).join(', ')} placeholder={t('oui, d’accord')} onChange={(e) => setChoice(i, { match: words(e.target.value) })} />
          </label>
          <label>
            {t('ou s’il veut dire')}
            <input value={c.intent ?? ''} placeholder={t('il accepte')} onChange={(e) => setChoice(i, { intent: e.target.value || undefined })} />
          </label>
          <label>
            {t('alors aller à')}
            <select value={c.to} onChange={(e) => setChoice(i, { to: e.target.value })}>
              {others.map((o) => (
                <option key={o} value={o}>
                  {o.replace(/_/g, ' ')}
                </option>
              ))}
            </select>
          </label>
          <details>
            <summary>{t('Avancé')}</summary>
            <label>
              {t('Réponse possible seulement si')}
              <input value={(c.when ?? []).join(', ')} placeholder="has.loyal_customer" onChange={(e) => setChoice(i, { when: words(e.target.value) })} />
            </label>
          </details>
          <button className="danger small" onClick={() => set({ choices: (n.choices ?? []).filter((_, j) => j !== i) })}>
            {t('Retirer cette réponse ({answer})', { answer: answerLabel(c) })}
          </button>
        </div>
      ))}
      <button onClick={() => set({ end: false, choices: [...(n.choices ?? []), { match: [], to: id }] })}>{t('+ Réponse')}</button>

      <h2>{t('Si la réponse ne correspond à rien')}</h2>
      <select
        value={n.otherwise ? (n.otherwise.to ?? '__stay__') : '__leave__'}
        onChange={(e) => {
          const v = e.target.value;
          if (v === '__leave__') set({ otherwise: undefined });
          else set({ otherwise: { ...(n.otherwise ?? {}), to: v === '__stay__' ? undefined : v } });
        }}
      >
        <option value="__leave__">{t('Le PNJ reprend une conversation normale')}</option>
        <option value="__stay__">{t('Il repose la question')}</option>
        {others.map((o) => (
          <option key={o} value={o}>
            {t('Aller à « {line} »', { line: o.replace(/_/g, ' ') })}
          </option>
        ))}
      </select>
      {n.otherwise && (
        <label>
          {t('Et il dit')}
          <input value={n.otherwise.say ?? ''} placeholder={t('Je n’ai pas compris.')} onChange={(e) => set({ otherwise: { ...n.otherwise, say: e.target.value || undefined } })} />
        </label>
      )}

      <label className="check">
        <input type="checkbox" checked={!!n.end} onChange={(e) => set({ end: e.target.checked || undefined })} /> {t('La conversation s’arrête ici')}
      </label>

      <details>
        <summary>{t('Avancé')}</summary>
        <label>
          {t('Identifiant')}
          <div className="row">
            <input value={newId} onChange={(e) => setNewId(e.target.value.replace(/[^A-Za-z0-9_-]/g, '_'))} />
            <button
              disabled={!newId || newId === id || !!d.nodes[newId]}
              onClick={() => {
                props.onChange(renameNode(d, id, newId));
                props.onRename(newId);
              }}
            >
              {t('Renommer')}
            </button>
          </div>
        </label>
        <label>
          {t('Ce que cette réplique change chez le PNJ')}
          <textarea
            value={Object.entries(n.effects ?? {})
              .map(([k, v]) => `${k} = ${JSON.stringify(v)}`)
              .join('\n')}
            placeholder={t('has.quest = true')}
            onChange={(e) => {
              const effects: Record<string, unknown> = {};
              for (const line of e.target.value.split('\n')) {
                const [k, ...rest] = line.split('=');
                if (!k?.trim()) continue;
                const raw = rest.join('=').trim();
                try {
                  effects[k.trim()] = raw ? JSON.parse(raw) : true;
                } catch {
                  effects[k.trim()] = raw;
                }
              }
              set({ effects });
            }}
          />
          <small>{t('Un fait par ligne (has.quest = true) : l’esprit du PNJ peut s’en servir pour décider.')}</small>
        </label>
      </details>
      <button
        className="danger"
        onClick={() => {
          if (d.start.node === id) return alert(t('C’est la première réplique : faites d’abord commencer le dialogue ailleurs.'));
          props.onChange(removeNode(d, id));
          props.onRemove();
        }}
      >
        {t('Supprimer cette réplique')}
      </button>
    </div>
  );
}

function TryPanel({ d }: { d: DialogueFile }) {
  const [lines, setLines] = useState((d.start.match?.[0] ?? 'bonjour') + '\n');
  const [steps, setSteps] = useState<TryStep[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const run = async () => {
    try {
      const r = await api.tryDialogue(
        d,
        lines
          .split('\n')
          .map((t) => t.trim())
          .filter(Boolean)
          .map((text) => ({ text })),
        {},
      );
      setSteps(r.steps);
      setError(null);
    } catch (e) {
      setError(explain(e));
    }
  };
  return (
    <div className="form">
      <h2>{t('Essayer sans lancer le jeu')}</h2>
      <label>
        {t('Ce que dit le joueur, une phrase par ligne')}
        <textarea rows={5} value={lines} onChange={(e) => setLines(e.target.value)} />
      </label>
      <button className="primary" onClick={run}>
        {t('Jouer')}
      </button>
      {error && <div className="issue">{error}</div>}
      {steps && (
        <div className="transcript">
          {steps.map((s, i) => (
            <div key={i}>
              <div className="bubble player">{s.player}</div>
              {s.npc ? (
                <div className="bubble npc">
                  {s.npc.brief ? (
                    <>
                      <em>{t('Le modèle formulerait :')} {s.npc.brief.brief}</em>
                      {s.npc.say && <div className="muted small">{t('Sans modèle : « {say} »', { say: s.npc.say })}</div>}
                    </>
                  ) : (
                    s.npc.say
                  )}
                  {s.npc.ended && <div className="muted small">{t('— fin de la conversation')}</div>}
                </div>
              ) : (
                <div className="bubble none">
                  {s.intents ? t('Aucun mot ne correspond : le modèle choisirait parmi « {v1} ».', { v1: s.intents.join(' », « ') }) : t('Le dialogue ne réagit pas : conversation normale.')}
                </div>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

function HistoryPanel(props: { name: string; current: number | null; onRestore: (v: number) => void }) {
  const [items, setItems] = useState<Version[] | null>(null);
  useEffect(() => {
    api.history('dialogues', props.name).then((r) => setItems(r.items), () => setItems([]));
  }, [props.name, props.current]);
  return (
    <div className="form">
      <h2>{t('Versions')}</h2>
      {items?.length === 0 && <p className="muted">{t('Pas encore de version enregistrée.')}</p>}
      {items?.map((v) => (
        <div key={v.version} className="version">
          <div>
            <strong>{t('Version')} {v.version}</strong> <span className="muted small">{new Date(v.at).toLocaleString('fr-FR')}</span>
            {v.note && <div className="small">{v.note}</div>}
            {v.deleted && <div className="small warn">{t('supprimé')}</div>}
          </div>
          {!v.deleted && v.version !== props.current && <button onClick={() => props.onRestore(v.version)}>{t('Rétablir')}</button>}
          {v.version === props.current && <span className="tag mine">{t('actuelle')}</span>}
        </div>
      ))}
      <button
        onClick={async () => {
          download(`${props.name}.yaml`, await api.exportYaml('dialogues', props.name), 'application/yaml');
        }}
      >
        {t('Exporter en fichier YAML')}
      </button>
    </div>
  );
}
