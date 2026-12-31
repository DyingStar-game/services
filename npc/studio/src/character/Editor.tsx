import { saveOver } from '../ui/saveOver';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { api, download, type ContentItem, type DefinitionCatalog, type MindCatalog, type Npc } from '../api';
import { checkDefinition, type DefinitionForm } from '../definition/model';
import { Actions, FixedTraits, Places, Schedule, Personality, Who } from '../definition/Sections';
import { Arc, Backstage, Dodges, Ties } from '../definition/Narration';
import { Knowledge } from '../definition/Knowledge';
import { useRights } from '../rights';
import DialogueEditor from '../dialogue/Editor';
import { blank, type DialogueFile } from '../dialogue/model';
import { explain, status as statusLabel } from '../labels';
import { BenchPanel } from '../mind/Bench';
import { Goals } from '../mind/Goals';
import { blankMind, checkMind, type MindForm } from '../mind/model';
import { Advanced } from '../mind/More';
import { Live } from './Live';
import { Unheard } from './Unheard';
import { movedBody, movedSituations } from '../lib/preview';
import { Talk } from './Talk';
import { Bench } from './Bench';
import { Needs, Traits } from '../mind/Needs';
import { Rules } from '../mind/Rules';
import { Tasks } from '../mind/Tasks';
import { t, tx, type Key } from '../i18n';
import { href } from '../router';
import { useDialogs } from '../ui/dialogs';
import { History } from '../ui/History';
import { Notice, type Message } from '../ui/Notice';
import { Tabs } from '../ui/Tabs';
import { useMode } from '../mode';
import { useUnsavedGuard } from '../ui/useUnsaved';
import { fileName, free, readFile, toFile, toTemplate, validName } from './model';

type Tab = 'who' | 'day' | 'behaviour' | 'dialogues' | 'talk' | 'live';
type MindTab = 'needs' | 'traits' | 'goals' | 'tasks' | 'rules' | 'advanced';
/** What the simple studio keeps of a mind: what it wants and who it is. */
const SIMPLE_MIND_TABS: MindTab[] = ['goals', 'traits'];
const MIND_TABS: [MindTab, Key][] = [
  ['goals', tx('mind.goals')],
  ['needs', tx('mind.needs')],
  ['traits', tx('mind.character')],
  ['tasks', tx('mind.tasks')],
  ['rules', tx('mind.rules')],
  ['advanced', tx('common.advanced')],
];

/** Its mind as edited here: whose it is, and whether it is its own yet. */
type MindState = {
  /** The mind it names (or is copied from). */
  from: string;
  form: MindForm;
  /** Its own copy: edited in place. Else a copy is made at the first save. */
  own: boolean;
  /** Who else plays it, when shared. */
  usedBy: string[];
};

/**
 * A character (`#/characters/<name>`): one definition and its own mind, edited as one, with
 * its dialogues. Who it is and its personality; its day (places, timetable, actions); its
 * behaviour (the mind: needs, character, goals, tasks, rules, with a test bench); its
 * dialogues. One Save keeps both; a shared mind becomes its own copy then.
 */
export default function CharacterEditor({ name, dialogue, onClose }: { name: string; dialogue?: string; onClose: () => void }) {
  const [d, setD] = useState<DefinitionForm | null>(null);
  const [version, setVersion] = useState<number | null>(null);
  /** A narrator's own version, that a lead has not published yet. */
  const [proposal, setProposal] = useState<{ comment: string | null } | null>(null);
  const rights = useRights();
  const [mind, setMind] = useState<MindState | null>(null);
  const [mindVersion, setMindVersion] = useState<number | null>(null);
  const [dirtyDef, setDirtyDef] = useState(false);
  const [dirtyMind, setDirtyMind] = useState(false);
  const [tab, setTab] = useState<Tab>(dialogue ? 'dialogues' : 'who');
  /** The dialogue open on the canvas of its Dialogues tab, and whether it has unsaved changes. */
  const [openDialogue, setOpenDialogue] = useState<string | null>(dialogue ?? null);
  const [dialogueDirty, setDialogueDirty] = useState(false);
  /** Bumped when a dialogue was changed behind the editor's back: it reads it again. */
  const [editorKey, setEditorKey] = useState(0);
  const [mindTab, setMindTab] = useState<MindTab>('goals');
  const advanced = useMode() === 'advanced';
  /** The mind's tab shown: the simple studio has two. */
  const mt: MindTab = advanced || SIMPLE_MIND_TABS.includes(mindTab) ? mindTab : 'goals';
  const [note, setNote] = useState('');
  const [history, setHistory] = useState(false);
  const [message, setMessage] = useState<Message>(null);
  const [catalog, setCatalog] = useState<DefinitionCatalog | null>(null);
  const [mindCatalog, setMindCatalog] = useState<MindCatalog | null>(null);
  const [minds, setMinds] = useState<ContentItem[]>([]);
  const [missing, setMissing] = useState<string | null>(null);
  /** Its dialogues taken out: deleted once it is saved without them. */
  const [dropped, setDropped] = useState<string[]>([]);
  const dialogs = useDialogs();
  const fileInput = useRef<HTMLInputElement>(null);
  const dirty = dirtyDef || dirtyMind;
  useUnsavedGuard(dirty);
  /** The open dialogue's own way to save (it is saved with the character, one Save). */
  const dialogueSave = useRef<((note?: string) => Promise<boolean>) | null>(null);

  const load = useCallback(async () => {
    try {
      const [r, all] = await Promise.all([api.get<DefinitionForm>('definitions', name), api.content('minds')]);
      if (!r.form) throw new Error(t('character.unreadable'));
      setD(r.form);
      setVersion(r.version);
      setProposal(r.proposal ?? null);
      setMinds(all.items);
      setDirtyDef(false);
      setDirtyMind(false);
      if (r.form.mind) {
        const m = await api.get<MindForm>('minds', r.form.mind);
        const item = all.items.find((i) => i.name === r.form!.mind);
        const others = (item?.usedBy ?? []).filter((u) => u !== `definition ${r.form!.name}`);
        setMind(m.form ? { from: r.form.mind, form: m.form, own: !!item && !item.template && others.length === 0, usedBy: others } : null);
        setMindVersion(m.version);
      } else {
        setMind(null);
        setMindVersion(null);
      }
    } catch (e) {
      setMissing(explain(e));
    }
  }, [name]);

  useEffect(() => {
    void load();
    api.definitionCatalog().then(setCatalog, () => {});
    api.mindCatalog().then(setMindCatalog, () => {});
  }, [load]);

  const [modelOn, setModelOn] = useState<boolean | undefined>(undefined);
  useEffect(() => {
    api.status().then((s) => setModelOn(!!s.model), () => {});
  }, []);
  const issues = useMemo(
    () => [...(d ? checkDefinition(d, { modelOn, dialogues: catalog?.dialogues }) : []), ...(mind ? checkMind(mind.form) : [])],
    [d, mind, modelOn, catalog],
  );
  const blocking = issues.filter((i) => i.blocking);

  if (!d)
    return (
      <section>
        <a href={href({ page: 'npcs' })}>{t('character.back')}</a>
        <p className="muted" role={missing ? 'alert' : 'status'}>
          {missing ?? t('common.loading')}
        </p>
      </section>
    );

  // Its own dialogues, then those its behaviour names; one of them on the canvas.
  const mindDialogues = (mind?.form.dialogues ?? []).filter((id) => !(d.dialogues ?? []).includes(id));
  const allDialogues = [...(d.dialogues ?? []), ...mindDialogues];
  const shownDialogue = openDialogue && allDialogues.includes(openDialogue) ? openDialogue : (allDialogues[0] ?? null);

  const set = (patch: Partial<DefinitionForm>) => {
    setD({ ...d, ...patch });
    setDirtyDef(true);
  };
  const changeMind = (form: MindForm) => {
    if (!mind) return;
    setMind({ ...mind, form });
    setDirtyMind(true);
  };

  const save = async () => {
    try {
      // The dialogue on its canvas goes with it: one Save for the whole character.
      if (dialogueDirty && dialogueSave.current && !(await dialogueSave.current(note.trim() || undefined))) {
        setMessage({ text: t('character.dialogueNotValid'), bad: true });
        return;
      }
      let mindName = d.mind;
      if (mind && dirtyMind) {
        // The situations kept on the bench, replayed: a change that moves a choice is said first.
        const moved = await movedSituations(d.mind, mind.form);
        if (moved.length && !(await dialogs.confirm({ title: t('preview.title'), body: movedBody(moved), confirm: t('preview.save') }))) return;
        // A shared mind is left as it is: this character gets its own copy.
        mindName = mind.own ? mind.from : free(name, minds.map((m) => m.name));
        // Its own mind over the version read; a copy under a free name, over none.
        const kept = await saveOver(dialogs, 'minds', mindName, { form: mind.form, note: note.trim() || undefined }, mind.own ? mindVersion : null);
        if (!kept) return setMessage({ text: t('conflict.kept'), bad: true });
        setMindVersion(kept.version);
      }
      const next = { ...d, mind: mindName };
      if (!next.mind) delete next.mind;
      if (dirtyDef || next.mind !== d.mind) {
        const r = await saveOver(dialogs, 'definitions', name, { form: next, note: note.trim() || undefined }, version);
        if (!r) return setMessage({ text: t('conflict.kept'), bad: true });
        setVersion(r.version);
      }
      setNote('');
      // Its dialogues taken out are its own: they go, now that it no longer names them.
      for (const id of dropped) await api.remove('dialogues', id).catch(() => undefined);
      setDropped([]);
      await load();
      setMessage({ text: rights.publishes ? t('character.saved') : t('proposals.sent') });
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };

  /** A basic behaviour (hunger, curiosity, eat, wander), its own once saved. */
  const giveMind = () => {
    setMind({ from: name, form: blankMind(), own: false, usedBy: [] });
    setDirtyMind(true);
  };

  /** The dialogue on the canvas may close: nothing unsaved in it, or the owner lets it go. */
  const leaveDialogue = async () => {
    if (!dialogueDirty) return true;
    const ok = await dialogs.confirm({ title: t('editor.leaveTitle'), body: t('editor.leaveBody'), confirm: t('editor.leave'), danger: true });
    if (ok) setDialogueDirty(false);
    return ok;
  };
  const switchTab = async (next: Tab) => {
    if (tab === 'dialogues' && next !== 'dialogues' && !(await leaveDialogue())) return;
    setTab(next);
  };
  const pickDialogue = async (id: string) => {
    if (id === shownDialogue || !(await leaveDialogue())) return;
    setOpenDialogue(id);
  };

  const dropDialogue = async (id: string) => {
    const ok = await dialogs.confirm({ title: t('character.deleteDialogueTitle', { id }), body: t('character.deleteDialogueBody'), confirm: t('common.delete'), danger: true });
    if (!ok) return;
    if (id === shownDialogue) setDialogueDirty(false);
    setDropped((x) => [...x, id]);
    set({ dialogues: (d.dialogues ?? []).filter((x) => x !== id) });
  };

  /** Its name, and its NPC's in game: asked of the gateway, which keeps the former ones. */
  const renameIt = async () => {
    const two = (v: string) => v.trim().split(/\s+/).length >= 2;
    const next = await dialogs.prompt({
      title: t('character.renameTitle'),
      label: t('definition.nameGame'),
      value: d.name,
      confirm: t('definition.rename'),
      validate: (v) => (!two(v) ? t('characters.nameFirstLast') : null),
    });
    if (!next || next.trim() === d.name) return;
    try {
      const r = await api.renameCharacter(name, next.trim());
      setD({ ...d, name: r.name });
      setMessage({ text: r.npc ? t('character.renamedInGame', { name: r.name }) : t('character.renamed', { name: r.name }) });
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };

  const dropMind = async () => {
    const ok = await dialogs.confirm({ title: t('character.dropMindTitle'), body: t('character.dropMindBody'), confirm: t('character.dropMind'), danger: true });
    if (!ok) return;
    setMind(null);
    setDirtyMind(false);
    set({ mind: undefined });
  };

  const newDialogue = async () => {
    if (!(await leaveDialogue())) return;
    const taken = catalog?.dialogues ?? [];
    const title = await dialogs.prompt({
      title: t('character.newDialogueTitle'),
      label: t('library.nameLabel'),
      value: free(`${name}_dialogue`, taken),
      confirm: t('character.create'),
      validate: (v) => (taken.includes(v.trim()) ? t('library.nameAlreadyTaken') : null),
    });
    if (!title?.trim()) return;
    // Named as its author likes; kept under a name files and conditions take.
    const id = validName(title.trim()) ? title.trim() : free(fileName(title), taken);
    try {
      await api.save('dialogues', id, { form: blank(id), note: t('character.dialogueFor', { name: d.name }) });
      setCatalog((c) => (c ? { ...c, dialogues: [...c.dialogues, id] } : c));
      set({ dialogues: [...(d.dialogues ?? []), id] });
      setOpenDialogue(id);
      setMessage({ text: t('character.dialogueCreated', { id }) });
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };

  /** Its dialogues, as saved. */
  const written = async () => {
    const forms = await Promise.all(allDialogues.map((id) => api.get<DialogueFile>('dialogues', id).then((r) => r.form)));
    return forms.filter((f): f is DialogueFile => !!f);
  };

  const exportIt = async () => {
    try {
      download(`${name}.json`, JSON.stringify(toFile(d, mind?.form ?? null, await written()), null, 2));
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };

  /** A file of this character, changed elsewhere, taken back: its dialogues are kept at once, the rest once saved. */
  const takeBack = async (file: File) => {
    try {
      const f = readFile(await file.text());
      if (dialogueDirty && !(await leaveDialogue())) return;
      const body = t('character.takeBackBody', { from: f.definition.name, name: d.name });
      if (!(await dialogs.confirm({ title: t('character.takeBack'), body, confirm: t('character.takeBackConfirm') }))) return;
      const known = (await api.content('dialogues')).items;
      const ids = new Map<string, string>();
      for (const x of f.dialogues ?? []) {
        // Its own under their name; somebody else's stays theirs.
        const own = (d.dialogues ?? []).includes(x.id) && !known.some((k) => k.name === x.id && k.usedBy.some((u) => u !== `definition ${d.name}`));
        const id = own ? x.id : free(x.id, [...known.map((k) => k.name), ...ids.values()]);
        ids.set(x.id, id);
        await api.save('dialogues', id, { form: { ...x, id }, note: t('character.fromFile', { file: file.name }) });
      }
      const rename = (l?: string[]) => l?.map((x) => ids.get(x) ?? x);
      set({ ...f.definition, name: d.name, npc: d.npc, count: d.count, mind: d.mind, dialogues: rename(f.definition.dialogues) });
      if (f.mind) {
        setMind(mind ? { ...mind, form: { ...f.mind, dialogues: rename(f.mind.dialogues) } } : { from: name, form: { ...f.mind, dialogues: rename(f.mind.dialogues) }, own: false, usedBy: [] });
        setDirtyMind(true);
      }
      setEditorKey((k) => k + 1);
      setNote(t('character.fromFile', { file: file.name }));
      setMessage({ text: t('character.takenBack') });
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };

  const saveAsTemplate = async () => {
    const existing = (await api.content('templates').catch(() => ({ items: [] as ContentItem[] }))).items.map((i) => i.name);
    const tpl = await dialogs.prompt({
      title: t('character.asTemplateTitle'),
      body: dirty ? t('character.asTemplateUnsaved') : t('character.asTemplateBody'),
      label: t('library.nameLabel'),
      value: free(name, existing),
      confirm: t('character.asTemplate'),
      validate: (v) => (!validName(v) ? t('library.nameContainsCharactersNot') : existing.includes(v) ? t('library.nameAlreadyTaken') : null),
    });
    if (!tpl) return;
    try {
      const form = toTemplate(d.name, d, mind?.form ?? null, await written());
      await api.save('templates', tpl, { form, note: t('character.templateFrom', { name: d.name }) });
      setMessage({ text: t('character.templateSaved', { name: tpl }) });
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };


  return (
    <section className="editor character" aria-labelledby="character-title">
      <header className="bar">
        <button type="button" onClick={onClose}>
          {t('character.back')}
        </button>
        <h1 id="character-title">{d.name}</h1>
        <span className="tag">{name}</span>
        {(dirty || dialogueDirty) && <span className="tag warn">{t('common.notSaved')}</span>}
        <div className="grow" />
        <button type="button" onClick={() => void exportIt()}>
          {t('character.export')}
        </button>
        <button type="button" onClick={() => fileInput.current?.click()}>
          {t('character.takeBack')}
        </button>
        <input
          ref={fileInput}
          type="file"
          accept=".json"
          hidden
          aria-label={t('character.takeBack')}
          onChange={(e) => {
            const f = e.target.files?.[0];
            e.target.value = '';
            if (f) void takeBack(f);
          }}
        />
        <button type="button" onClick={() => void saveAsTemplate()}>
          {t('character.asTemplate')}
        </button>
        <button type="button" aria-expanded={history} onClick={() => setHistory((h) => !h)}>
          {history ? t('editor.hideVersions') : t('editor.versions')}
        </button>
        <input className="note" aria-label={t('editor.note')} placeholder={t('editor.note')} value={note} onChange={(e) => setNote(e.target.value)} />
        <button type="button" className="primary" disabled={!(dirty || dialogueDirty) || blocking.length > 0} title={blocking.map((b) => b.text).join('\n')} onClick={() => void save()}>
          {rights.publishes ? t('common.save') : t('proposals.propose')}
        </button>
      </header>
      <Notice message={message} onClose={() => setMessage(null)} />
      {proposal && (
        <p className={`notice ${proposal.comment ? 'bad' : ''}`} role="note">
          {proposal.comment ? t('proposals.toChange', { comment: proposal.comment }) : t('proposals.waiting')}
        </p>
      )}
      {history && (
        <div className="panel wide">
          <History
            kind="definitions"
            name={name}
            current={version}
            dirty={dirty}
            onRestored={async (v) => {
              await load();
              setMessage({ text: t('history.restored', { version: v }) });
            }}
          />
          {mind?.own && (
            <>
              <h3>{t('character.mindVersions')}</h3>
              <History
                kind="minds"
                name={mind.from}
                current={mindVersion}
                dirty={dirty}
                onRestored={async (v) => {
                  await load();
                  setMessage({ text: t('history.restored', { version: v }) });
                }}
              />
            </>
          )}
        </div>
      )}
      {issues.length > 0 && (
        <ul className="issues" aria-label={t('character.issues')}>
          {issues.map((i, k) => (
            <li key={k} className="issue">
              ⚠ {'where' in i && i.where ? `${String(i.where)} : ` : ''}
              {i.text}
            </li>
          ))}
        </ul>
      )}
      <Tabs<Tab>
        label={t('character.parts')}
        tabs={[
          ['who', t('character.tabWho')],
          ['day', t('character.tabDay')],
          ['behaviour', t('character.tabBehaviour') + (dirtyMind ? ' ●' : '')],
          ['dialogues', t('character.tabDialogues') + (dialogueDirty ? ' ●' : '')],
          ['talk', t('talk.tab')],
          ...(rights.oversees ? ([['live', t('live.tab')]] as [Tab, string][]) : []),
        ]}
        value={tab}
        onChange={(k) => void switchTab(k)}
      >
        {tab === 'who' && (
          <div className="sheet definition">
            <Who d={d} name="fixed" onRename={rights.publishes ? () => void renameIt() : undefined} />
            <ItsNpcs name={name} />
            <Personality d={d} set={set} catalog={catalog} />
            {d.llm && <Knowledge value={(d.llm.knowledge as string[] | undefined) ?? []} onChange={(knowledge) => set({ llm: { ...d.llm, knowledge } })} />}
            <Ties value={d.ties ?? []} onChange={(ties) => set({ ties })} />
            <Dodges value={d.dodges ?? []} dialogues={allDialogues} onChange={(dodges) => set({ dodges })} />
            <Arc value={d.arc ?? []} dialogues={allDialogues} secrets={d.dodges?.flatMap((x) => (x.reveal ? [x.reveal.id] : []))} onChange={(arc) => set({ arc })} />
            <Backstage value={d.backstage} onChange={(backstage) => set({ backstage })} />
          </div>
        )}
        {tab === 'day' && (
          <div className="sheet definition">
            <Places d={d} set={set} catalog={catalog} />
            <Schedule d={d} set={set} catalog={catalog} />
            {advanced && <Actions d={d} set={set} catalog={catalog} />}
          </div>
        )}
        {tab === 'behaviour' &&
          (mind ? (
            <div className="workspace">
              <div className="sheet">
                {!mind.own && (
                  <p className="notice" role="note">
                    {mind.usedBy.length
                      ? t('character.sharedMind', { mind: mind.from, by: mind.usedBy.join(', ') })
                      : t('character.copiedMind', { mind: mind.from })}
                  </p>
                )}
                <Tabs<MindTab> label={t('mind.sections')} tabs={MIND_TABS.filter(([k]) => advanced || SIMPLE_MIND_TABS.includes(k)).map(([k, l]) => [k, t(l)])} value={mt} onChange={setMindTab}>
                  {mt === 'needs' && <Needs m={mind.form} onChange={changeMind} />}
                  {mt === 'traits' && (
                    <>
                      <Traits m={mind.form} onChange={changeMind} />
                      <section className="card-edit">
                        <h2>{t('character.ownTraits')}</h2>
                        <p className="muted small">{t('character.ownTraitsHint')}</p>
                        <FixedTraits d={d} set={set} traits={Object.keys(mind.form.traits ?? {})} />
                      </section>
                    </>
                  )}
                  {mt === 'goals' && <Goals m={mind.form} onChange={changeMind} catalog={mindCatalog} tasks={Object.keys(mind.form.tasks ?? {})} />}
                  {mt === 'tasks' && <Tasks m={mind.form} onChange={changeMind} catalog={mindCatalog} />}
                  {mt === 'rules' && <Rules m={mind.form} onChange={changeMind} />}
                  {mt === 'advanced' && (
                    <>
                      <Advanced m={mind.form} onChange={changeMind} />
                      <button type="button" className="danger" onClick={() => void dropMind()}>
                        {t('character.dropMind')}
                      </button>
                    </>
                  )}
                </Tabs>
              </div>
              <aside className="inspector bench">
                <BenchPanel m={mind.form} name={mind.own ? mind.from : undefined} broken={checkMind(mind.form).some((i) => i.blocking)} />
              </aside>
            </div>
          ) : (
            <div className="panel">
              <p>{t('character.noMind')}</p>
              <button type="button" className="primary" onClick={giveMind}>
                {t('character.giveMind')}
              </button>
            </div>
          ))}
        {tab === 'talk' && (
          <>
            <Talk d={d} />
            <Bench d={d} catalog={catalog} />
          </>
        )}
        {tab === 'live' && <Live name={name} />}
        {tab === 'dialogues' && (
          <div className="character-dialogues">
            <p className="muted small">{t('character.dialoguesHint')}</p>
            <div className="dialogue-picker" role="group" aria-label={t('character.tabDialogues')}>
              {allDialogues.map((id) => (
                <button
                  key={id}
                  type="button"
                  aria-pressed={id === shownDialogue}
                  className={id === shownDialogue ? 'on' : ''}
                  onClick={() => void pickDialogue(id)}
                >
                  {id}
                  {mindDialogues.includes(id) && <span className="muted small"> {t('character.viaMind')}</span>}
                </button>
              ))}
              <button type="button" className="primary" onClick={() => void newDialogue()}>
                {t('character.newDialogue')}
              </button>
              <div className="grow" />
              {shownDialogue && (d.dialogues ?? []).includes(shownDialogue) && (
                <button type="button" className="danger small" aria-label={t('character.deleteDialogueOf', { id: shownDialogue })} onClick={() => void dropDialogue(shownDialogue)}>
                  {t('character.deleteDialogue')}
                </button>
              )}
            </div>
            {dirtyDef && <p className="muted small">{t('character.saveToKeep')}</p>}
            {shownDialogue ? (
              <DialogueEditor key={`${shownDialogue}:${editorKey}`} name={shownDialogue} fresh={null} onDirty={setDialogueDirty} onSaveReady={(f) => (dialogueSave.current = f)} />
            ) : (
              <p className="muted">{t('character.noDialogue')}</p>
            )}
            {rights.oversees && allDialogues.length > 0 && <Unheard name={name} dialogues={allDialogues} dirty={dialogueDirty} onChanged={() => setEditorKey((k) => k + 1)} />}
          </div>
        )}
      </Tabs>
    </section>
  );
}

/**
 * The NPCs played as this character (kept under its key, `name`): a character is what an
 * NPC is made of, its NPCs are the ones in game (`Mes PNJ`).
 */
function ItsNpcs({ name }: { name: string }) {
  const [npcs, setNpcs] = useState<Npc[] | null>(null);
  const { oversees, manages } = useRights();
  useEffect(() => {
    let stop = false;
    const read = () => api.npcs().then((r) => !stop && setNpcs(r.items.filter((n) => n.definition === name)), () => !stop && setNpcs([]));
    void read();
    const every = setInterval(read, 5000);
    return () => {
      stop = true;
      clearInterval(every);
    };
  }, [name]);
  return (
    <section className="card-edit" aria-labelledby="its-npcs">
      <h2 id="its-npcs">{t('character.itsNpcs')}</h2>
      {npcs === null ? (
        <p className="muted small">{t('common.loading')}</p>
      ) : npcs.length === 0 ? (
        <p className="muted small">{t('character.noNpcYet')}</p>
      ) : (
        <ul className="its-npcs">
          {npcs.map((n) => (
            <li key={n.id}>
              {oversees ? <a href={href({ page: 'npc', id: n.id })}>{n.name}</a> : n.name}{' '}
              <span className="muted small">{n.playing ? statusLabel(n.status) : n.paused ? t('hub.pausedNow') : t('hub.outGame')}</span>{' '}
              <label className="check inline">
                <input
                  type="checkbox"
                  checked={!n.paused}
                  disabled={!manages}
                  onChange={async (e) => {
                    const on = e.target.checked;
                    const r = await (on ? api.resume(n.id) : api.pause(n.id)).catch(() => null);
                    if (r) setNpcs((all) => (all ?? []).map((x) => (x.id === r.id ? r : x)));
                  }}
                />{' '}
                {t('character.active')}
              </label>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
