import { saveOver } from '../ui/saveOver';
import { useEffect, useMemo, useState } from 'react';
import { api, type MindCatalog } from '../api';
import { t, tx, type Key } from '../i18n';
import { explain } from '../labels';
import { History } from '../ui/History';
import { Notice, type Message } from '../ui/Notice';
import { Tabs } from '../ui/Tabs';
import { useUnsavedGuard } from '../ui/useUnsaved';
import { useDialogs } from '../ui/dialogs';
import { movedBody, movedSituations } from '../lib/preview';
import { BenchPanel } from './Bench';
import { Goals } from './Goals';
import { checkMind, type MindForm } from './model';
import { Advanced, Dialogues } from './More';
import { Needs, Traits } from './Needs';
import { Rules } from './Rules';
import { Tasks } from './Tasks';

type Tab = 'needs' | 'traits' | 'goals' | 'tasks' | 'rules' | 'dialogues' | 'advanced';
const TABS: [Tab, Key][] = [
  ['needs', tx('mind.needs')],
  ['traits', tx('mind.character')],
  ['goals', tx('mind.goals')],
  ['tasks', tx('mind.tasks')],
  ['rules', tx('mind.rules')],
  ['dialogues', tx('common.dialogues')],
  ['advanced', tx('common.advanced')],
];

/** A mind: its needs, its character, its goals and their tasks, with a test bench. */
export default function MindEditor({ name, fresh, onClose }: { name: string; fresh: MindForm | null; onClose: () => void }) {
  const [m, setM] = useState<MindForm | null>(fresh);
  const [from, setFrom] = useState<'own' | 'template' | 'new'>(fresh ? 'new' : 'own');
  const [version, setVersion] = useState<number | null>(null);
  const [dirty, setDirty] = useState(!!fresh);
  const [tab, setTab] = useState<Tab>('goals');
  const [note, setNote] = useState('');
  const [message, setMessage] = useState<Message>(null);
  const [catalog, setCatalog] = useState<MindCatalog | null>(null);
  const [history, setHistory] = useState(false);
  useUnsavedGuard(dirty);
  const dialogs = useDialogs();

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
      const moved = await movedSituations(name, m);
      if (moved.length && !(await dialogs.confirm({ title: t('preview.title'), body: movedBody(moved), confirm: t('preview.save') }))) return;
      const r = await saveOver(dialogs, 'minds', name, { form: m, note: note.trim() || undefined }, version);
      if (!r) return setMessage({ text: t('conflict.kept'), bad: true });
      setVersion(r.version);
      setFrom('own');
      setDirty(false);
      setNote('');
      setMessage({ text: t('mind.savedVersionNpcsMind', { version: r.version }) });
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };

  if (!m) return <section className="muted">{message ? message.text : t('common.loading')}</section>;
  const tasks = Object.keys(m.tasks ?? {});

  return (
    <section className="editor">
      <header className="bar">
        <button type="button" onClick={onClose}>
          {t('mind.minds')}
        </button>
        <h1>{name}</h1>
        {from === 'template' && <span className="tag">{t('common.template')}</span>}
        {version && <span className="tag mine">{t('common.version')} {version}</span>}
        {dirty && <span className="tag warn">{t('common.notSaved')}</span>}
        <div className="grow" />
        <button type="button" aria-expanded={history} onClick={() => setHistory((h) => !h)}>
          {history ? t('editor.hideVersions') : t('editor.versions')}
        </button>
        <input className="note" aria-label={t('editor.note')} placeholder={t('editor.note')} value={note} onChange={(e) => setNote(e.target.value)} />
        <button className="primary" disabled={!dirty || blocking.length > 0} title={blocking.map((b) => `${b.where} : ${b.text}`).join('\n')} onClick={save}>
          {t('common.save')}
        </button>
      </header>
      {from === 'template' && (
        <div className="notice">{t('mind.mindTemplateShippedClient')}</div>
      )}
      <Notice message={message} onClose={() => setMessage(null)} />
      {history && (
        <div className="panel wide">
          <History
            kind="minds"
            name={name}
            current={version}
            dirty={dirty}
            onRestored={async (v) => {
              await load(v);
              setMessage({ text: t('history.restored', { version: v }) });
            }}
          />
        </div>
      )}
      <div className="workspace">
        <div className="sheet">
          <Tabs<Tab> label={t('mind.sections')} tabs={TABS.map(([k, label]) => [k, t(label)])} value={tab} onChange={setTab}>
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
          </Tabs>
        </div>
        <aside className="inspector bench">
          <BenchPanel m={m} broken={blocking.length > 0} />
        </aside>
      </div>
    </section>
  );
}

