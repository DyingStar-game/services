// The portraits of the notables (`#/portraits`): the game makes them (name, face, office, day), the narration says what
// they are like. A portrait is of an office anywhere, of an office somewhere, or of one person; whoever holds the
// office next takes it over.
import { useCallback, useEffect, useMemo, useState } from 'react';
import { api, type ContentItem, type Npc } from '../api';
import { free, fileName } from '../character/model';
import { Talk } from '../character/Talk';
import { checkArc, checkDodges, type Backstage as BackstageForm, type DefinitionForm, type Dodge, type Stage } from '../definition/model';
import { Arc, Backstage, Dodges } from '../definition/Narration';
import { t } from '../i18n';
import { explain, postLabel } from '../labels';
import { useRights } from '../rights';
import { href, navigate } from '../router';
import { useDialogs } from '../ui/dialogs';
import { History } from '../ui/History';
import { Notice, type Message } from '../ui/Notice';
import { saveOver } from '../ui/saveOver';
import { useUnsavedGuard } from '../ui/useUnsaved';

export type PortraitForm = {
  format_version: 1;
  of: { title?: string; at?: string; person?: string };
  told?: string;
  dodges?: Dodge[];
  dialogues?: string[];
  backstage?: BackstageForm;
  arc?: Stage[];
};

const plain = (s: string) => s.normalize('NFD').replace(/[\u0300-\u036f]/g, '').trim().toLowerCase();

/** Whom it is of, in words: « Greffier · M0001 ». */
export const ofWhom = (of: PortraitForm['of']) => [of.person, of.title, of.at].filter(Boolean).join(' · ');

/** The notables in game now it is of (those whose office the studio is told). */
export function heldBy(of: PortraitForm['of'], npcs: Npc[]): Npc[] {
  const same = (want: string | undefined, is: string | undefined) => !want?.trim() || (is !== undefined && plain(want) === plain(is));
  return npcs.filter((n) => (n.post || of.person?.trim()) && same(of.title, n.post?.title) && same(of.at, n.post?.at) && same(of.person, n.name));
}

/** Somebody of this office, to try what is written of them: the rest of what they are is the game's. */
export const triedAs = (form: PortraitForm, name?: string): DefinitionForm => ({
  format_version: 1,
  name: form.of.person?.trim() || name || t('portraits.somebody'),
  action_profile: ['llm_turn'],
  llm: { tools: ['say'], persona: [form.of.title && t('portraits.youAre', { post: postLabel({ title: form.of.title, at: form.of.at ?? '' }) }), form.told].filter(Boolean).join(' ') },
  dialogues: form.dialogues,
  dodges: form.dodges,
  arc: form.arc,
});

export default function Portraits({ name }: { name?: string }) {
  if (name) return <PortraitEditor key={name} name={name} />;
  return <PortraitList />;
}

function PortraitList() {
  const [items, setItems] = useState<{ item: ContentItem; form: PortraitForm }[] | null>(null);
  const [npcs, setNpcs] = useState<Npc[]>([]);
  const [creating, setCreating] = useState(false);
  const [message, setMessage] = useState<Message>(null);
  useEffect(() => {
    const load = async () => {
      const list = (await api.content('portraits')).items.filter((i) => i.own);
      const read = await Promise.all(list.map(async (item) => ({ item, form: (await api.get<PortraitForm>('portraits', item.name)).form })));
      setItems(read.filter((x): x is { item: ContentItem; form: PortraitForm } => !!x.form));
    };
    load().catch((e) => (setItems([]), setMessage({ text: explain(e), bad: true })));
    api.npcs().then((r) => setNpcs(r.items), () => {});
  }, []);
  return (
    <section aria-labelledby="portraits-title">
      <header className="bar">
        <h1 id="portraits-title">{t('portraits.title')}</h1>
        <div className="grow" />
        <button type="button" className="primary" aria-expanded={creating} onClick={() => setCreating(true)}>
          {t('portraits.new')}
        </button>
      </header>
      <Notice message={message} onClose={() => setMessage(null)} />
      <p className="muted">{t('portraits.intro')}</p>
      {creating && <NewPortrait npcs={npcs} taken={(items ?? []).map((i) => i.item.name)} onCancel={() => setCreating(false)} onError={(text) => setMessage({ text, bad: true })} />}
      {items?.length === 0 && <p className="muted">{t('portraits.none')}</p>}
      <ul className="cards">
        {items?.map(({ item, form }) => (
          <li key={item.name} className="card" aria-labelledby={`portrait-${item.name}`}>
            <h2 id={`portrait-${item.name}`}>
              <a href={href({ page: 'portraits', name: item.name })}>{ofWhom(form.of)}</a>
            </h2>
            {item.proposed && <div className="tags"><span className="tag warn">{t('proposals.tag')}</span></div>}
            <p className="now">{form.told ? `${form.told.slice(0, 140)}${form.told.length > 140 ? '…' : ''}` : <span className="muted">{t('portraits.nothingTold')}</span>}</p>
            <p className="muted small">{holders(heldBy(form.of, npcs))}</p>
          </li>
        ))}
      </ul>
    </section>
  );
}

const holders = (who: Npc[]) => (who.length ? t('portraits.heldBy', { names: who.map((n) => n.name).join(', ') }) : t('portraits.heldByNobody'));

/** Of whom: an office the game has now, or typed. */
function OfWhom({ of, npcs, onChange }: { of: PortraitForm['of']; npcs: Npc[]; onChange: (of: PortraitForm['of']) => void }) {
  const posts = npcs.map((n) => n.post).filter((p): p is NonNullable<Npc['post']> => !!p);
  const list = (id: string, values: string[]) => (
    <datalist id={id}>
      {[...new Set(values)].sort().map((v) => (
        <option key={v} value={v} />
      ))}
    </datalist>
  );
  const field = (key: keyof PortraitForm['of'], label: string, listId: string) => (
    <label>
      {label}
      <input value={of[key] ?? ''} list={listId} onChange={(e) => onChange({ ...of, [key]: e.target.value || undefined })} />
    </label>
  );
  return (
    <>
      <div className="row">
        {field('title', t('portraits.office'), 'portrait-offices')}
        {field('at', t('portraits.at'), 'portrait-places')}
        {field('person', t('portraits.person'), 'portrait-people')}
      </div>
      {list('portrait-offices', posts.map((p) => p.title))}
      {list('portrait-places', posts.map((p) => p.at))}
      {list('portrait-people', npcs.filter((n) => n.post || n.citizen).map((n) => n.name))}
      <small className="muted">{t('portraits.ofHint')}</small>
    </>
  );
}

const isOfSomebody = (of: PortraitForm['of']) => !!(of.title?.trim() || of.person?.trim());

function NewPortrait({ npcs, taken, onCancel, onError }: { npcs: Npc[]; taken: string[]; onCancel: () => void; onError: (text: string) => void }) {
  const [of, setOf] = useState<PortraitForm['of']>({});
  const create = async () => {
    const name = free(fileName(ofWhom(of)), taken);
    try {
      await api.save('portraits', name, { form: { format_version: 1, of } satisfies PortraitForm, base: 0 });
      navigate({ page: 'portraits', name });
    } catch (e) {
      onError(explain(e));
    }
  };
  return (
    <form className="card-edit" aria-label={t('portraits.new')} onSubmit={(e) => (e.preventDefault(), void create())}>
      <OfWhom of={of} npcs={npcs} onChange={setOf} />
      <div className="row-buttons">
        <button type="submit" className="primary" disabled={!isOfSomebody(of)}>
          {t('character.create')}
        </button>
        <button type="button" onClick={onCancel}>
          {t('common.cancel')}
        </button>
      </div>
    </form>
  );
}

function PortraitEditor({ name }: { name: string }) {
  const [form, setForm] = useState<PortraitForm | null>(null);
  const [version, setVersion] = useState<number | null>(null);
  const [proposal, setProposal] = useState<{ comment: string | null } | null>(null);
  const [dirty, setDirty] = useState(false);
  const [history, setHistory] = useState(false);
  const [note, setNote] = useState('');
  const [npcs, setNpcs] = useState<Npc[]>([]);
  const [known, setKnown] = useState<string[]>([]);
  const [message, setMessage] = useState<Message>(null);
  const [trying, setTrying] = useState(false);
  const { publishes } = useRights();
  const dialogs = useDialogs();
  useUnsavedGuard(dirty);

  const load = useCallback(async () => {
    try {
      const r = await api.get<PortraitForm>('portraits', name);
      setForm(r.form);
      setVersion(r.version);
      setProposal(r.proposal ?? null);
      setDirty(false);
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  }, [name]);
  useEffect(() => {
    void load();
    api.npcs().then((r) => setNpcs(r.items), () => {});
    api.definitionCatalog().then((c) => setKnown(c.dialogues), () => {});
  }, [load]);

  const who = useMemo(() => (form ? heldBy(form.of, npcs) : []), [form, npcs]);
  if (!form)
    return (
      <section>
        <a href={href({ page: 'portraits' })}>{t('portraits.back')}</a>
        {message ? <Notice message={message} onClose={() => setMessage(null)} /> : <p className="muted">{t('common.loading')}</p>}
      </section>
    );

  const set = (patch: Partial<PortraitForm>) => (setForm({ ...form, ...patch }), setDirty(true));
  const issues = [...checkDodges(form.dodges), ...checkArc(form.arc)];
  const save = async () => {
    try {
      const r = await saveOver(dialogs, 'portraits', name, { form, note: note.trim() || undefined }, version);
      if (!r) return setMessage({ text: t('conflict.kept'), bad: true });
      setNote('');
      await load();
      setMessage({ text: publishes ? t('portraits.saved') : t('proposals.sent') });
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };
  const remove = async () => {
    const ok = await dialogs.confirm({ title: t('portraits.deleteTitle', { name: ofWhom(form.of) }), body: t('portraits.deleteBody'), confirm: t('common.delete'), danger: true });
    if (!ok) return;
    try {
      await api.remove('portraits', name);
      setDirty(false);
      navigate({ page: 'portraits' });
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };
  return (
    <section aria-labelledby="portrait-title">
      <header className="bar">
        <button type="button" onClick={() => navigate({ page: 'portraits' })}>
          {t('portraits.back')}
        </button>
        <h1 id="portrait-title">{ofWhom(form.of)}</h1>
        {dirty && <span className="tag warn">{t('common.notSaved')}</span>}
        <div className="grow" />
        {publishes && version !== null && (
          <button type="button" className="danger" onClick={() => void remove()}>
            {t('common.delete')}
          </button>
        )}
        <button type="button" aria-expanded={history} onClick={() => setHistory((h) => !h)}>
          {history ? t('editor.hideVersions') : t('editor.versions')}
        </button>
        <input className="note" aria-label={t('editor.note')} placeholder={t('editor.note')} value={note} onChange={(e) => setNote(e.target.value)} />
        <button type="button" className="primary" disabled={!dirty || issues.length > 0 || !isOfSomebody(form.of)} title={issues.map((i) => i.text).join('\n')} onClick={() => void save()}>
          {publishes ? t('common.save') : t('proposals.propose')}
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
            kind="portraits"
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
      <div className="sheet definition">
        <section className="card-edit" aria-labelledby="portrait-of">
          <h2 id="portrait-of">{t('portraits.of')}</h2>
          <OfWhom of={form.of} npcs={npcs} onChange={(of) => set({ of })} />
          <p className="small">{holders(who)}</p>
        </section>
        <section className="card-edit" aria-labelledby="portrait-told">
          <h2 id="portrait-told">{t('definition.whoItIs')}</h2>
          <textarea rows={5} maxLength={2000} aria-labelledby="portrait-told" value={form.told ?? ''} placeholder={t('portraits.toldExample')} onChange={(e) => set({ told: e.target.value || undefined })} />
          <small>{t('portraits.toldHint')}</small>
          <small className="warn">{t('definition.personaIsTold')}</small>
        </section>
        <Dodges value={form.dodges ?? []} dialogues={form.dialogues} onChange={(dodges) => set({ dodges })} />
        <Arc value={form.arc ?? []} dialogues={form.dialogues} secrets={form.dodges?.flatMap((x) => (x.reveal ? [x.reveal.id] : []))} onChange={(arc) => set({ arc })} />
        <section className="card-edit" aria-labelledby="portrait-dialogues">
          <h2 id="portrait-dialogues">{t('character.tabDialogues')}</h2>
          <p className="muted small">{t('portraits.dialoguesHint')}</p>
          <div className="row-buttons">
            {(form.dialogues ?? []).map((id) => (
              <button key={id} type="button" className="small" aria-label={t('portraits.dropDialogue', { id })} onClick={() => set({ dialogues: (form.dialogues ?? []).filter((x) => x !== id) })}>
                {id} ×
              </button>
            ))}
            <select value="" aria-label={t('portraits.addDialogue')} onChange={(e) => set({ dialogues: [...(form.dialogues ?? []), e.target.value] })}>
              <option value="" disabled>
                {t('portraits.addDialogue')}
              </option>
              {known
                .filter((id) => !form.dialogues?.includes(id))
                .map((id) => (
                  <option key={id}>{id}</option>
                ))}
            </select>
          </div>
        </section>
        <Backstage value={form.backstage} onChange={(backstage) => set({ backstage })} />
        <section className="card-edit" aria-labelledby="portrait-try">
          <h2 id="portrait-try">{t('talk.tab')}</h2>
          <p className="muted small">{t('portraits.tryHint')}</p>
          {trying ? (
            <Talk d={triedAs(form, who[0]?.name)} />
          ) : (
            <div>
              <button type="button" onClick={() => setTrying(true)}>
                {t('portraits.try')}
              </button>
            </div>
          )}
        </section>
      </div>
    </section>
  );
}
