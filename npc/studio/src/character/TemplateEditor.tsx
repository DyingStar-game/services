import { saveOver } from '../ui/saveOver';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { api, type DefinitionCatalog, type MindCatalog } from '../api';
import { checkDefinition, type DefinitionForm } from '../definition/model';
import { Actions, FixedTraits, Places, Schedule, Personality } from '../definition/Sections';
import DialogueEditor from '../dialogue/Editor';
import { blank, type DialogueFile } from '../dialogue/model';
import { explain } from '../labels';
import { BenchPanel } from '../mind/Bench';
import { Goals } from '../mind/Goals';
import { blankMind, checkMind, type MindForm } from '../mind/model';
import { Advanced } from '../mind/More';
import { Needs, Traits } from '../mind/Needs';
import { Rules } from '../mind/Rules';
import { Tasks } from '../mind/Tasks';
import { t, tx, type Key } from '../i18n';
import { href } from '../router';
import { useDialogs } from '../ui/dialogs';
import { History } from '../ui/History';
import { Notice, type Message } from '../ui/Notice';
import { Tabs } from '../ui/Tabs';
import { useUnsavedGuard } from '../ui/useUnsaved';
import { validName, type TemplateForm } from './model';

type Tab = 'who' | 'day' | 'behaviour' | 'dialogues';
type MindTab = 'needs' | 'traits' | 'goals' | 'tasks' | 'rules' | 'advanced';
const MIND_TABS: [MindTab, Key][] = [
  ['goals', tx('mind.goals')],
  ['needs', tx('mind.needs')],
  ['traits', tx('mind.character')],
  ['tasks', tx('mind.tasks')],
  ['rules', tx('mind.rules')],
  ['advanced', tx('common.advanced')],
];

/**
 * A template (`#/templates/<name>`), edited in place: its title, its definition, its mind
 * and its dialogues, as in a character, all kept in the template and saved as one. A
 * shipped template saved here becomes the owner's version of it; the characters already
 * made from it keep their own copies.
 */
export default function TemplateEditor({ name, onClose }: { name: string; onClose: () => void }) {
  const [form, setForm] = useState<TemplateForm | null>(null);
  const [from, setFrom] = useState<'own' | 'template' | 'new'>('own');
  const [version, setVersion] = useState<number | null>(null);
  const [dirty, setDirty] = useState(false);
  const [tab, setTab] = useState<Tab>('who');
  const [mindTab, setMindTab] = useState<MindTab>('goals');
  const [openDialogue, setOpenDialogue] = useState<string | null>(null);
  const [note, setNote] = useState('');
  const [history, setHistory] = useState(false);
  const [message, setMessage] = useState<Message>(null);
  const [missing, setMissing] = useState<string | null>(null);
  const [catalog, setCatalog] = useState<DefinitionCatalog | null>(null);
  const [mindCatalog, setMindCatalog] = useState<MindCatalog | null>(null);
  const dialogs = useDialogs();
  useUnsavedGuard(dirty);

  const load = useCallback(
    async (v?: number) => {
      try {
        const r = await api.get<TemplateForm>('templates', name, v);
        if (!r.form) throw new Error(t('template.unreadable'));
        setForm(r.form);
        setFrom(r.from);
        setVersion(r.version);
        setDirty(false);
      } catch (e) {
        setMissing(explain(e));
      }
    },
    [name],
  );
  useEffect(() => {
    void load();
    api.definitionCatalog().then(setCatalog, () => {});
    api.mindCatalog().then(setMindCatalog, () => {});
  }, [load]);

  const issues = useMemo(
    () => (form ? [...checkDefinition(form.definition), ...(form.mind ? checkMind(form.mind) : [])] : []),
    [form],
  );
  const blocking = issues.filter((i) => i.blocking);

  if (!form)
    return (
      <section>
        <a href={href({ page: 'templates' })}>{t('template.back')}</a>
        <p className="muted" role={missing ? 'alert' : 'status'}>
          {missing ?? t('common.loading')}
        </p>
      </section>
    );

  const d = form.definition;
  const mind = form.mind ?? null;
  const dialogues = form.dialogues ?? [];
  const shownDialogue = dialogues.find((x) => x.id === openDialogue) ?? dialogues[0] ?? null;

  const edit = (patch: Partial<TemplateForm>, edited = true) => {
    setForm({ ...form, ...patch });
    if (edited) setDirty(true);
  };
  const set = (patch: Partial<DefinitionForm>) => edit({ definition: { ...d, ...patch } });
  const changeMind = (m: MindForm) => edit({ mind: m });

  const giveMind = () => edit({ mind: blankMind() });
  const dropMind = async () => {
    const ok = await dialogs.confirm({ title: t('character.dropMindTitle'), body: t('character.dropMindBody'), confirm: t('character.dropMind'), danger: true });
    if (ok) edit({ mind: null });
  };

  const newDialogue = async () => {
    const taken = dialogues.map((x) => x.id);
    let wanted = `${name}_dialogue`;
    for (let i = 2; taken.includes(wanted); i++) wanted = `${name}_dialogue_${i}`;
    const id = await dialogs.prompt({
      title: t('character.newDialogueTitle'),
      label: t('library.nameLabel'),
      value: wanted,
      confirm: t('character.create'),
      validate: (v) => (!validName(v) ? t('library.nameContainsCharactersNot') : taken.includes(v) ? t('library.nameAlreadyTaken') : null),
    });
    if (!id) return;
    edit({ dialogues: [...dialogues, blank(id)], definition: { ...d, dialogues: [...(d.dialogues ?? []), id] } });
    setOpenDialogue(id);
  };
  const dropDialogue = async (id: string) => {
    const ok = await dialogs.confirm({ title: t('character.deleteDialogueTitle', { id }), body: t('template.deleteDialogueBody'), confirm: t('common.delete'), danger: true });
    if (!ok) return;
    const without = (list?: string[]) => list?.filter((x) => x !== id);
    edit({
      dialogues: dialogues.filter((x) => x.id !== id),
      definition: { ...d, dialogues: without(d.dialogues) },
      mind: mind ? { ...mind, dialogues: without(mind.dialogues) } : mind,
    });
  };
  const changeDialogue = (next: DialogueFile, edited: boolean) =>
    edit({ dialogues: dialogues.map((x) => (x.id === next.id ? next : x)) }, edited);

  const save = async () => {
    try {
      const r = await saveOver(dialogs, 'templates', name, { form, note: note.trim() || undefined }, version);
      if (!r) return setMessage({ text: t('conflict.kept'), bad: true });
      setVersion(r.version);
      setFrom('own');
      setDirty(false);
      setNote('');
      setMessage({ text: t('template.saved', { version: r.version }) });
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };

  return (
    <section className="editor character" aria-labelledby="template-title">
      <header className="bar">
        <button type="button" onClick={onClose}>
          {t('template.back')}
        </button>
        <h1 id="template-title">{form.title || name}</h1>
        <span className={`tag ${from === 'template' ? '' : 'mine'}`}>{from === 'template' ? t('character.shipped') : t('character.yours')}</span>
        {dirty && <span className="tag warn">{t('common.notSaved')}</span>}
        <div className="grow" />
        {from !== 'template' && (
          <button type="button" aria-expanded={history} onClick={() => setHistory((h) => !h)}>
            {history ? t('editor.hideVersions') : t('editor.versions')}
          </button>
        )}
        <input className="note" aria-label={t('editor.note')} placeholder={t('editor.note')} value={note} onChange={(e) => setNote(e.target.value)} />
        <button type="button" className="primary" disabled={!dirty || blocking.length > 0} title={blocking.map((b) => b.text).join('\n')} onClick={() => void save()}>
          {t('common.save')}
        </button>
      </header>
      <Notice message={message} onClose={() => setMessage(null)} />
      {from === 'template' && (
        <p className="notice" role="note">
          {t('template.shippedNote')}
        </p>
      )}
      {history && from !== 'template' && (
        <div className="panel wide">
          <History
            kind="templates"
            name={name}
            current={version}
            dirty={dirty}
            onRestored={async (v) => {
              await load();
              setMessage({ text: t('history.restored', { version: v }) });
            }}
          />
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
          ['behaviour', t('character.tabBehaviour')],
          ['dialogues', t('character.tabDialogues')],
        ]}
        value={tab}
        onChange={setTab}
      >
        {tab === 'who' && (
          <div className="sheet definition">
            <section className="card-edit">
              <h2>{t('template.about')}</h2>
              <label>
                {t('template.titleLabel')}
                <input value={form.title ?? ''} onChange={(e) => edit({ title: e.target.value || undefined })} />
              </label>
              <label>
                {t('template.descriptionLabel')}
                <textarea rows={2} value={form.description ?? ''} onChange={(e) => edit({ description: e.target.value || undefined })} />
              </label>
            </section>
            <Personality d={d} set={set} catalog={catalog} />
          </div>
        )}
        {tab === 'day' && (
          <div className="sheet definition">
            <Places d={d} set={set} catalog={catalog} />
            <Schedule d={d} set={set} catalog={catalog} />
            <Actions d={d} set={set} catalog={catalog} />
          </div>
        )}
        {tab === 'behaviour' &&
          (mind ? (
            <div className="workspace">
              <div className="sheet">
                <Tabs<MindTab> label={t('mind.sections')} tabs={MIND_TABS.map(([k, l]) => [k, t(l)])} value={mindTab} onChange={setMindTab}>
                  {mindTab === 'needs' && <Needs m={mind} onChange={changeMind} />}
                  {mindTab === 'traits' && (
                    <>
                      <Traits m={mind} onChange={changeMind} />
                      <section className="card-edit">
                        <h2>{t('character.ownTraits')}</h2>
                        <p className="muted small">{t('character.ownTraitsHint')}</p>
                        <FixedTraits d={d} set={set} traits={Object.keys(mind.traits ?? {})} />
                      </section>
                    </>
                  )}
                  {mindTab === 'goals' && <Goals m={mind} onChange={changeMind} catalog={mindCatalog} tasks={Object.keys(mind.tasks ?? {})} />}
                  {mindTab === 'tasks' && <Tasks m={mind} onChange={changeMind} catalog={mindCatalog} />}
                  {mindTab === 'rules' && <Rules m={mind} onChange={changeMind} />}
                  {mindTab === 'advanced' && (
                    <>
                      <Advanced m={mind} onChange={changeMind} />
                      <button type="button" className="danger" onClick={() => void dropMind()}>
                        {t('character.dropMind')}
                      </button>
                    </>
                  )}
                </Tabs>
              </div>
              <aside className="inspector bench">
                <BenchPanel m={mind} broken={checkMind(mind).some((i) => i.blocking)} />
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
        {tab === 'dialogues' && (
          <div className="character-dialogues">
            <p className="muted small">{t('template.dialoguesHint')}</p>
            <div className="dialogue-picker" role="group" aria-label={t('character.tabDialogues')}>
              {dialogues.map((x) => (
                <button
                  key={x.id}
                  type="button"
                  aria-pressed={x.id === shownDialogue?.id}
                  className={x.id === shownDialogue?.id ? 'on' : ''}
                  onClick={() => setOpenDialogue(x.id)}
                >
                  {x.id}
                </button>
              ))}
              <button type="button" className="primary" onClick={() => void newDialogue()}>
                {t('character.newDialogue')}
              </button>
              <div className="grow" />
              {shownDialogue && (
                <button type="button" className="danger small" aria-label={t('character.deleteDialogueOf', { id: shownDialogue.id })} onClick={() => void dropDialogue(shownDialogue.id)}>
                  {t('character.deleteDialogue')}
                </button>
              )}
            </div>
            {shownDialogue ? (
              <DialogueEditor key={shownDialogue.id} name={shownDialogue.id} fresh={null} bound={{ value: shownDialogue, onChange: changeDialogue }} />
            ) : (
              <p className="muted">{t('character.noDialogue')}</p>
            )}
          </div>
        )}
      </Tabs>
    </section>
  );
}
