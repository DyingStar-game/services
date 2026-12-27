import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { WordsInput } from '../ui/WordsInput';
import { saveOver } from '../ui/saveOver';
import {
  Background,
  Controls,
  ReactFlow,
  Panel,
  ReactFlowProvider,
  useNodesInitialized,
  useReactFlow,
  type Connection,
  type Edge,
  type EdgeChange,
  type NodeChange,
} from '@xyflow/react';
import { api, type TryStep } from '../api';
import { explain, label } from '../labels';
import { LineCard, StartCard } from './Cards';
import { TranslatePanel } from './Translate';
import { anyOverlap, freeSpot, spread, type Box } from './overlap';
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
import { useDefinitionCatalog } from '../lib/catalog';
import type { DefinitionCatalog } from '../api';
import { Conditions } from '../ui/Conditions';
import { empty as emptyHistory, record, redo, undo, type History as Steps } from './history';
import { useDialogs } from '../ui/dialogs';
import { History } from '../ui/History';
import { Notice, type Message } from '../ui/Notice';
import { Tabs } from '../ui/Tabs';
import { useUnsavedGuard } from '../ui/useUnsaved';

const cards = { line: LineCard, start: StartCard };
type Tab = 'edit' | 'try' | 'translate' | 'history';

type Props = {
  name: string;
  fresh: DialogueFile | null;
  /** Its own page: the way back. Absent: it sits inside its character, no way back. */
  onClose?: () => void;
  /** Told whether it has unsaved changes (its character asks before closing it). */
  onDirty?: (dirty: boolean) => void;
  /**
   * Inside its character, which saves it with itself: gives it the way to save this one
   * (`false`: it cannot, its lines are not valid), `null` when it goes.
   */
  onSaveReady?: (save: ((note?: string) => Promise<boolean>) | null) => void;
  /**
   * Held by what it is part of (a template): edited in place, no load, save nor versions of
   * its own. `edited`: a change to keep (not only its cards set apart once drawn).
   */
  bound?: { value: DialogueFile; onChange: (d: DialogueFile, edited: boolean) => void };
};

/** A dialogue on its canvas: lines as cards, answers as arrows. */
export default function Editor(props: Props) {
  return (
    <ReactFlowProvider>
      <EditorInner {...props} />
    </ReactFlowProvider>
  );
}

function EditorInner({ name, fresh, onClose, onDirty, onSaveReady, bound }: Props) {
  const [own, setOwn] = useState<DialogueFile | null>(fresh);
  const d = bound ? bound.value : own;
  const setD = (x: DialogueFile) => (bound ? bound.onChange(x, false) : setOwn(x));
  const [from, setFrom] = useState<'own' | 'template' | 'new'>(fresh ? 'new' : 'own');
  const [version, setVersion] = useState<number | null>(null);
  const [dirty, setDirty] = useState(!!fresh);
  const [selected, setSelected] = useState<string | null>(null);
  const [tab, setTab] = useState<Tab>('edit');
  const [message, setMessage] = useState<Message>(null);
  const [note, setNote] = useState('');
  /** The emotes and bark occasions the client allows. */
  const catalog = useDefinitionCatalog();
  useUnsavedGuard(dirty);
  useEffect(() => onDirty?.(dirty), [dirty, onDirty]);

  const load = useCallback(
    async (v?: number) => {
      try {
        const r = await api.get<DialogueFile>('dialogues', name, v);
        if (!r.form) throw new Error(t('dialogue.unreadableDialogue'));
        setOwn(r.form);
        hist.current = emptyHistory();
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
    if (!fresh && !bound) load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [fresh, load]);

  // Undo and redo: what was before each change (a gesture is one step).
  const hist = useRef<Steps<DialogueFile>>(emptyHistory());
  const show = (next: DialogueFile) => {
    if (bound) return bound.onChange(next, true);
    setOwn(next);
    setDirty(true);
  };
  const change = (next: DialogueFile) => {
    if (d) hist.current = record(hist.current, d, Date.now());
    show(next);
  };
  const stepBack = () => {
    const r = d && undo(hist.current, d);
    if (!r) return;
    hist.current = r.history;
    show(r.value);
  };
  const stepForward = () => {
    const r = d && redo(hist.current, d);
    if (!r) return;
    hist.current = r.history;
    show(r.value);
  };
  // Ctrl+Z / Ctrl+Y (Cmd on a Mac) on the canvas; in a text field, the field's own.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
      const el = e.target as HTMLElement | null;
      if (el && (el.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName))) return;
      const key = e.key.toLowerCase();
      if (key === 'z' && !e.shiftKey) stepBack();
      else if (key === 'y' || (key === 'z' && e.shiftKey)) stepForward();
      else return;
      e.preventDefault();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  });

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

  const flowView = useReactFlow();
  const dialogs = useDialogs();
  /** The cards as drawn (their measured size), for keeping them apart. */
  const boxes = (): Box[] =>
    flowView.getNodes().map((n) => ({
      id: n.id,
      x: n.position.x,
      y: n.position.y,
      w: n.measured?.width ?? 230,
      h: n.measured?.height ?? 110,
    }));

  // Cards already piled up (an old layout, long lines): apart once drawn. The layout is
  // the canvas's only, not a change to save.
  const drawn = useNodesInitialized();
  const spreadDone = useRef(false);
  useEffect(() => {
    if (!drawn || spreadDone.current || !d) return;
    spreadDone.current = true;
    const now = boxes();
    if (anyOverlap(now)) setD({ ...d, layout: { ...(d.layout ?? {}), ...spread(now) } });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [drawn]);

  /** A card let go on others goes to the nearest free place. */
  const onNodeDragStop = (_: unknown, node: { id: string; position: { x: number; y: number } }) => {
    if (!d) return;
    const all = boxes();
    const me = all.find((b) => b.id === node.id);
    if (!me) return;
    const at = freeSpot({ ...me, x: node.position.x, y: node.position.y }, all);
    if (at.x !== Math.round(node.position.x) || at.y !== Math.round(node.position.y))
      change({ ...d, layout: { ...(d.layout ?? {}), [node.id]: [at.x, at.y] } });
  };

  /** Every card apart, on demand. */
  const tidy = () => {
    if (!d) return;
    change({ ...d, layout: { ...(d.layout ?? {}), ...spread(boxes()) } });
    requestAnimationFrame(() => void flowView.fitView({ duration: 300 }));
  };
  /**
   * A new, empty line: where asked (a double click on the canvas), else under the line it
   * follows or the one selected. `after`: the player's answer to that line leads to it. The
   * view goes to it, so it is seen at once.
   */
  const addLine = (opts: { at?: [number, number]; after?: string } = {}) => {
    if (!d) return;
    const id = freshId(d);
    const from = opts.after ?? selected;
    const near = from ? d.layout?.[from] : undefined;
    const wanted: [number, number] = opts.at ?? (near ? [near[0] + 40, near[1] + 200] : [0, 200 + Object.keys(d.nodes).length * 60]);
    const free = freeSpot({ id, x: wanted[0], y: wanted[1], w: 230, h: 110 }, boxes());
    const at: [number, number] = [free.x, free.y];
    let next: DialogueFile = { ...d, nodes: { ...d.nodes, [id]: { say: '' } }, layout: { ...(d.layout ?? {}), [id]: at } };
    if (opts.after && opts.after !== START) {
      const src = d.nodes[opts.after];
      next = { ...next, nodes: { ...next.nodes, [opts.after]: { ...src, end: false, choices: [...(src.choices ?? []), { match: [], to: id }] } } };
    }
    change(next);
    setSelected(id);
    setTab('edit');
    requestAnimationFrame(() => void flowView.setCenter(at[0] + 110, at[1] + 50, { zoom: Math.max(flowView.getZoom(), 0.8), duration: 300 }));
  };

  const saveWith = async (withNote?: string): Promise<boolean> => {
    if (!d) return false;
    if (blocking.length > 0) {
      setMessage({ text: blocking.map((b) => b.text).join(' '), bad: true });
      return false;
    }
    try {
      const r = await saveOver(dialogs, 'dialogues', name, { form: clean(d), note: (withNote ?? note).trim() || undefined }, version);
      if (!r) {
        setMessage({ text: t('conflict.kept'), bad: true });
        return false;
      }
      setVersion(r.version);
      setFrom('own');
      setDirty(false);
      setNote('');
      setMessage({ text: t('dialogue.savedVersionNpcsGame', { version: r.version }) });
      return true;
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
      return false;
    }
  };
  const save = () => void saveWith();
  // Always the latest, for the character that saves it with itself.
  const latest = useRef(saveWith);
  latest.current = saveWith;
  useEffect(() => {
    onSaveReady?.((n) => latest.current(n));
    return () => onSaveReady?.(null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  if (!d) return <section className="muted">{message ? message.text : t('common.loading')}</section>;

  return (
    <section className={onClose ? 'editor' : 'editor embedded'} aria-label={onClose ? undefined : name}>
      <header className="bar">
        {onClose && (
          <button type="button" onClick={onClose}>
            {t('dialogue.dialogues')}
          </button>
        )}
        {onClose ? <h1>{name}</h1> : <h2>{name}</h2>}
        {!bound && from === 'template' && <span className="tag">{t('common.template')}</span>}
        {version && <span className="tag mine">{t('common.version')} {version}</span>}
        {dirty && <span className="tag warn">{t('common.notSaved')}</span>}
        <div className="grow" />
        <button type="button" onClick={() => addLine()}>
          {t('dialogue.line')}
        </button>
        {!bound && onClose && (
          <>
        <input className="note" aria-label={t('editor.note')} placeholder={t('editor.note')} value={note} onChange={(e) => setNote(e.target.value)} />
        <button
          className="primary"
          disabled={!dirty || blocking.length > 0}
          title={blocking.length ? blocking.map((b) => b.text).join('\n') : ''}
          onClick={save}
        >
          {t('common.save')}
        </button>
          </>
        )}
      </header>
      {!bound && from === 'template' && (
        <div className="notice">
          {t('dialogue.dialogueTemplateShippedClient')}
        </div>
      )}
      <Notice message={message} onClose={() => setMessage(null)} />
      <div className="workspace">
        <div
          className="canvas"
          onDoubleClick={(e) => {
            // A double click on the empty canvas: a new line there.
            if (!(e.target as Element).classList?.contains('react-flow__pane')) return;
            const p = flowView.screenToFlowPosition({ x: e.clientX, y: e.clientY });
            addLine({ at: [Math.round(p.x), Math.round(p.y)] });
          }}
        >
          {/* Without a mouse: pick a line here, edit it in the panel beside. */}
          <label className="inline line-picker">
            {t('dialogue.goToLine')}
            <select
              value={selected ?? START}
              onChange={(e) => {
                setSelected(e.target.value);
                setTab('edit');
              }}
            >
              <option value={START}>{t('dialogue.startOption')}</option>
              {Object.entries(d.nodes).map(([k, node]) => (
                <option key={k} value={k}>
                  {k}
                  {node.say ? ` — ${node.say.slice(0, 40)}` : ''}
                </option>
              ))}
            </select>
          </label>
          <ReactFlow
            aria-label={t('dialogue.canvasLabel')}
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
            zoomOnDoubleClick={false}
            onNodeDragStop={onNodeDragStop}
            colorMode="dark"
          >
            <Background color="#2a2a3a" />
            <Controls />
            <Panel position="top-right" className="canvas-actions">
              <button type="button" disabled={!hist.current.past.length} aria-label={t('dialogue.undoLabel')} title="Ctrl+Z" onClick={stepBack}>
                ↶ {t('dialogue.undo')}
              </button>
              <button type="button" disabled={!hist.current.future.length} aria-label={t('dialogue.redoLabel')} title="Ctrl+Y" onClick={stepForward}>
                ↷ {t('dialogue.redo')}
              </button>
              <button type="button" onClick={tidy}>
                {t('dialogue.tidy')}
              </button>
              <button type="button" className="primary" onClick={() => addLine()}>
                {t('dialogue.line')}
              </button>
            </Panel>
          </ReactFlow>
          <div className="hint">
            {t('dialogue.dragBottomCardAnother')}
          </div>
        </div>
        <aside className="inspector">
          <Tabs<Tab>
            label={t('dialogue.inspector')}
            tabs={[
              ['edit', t('dialogue.settings')],
              ['try', t('dialogue.try')],
              ['translate', t('dialogue.translations')],
              ...(bound ? [] : ([['history', t('editor.versions')]] as [Tab, string][])),
            ]}
            value={tab}
            onChange={setTab}
          >
            {tab === 'edit' &&
              (selected && selected !== START && d.nodes[selected] ? (
                <LinePanel
                  d={d}
                  id={selected}
                  onChange={change}
                  onRename={setSelected}
                  onRemove={() => setSelected(null)}
                  onAddAfter={() => addLine({ after: selected })}
                  emotes={catalog?.emotes ?? []}
                />
              ) : (
                <StartPanel d={d} onChange={change} issues={issues.filter((i) => !i.node).map((i) => i.text)} occasions={catalog?.barkOccasions ?? []} />
              ))}
            {tab === 'try' && <TryPanel d={clean(d)} />}
            {tab === 'translate' && <TranslatePanel d={d} onChange={change} />}
            {tab === 'history' && (
              <History
                kind="dialogues"
                name={name}
                current={version}
                dirty={dirty}
                onRestored={async (v) => {
                  await load(v);
                  setMessage({ text: t('history.restored', { version: v }) });
                }}
              />
            )}
          </Tabs>
        </aside>
      </div>
    </section>
  );
}

function StartPanel({
  d,
  onChange,
  issues,
  occasions,
}: {
  d: DialogueFile;
  onChange: (d: DialogueFile) => void;
  issues: string[];
  occasions: DefinitionCatalog['barkOccasions'];
}) {
  const s = d.start;
  const set = (patch: Partial<DialogueFile['start']>) => onChange({ ...d, start: { ...s, ...patch } });
  const style = d.style ?? {};
  const setStyle = (patch: Partial<NonNullable<DialogueFile['style']>>) => onChange({ ...d, style: { ...style, ...patch } });
  return (
    <div className="form">
      <h2>{t('dialogue.opening')}</h2>
      {issues.map((t) => (
        <div key={t} className="issue">
          ⚠ {t}
        </div>
      ))}
      <label>
        {t('dialogue.dialogueOpensWhenPlayer')}
        <WordsInput value={s.match ?? []} placeholder={t('dialogue.helloHi')} onChange={(w) => set({ match: w })} />
        <small>{t('dialogue.wordsPhrasesSeparatedCommas')}</small>
      </label>
      <label>
        {t('dialogue.whenTheyAskTheir')}
        <input value={s.intent ?? ''} placeholder={t('dialogue.theyAskWork')} onChange={(e) => set({ intent: e.target.value || undefined })} />
        <small>{t('dialogue.languageModelRecognisesMeaning')}</small>
      </label>
      <label className="check">
        <input type="checkbox" checked={!!s.once} onChange={(e) => set({ once: e.target.checked || undefined })} /> {t('dialogue.onlyOncePerPlayer')}
      </label>
      <h2>{t('dialogue.waySpeaking')}</h2>
      <label>
        {t('dialogue.tone')}
        <input value={style.tone ?? ''} placeholder={t('dialogue.gruffButFair')} onChange={(e) => setStyle({ tone: e.target.value || undefined })} />
        <small>{t('dialogue.modelSpeaksWayDialogue')}</small>
      </label>
      <label>
        {t('dialogue.onlyLanguage')}
        <input value={style.language ?? ''} placeholder={t('dialogue.onlyLanguageHint')} onChange={(e) => setStyle({ language: e.target.value || undefined })} />
        <small>{t('dialogue.onlyLanguageHelp')}</small>
      </label>
      <Examples examples={style.examples ?? []} onChange={(examples) => setStyle({ examples })} />
      {occasions.map((occasion) => (
        <label key={occasion}>
          {label('bark', occasion)}
          <textarea
            rows={3}
            value={(d.barks?.[occasion] ?? []).join('\n')}
            onChange={(e) => onChange({ ...d, barks: { ...d.barks, [occasion]: e.target.value.split('\n') } })}
          />
        </label>
      ))}
      <small>{t('dialogue.barkHint')}</small>
      <details>
        <summary>{t('common.advanced')}</summary>
        <div className="field">
          <span className="label">{t('dialogue.openingConditions')}</span>
          <Conditions value={s.when ?? []} needs={['social']} example={t('dialogue.needSocial40Done')} onChange={(when) => set({ when })} />
          <small>{t('dialogue.allMustHoldE')}</small>
        </div>
      </details>
    </div>
  );
}

function Examples({ examples, onChange }: { examples: { player: string; npc: string }[]; onChange: (e: { player: string; npc: string }[]) => void }) {
  return (
    <div className="examples">
      <div className="label">{t('dialogue.exampleExchanges')}</div>
      {examples.map((x, i) => (
        <div key={i} className="example">
          <input value={x.player} placeholder={t('dialogue.playerSays')} onChange={(e) => onChange(examples.map((y, j) => (j === i ? { ...y, player: e.target.value } : y)))} />
          <input value={x.npc} placeholder={t('dialogue.npcAnswers')} onChange={(e) => onChange(examples.map((y, j) => (j === i ? { ...y, npc: e.target.value } : y)))} />
          <button className="icon" onClick={() => onChange(examples.filter((_, j) => j !== i))} title={t('common.remove')}>
            {t('common.text')}
          </button>
        </div>
      ))}
      <button onClick={() => onChange([...examples, { player: '', npc: '' }])}>{t('dialogue.example')}</button>
    </div>
  );
}

function LinePanel(props: {
  d: DialogueFile;
  id: string;
  onChange: (d: DialogueFile) => void;
  onRename: (id: string) => void;
  onRemove: () => void;
  /** A player's answer leading to a new line. */
  onAddAfter: () => void;
  /** The gestures of the game's wheel an NPC may play (the client's list). */
  emotes: DefinitionCatalog['emotes'];
}) {
  const { d, id } = props;
  const dialogs = useDialogs();
  const n = d.nodes[id];
  const set = (patch: Partial<NodeDef>) => props.onChange({ ...d, nodes: { ...d.nodes, [id]: { ...n, ...patch } } });
  const others = Object.keys(d.nodes);
  const byModel = n.llm !== undefined;
  const setChoice = (i: number, patch: Partial<Choice>) => set({ choices: (n.choices ?? []).map((c, j) => (j === i ? { ...c, ...patch } : c)) });
  const [newId, setNewId] = useState(id);
  useEffect(() => setNewId(id), [id]);

  return (
    <div className="form">
      <h2>{t('dialogue.lineTitle')}</h2>
      <div className="seg" role="group">
        <button type="button" aria-pressed={!byModel} className={!byModel ? 'on' : ''} onClick={() => set({ llm: undefined })}>
          {t('dialogue.exactText')}
        </button>
        <button type="button" aria-pressed={byModel} className={byModel ? 'on' : ''} onClick={() => set({ llm: n.llm ?? '' })}>
          {t('dialogue.letModelWord')}
        </button>
      </div>
      {byModel ? (
        <>
          <label>
            {t('dialogue.instructionModel')}
            <textarea value={n.llm} placeholder={t('dialogue.announceDishDay')} onChange={(e) => set({ llm: e.target.value })} />
            <small>{t('dialogue.whatMustSayNot')}</small>
          </label>
          <label>
            {t('dialogue.whatKnows')}
            <textarea
              value={(n.facts ?? []).join('\n')}
              placeholder={t('dialogue.dishDayRootStew')}
              onChange={(e) => set({ facts: e.target.value.split('\n') })}
            />
            <small>{t('dialogue.onePieceInformationPer')}</small>
          </label>
          <label>
            {t('dialogue.withoutModelSays')}
            <textarea value={n.say ?? ''} onChange={(e) => set({ say: e.target.value || undefined })} />
          </label>
        </>
      ) : (
        <label>
          {t('dialogue.npcSays')}
          <textarea value={n.say ?? ''} onChange={(e) => set({ say: e.target.value })} />
        </label>
      )}

      <h2>{t('dialogue.playerAnswers')}</h2>
      {(n.choices ?? []).map((c, i) => (
        <div key={i} className="choice">
          <label>
            {t('dialogue.ifTheySay')}
            <WordsInput value={c.match ?? []} placeholder={t('dialogue.yesOkay')} onChange={(w) => setChoice(i, { match: w })} />
          </label>
          <label>
            {t('dialogue.ifTheyMean')}
            <input value={c.intent ?? ''} placeholder={t('dialogue.theyAccept')} onChange={(e) => setChoice(i, { intent: e.target.value || undefined })} />
          </label>
          <label>
            {t('dialogue.thenGo')}
            <select value={c.to} onChange={(e) => setChoice(i, { to: e.target.value })}>
              {others.map((o) => (
                <option key={o} value={o}>
                  {o.replace(/_/g, ' ')}
                </option>
              ))}
            </select>
          </label>
          <details>
            <summary>{t('common.advanced')}</summary>
            <label>
              {t('dialogue.answerPossibleOnlyIf')}
              <WordsInput value={c.when ?? []} placeholder="has.loyal_customer" onChange={(w) => setChoice(i, { when: w })} />
            </label>
          </details>
          <button className="danger small" onClick={() => set({ choices: (n.choices ?? []).filter((_, j) => j !== i) })}>
            {t('dialogue.removeAnswer', { answer: answerLabel(c) })}
          </button>
        </div>
      ))}
      <div className="row-buttons">
        <button type="button" onClick={props.onAddAfter}>
          {t('dialogue.answerToNewLine')}
        </button>
        <button type="button" onClick={() => set({ end: false, choices: [...(n.choices ?? []), { match: [], to: id }] })}>
          {t('dialogue.answer')}
        </button>
      </div>

      <h2>{t('dialogue.ifAnswerMatchesNothing')}</h2>
      <select
        value={n.otherwise ? (n.otherwise.to ?? '__stay__') : '__leave__'}
        onChange={(e) => {
          const v = e.target.value;
          if (v === '__leave__') set({ otherwise: undefined });
          else set({ otherwise: { ...(n.otherwise ?? {}), to: v === '__stay__' ? undefined : v } });
        }}
      >
        <option value="__leave__">{t('dialogue.npcGoesBackNormal')}</option>
        <option value="__stay__">{t('dialogue.asksAgain')}</option>
        {others.map((o) => (
          <option key={o} value={o}>
            {t('dialogue.go', { line: o.replace(/_/g, ' ') })}
          </option>
        ))}
      </select>
      {n.otherwise && (
        <label>
          {t('dialogue.andSays')}
          <input value={n.otherwise.say ?? ''} placeholder={t('dialogue.iDidnTUnderstand')} onChange={(e) => set({ otherwise: { ...n.otherwise, say: e.target.value || undefined } })} />
        </label>
      )}

      <label className="check">
        <input type="checkbox" checked={!!n.end} onChange={(e) => set({ end: e.target.checked || undefined })} /> {t('dialogue.conversationEndsHere')}
      </label>

      <details>
        <summary>{t('common.advanced')}</summary>
        <label>
          {t('dialogue.id')}
          <div className="row">
            <input value={newId} onChange={(e) => setNewId(e.target.value.replace(/[^A-Za-z0-9_-]/g, '_'))} />
            <button
              disabled={!newId || newId === id || !!d.nodes[newId]}
              onClick={() => {
                props.onChange(renameNode(d, id, newId));
                props.onRename(newId);
              }}
            >
              {t('dialogue.rename')}
            </button>
          </div>
        </label>
        <label>
          {t('dialogue.emote')}
          <select value={n.emote ?? ''} onChange={(e) => set({ emote: e.target.value || undefined })}>
            <option value="">{t('dialogue.noEmote')}</option>
            {props.emotes.map((key) => (
              <option key={key} value={key}>
                {label('emote', key)}
              </option>
            ))}
          </select>
          <small>{t('dialogue.emoteHint')}</small>
        </label>
        <label>
          {t('dialogue.whatLineChangesNpc')}
          <textarea
            value={Object.entries(n.effects ?? {})
              .map(([k, v]) => `${k} = ${JSON.stringify(v)}`)
              .join('\n')}
            placeholder={t('dialogue.hasQuestTrue')}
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
          <small>{t('dialogue.oneFactPerLine')}</small>
        </label>
      </details>
      <button
        type="button"
        className="danger"
        onClick={() => {
          if (d.start.node === id) return void dialogs.alert({ title: t('dialogue.cannotDeleteLine'), body: t('dialogue.firstLineMakeDialogue') });
          props.onChange(removeNode(d, id));
          props.onRemove();
        }}
      >
        {t('dialogue.deleteLine')}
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
      <h2>{t('dialogue.tryWithoutStartingGame')}</h2>
      <label>
        {t('dialogue.whatPlayerSaysOne')}
        <textarea rows={5} value={lines} onChange={(e) => setLines(e.target.value)} />
      </label>
      <button className="primary" onClick={run}>
        {t('dialogue.play')}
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
                      <em>{t('dialogue.modelWouldWord')} {s.npc.brief.brief}</em>
                      {s.npc.say && <div className="muted small">{t('dialogue.withoutModel', { say: s.npc.say })}</div>}
                    </>
                  ) : (
                    s.npc.say
                  )}
                  {s.npc.ended && <div className="muted small">{t('dialogue.endConversation')}</div>}
                </div>
              ) : (
                <div className="bubble none">
                  {s.intents ? t('dialogue.noWordMatchesModel', { v1: s.intents.join(' », « ') }) : t('dialogue.dialogueDoesNotReact')}
                </div>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

