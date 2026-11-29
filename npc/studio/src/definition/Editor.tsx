import { useEffect, useMemo, useState } from 'react';
import { api } from '../api';
import { explain } from '../labels';
import type { MindForm } from '../mind/model';
import {
  ACTION_LABELS,
  HOURS,
  TOOL_LABELS,
  checkDefinition,
  nextLetter,
  offDay,
  type DefinitionCatalog,
  type DefinitionForm,
  type Llm,
  type Spot,
} from './model';
import { t, tx } from '../i18n';

const PLACES: [keyof DefinitionForm, string][] = [
  ['home', tx('Sa maison')],
  ['work_place', tx('Son travail')],
  ['meal_place', tx('Où il mange')],
  ['mandatory_place', tx('Ses activités obligatoires')],
];

/** One NPC (or several alike): who, its voice, its mind, its places, its days. */
export default function DefinitionEditor({ name, fresh, onClose }: { name: string; fresh: DefinitionForm | null; onClose: () => void }) {
  const [d, setD] = useState<DefinitionForm | null>(fresh);
  const [from, setFrom] = useState<'own' | 'template' | 'new'>(fresh ? 'new' : 'own');
  const [version, setVersion] = useState<number | null>(null);
  const [dirty, setDirty] = useState(!!fresh);
  const [note, setNote] = useState('');
  const [message, setMessage] = useState<{ text: string; bad?: boolean } | null>(null);
  const [catalog, setCatalog] = useState<DefinitionCatalog | null>(null);
  const [mindTraits, setMindTraits] = useState<string[]>([]);

  useEffect(() => {
    if (!fresh)
      api.get<DefinitionForm>('definitions', name).then(
        (r) => {
          setD(r.form);
          setFrom(r.from);
          setVersion(r.version);
        },
        (e) => setMessage({ text: explain(e), bad: true }),
      );
    api.definitionCatalog().then(setCatalog, () => {});
  }, [name, fresh]);

  // The traits of its mind, to set its own.
  useEffect(() => {
    if (!d?.mind) return setMindTraits([]);
    api.get<MindForm>('minds', d.mind).then(
      (r) => setMindTraits(Object.keys(r.form?.traits ?? {})),
      () => setMindTraits([]),
    );
  }, [d?.mind]);

  const change = (next: DefinitionForm) => {
    setD(next);
    setDirty(true);
  };
  const issues = useMemo(() => (d ? checkDefinition(d) : []), [d]);
  const blocking = issues.filter((i) => i.blocking);

  if (!d) return <section className="muted">{message ? message.text : t('Chargement…')}</section>;
  const set = (patch: Partial<DefinitionForm>) => change({ ...d, ...patch });
  const setLlm = (patch: Partial<Llm>) => set({ llm: { ...(d.llm ?? {}), ...patch } });
  const toggle = (list: string[], x: string, on: boolean) => (on ? [...new Set([...list, x])] : list.filter((y) => y !== x));

  const save = async () => {
    try {
      const r = await api.save('definitions', name, { form: d, note: note.trim() || undefined });
      setVersion(r.version);
      setFrom('own');
      setDirty(false);
      setNote('');
      setMessage({
        text: d.npc
          ? t('Enregistré (version {version}). Un PNJ déjà en jeu la prend à sa prochaine entrée.', { version: r.version })
          : t('Enregistré (version {version}). Le client crée ses PNJ dans quelques instants ; un PNJ déjà en jeu la prend à sa prochaine entrée.', { version: r.version }),
      });
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };

  return (
    <section className="editor">
      <header className="bar">
        <button onClick={() => (!dirty || confirm(t('Quitter sans enregistrer vos modifications ?'))) && onClose()}>{t('← Définitions')}</button>
        <h1>{d.name || name}</h1>
        {from === 'template' && <span className="tag">{t('modèle')}</span>}
        {version && <span className="tag mine">{t('version')} {version}</span>}
        {dirty && <span className="tag warn">{t('non enregistré')}</span>}
        <div className="grow" />
        <input className="note" placeholder={t('Note pour cette version (facultatif)')} value={note} onChange={(e) => setNote(e.target.value)} />
        <button className="primary" disabled={!dirty || blocking.length > 0} title={blocking.map((b) => b.text).join('\n')} onClick={save}>
          {t('Enregistrer')}
        </button>
      </header>
      {message && (
        <div className={`notice ${message.bad ? 'bad' : ''}`} onClick={() => setMessage(null)}>
          {message.text}
        </div>
      )}
      {issues.map((i) => (
        <div key={i.text} className="issue">
          ⚠ {i.text}
        </div>
      ))}
      <div className="sheet definition">
        <section className="card-edit">
          <h2>{t('Qui')}</h2>
          <label>
            {t('Son nom en jeu')}
            <input value={d.name} onChange={(e) => set({ name: e.target.value })} />
          </label>
          <div className="seg">
            <button className={!d.npc ? 'on' : ''} onClick={() => set({ npc: undefined, count: d.count ?? 1 })}>
              {t('Le client crée ce PNJ')}
            </button>
            <button className={d.npc ? 'on' : ''} onClick={() => set({ npc: d.name, count: undefined })}>
              {t('Un PNJ que j’ai déjà')}
            </button>
          </div>
          {d.npc ? (
            <label>
              {t('Son nom ou son identifiant')}
              <input value={d.npc} onChange={(e) => set({ npc: e.target.value })} />
            </label>
          ) : (
            <label>
              {t('Combien')}
              <input type="number" min={1} max={500} value={d.count ?? 1} onChange={(e) => set({ count: Number(e.target.value) })} />
              <small>{t('Un seul porte ce nom ; au-delà, chacun reçoit le sien.')}</small>
            </label>
          )}
        </section>

        <section className="card-edit">
          <h2>{t('Sa voix')}</h2>
          <label className="check">
            <input
              type="checkbox"
              checked={!!d.llm}
              onChange={(e) =>
                e.target.checked
                  ? set({ llm: { tools: ['say', 'no_op', 'remember'], persona: '' }, action_profile: toggle(d.action_profile, 'llm_turn', true) })
                  : set({ llm: undefined, action_profile: toggle(d.action_profile, 'llm_turn', false) })
              }
            />{' '}
            {t('Il parle avec un modèle de langage')}
          </label>
          {d.llm && (
            <>
              <label>
                {t('Qui il est')}
                <textarea
                  rows={4}
                  value={d.llm.persona ?? ''}
                  placeholder={t('Cantinière du village, sert les repas des mineurs. Parle peu, avec chaleur.')}
                  onChange={(e) => setLlm({ persona: e.target.value || undefined })}
                />
                <small>{t('Trois à cinq traits, son ton, ce qu’il sait. Le modèle parle en son nom.')}</small>
              </label>
              <div className="row">
                <label>
                  {t('Serveur de modèles')}
                  <select value={d.llm.provider ?? 'default'} onChange={(e) => setLlm({ provider: e.target.value === 'default' ? undefined : e.target.value })}>
                    {(catalog?.model.providers ?? ['default']).map((p) => (
                      <option key={p} value={p}>
                        {p === 'default' ? t('celui du client') : p}
                      </option>
                    ))}
                  </select>
                </label>
                <label>
                  {t('Modèle')}
                  <input value={d.llm.model ?? ''} placeholder={catalog?.model.default || t('celui du client')} onChange={(e) => setLlm({ model: e.target.value || undefined })} />
                </label>
              </div>
              {catalog && !catalog.model.enabled && <small className="warn">{t('Ce client n’a pas de modèle activé (LLM_ENABLED) : il parlera avec ses répliques écrites.')}</small>}
              <div className="label">{t('Ce qu’il peut faire en parlant')}</div>
              <div className="checks">
                {(catalog?.tools ?? Object.keys(TOOL_LABELS)).map((tool) => (
                  <label key={tool} className="check">
                    <input type="checkbox" checked={(d.llm?.tools ?? []).includes(tool)} onChange={(e) => setLlm({ tools: toggle(d.llm?.tools ?? [], tool, e.target.checked) })} />{' '}
                    {TOOL_LABELS[tool] ? t(TOOL_LABELS[tool]) : tool}
                  </label>
                ))}
              </div>
            </>
          )}
        </section>

        <section className="card-edit">
          <h2>{t('Son esprit')}</h2>
          <select value={d.mind ?? ''} onChange={(e) => set({ mind: e.target.value || undefined })}>
            <option value="">{t('aucun : il suit seulement ce qu’il sait faire')}</option>
            {(catalog?.minds ?? []).map((m) => (
              <option key={m} value={m}>
                {m}
              </option>
            ))}
          </select>
          {mindTraits.map((trait) => {
            const own = d.traits?.[trait];
            return (
              <div key={trait} className="row trait">
                <label className="check">
                  <input
                    type="checkbox"
                    checked={own !== undefined}
                    onChange={(e) => {
                      const traits = { ...(d.traits ?? {}) };
                      if (e.target.checked) traits[trait] = 0.5;
                      else delete traits[trait];
                      set({ traits });
                    }}
                  />{' '}
                  {trait} : {own === undefined ? t('tiré par l’esprit') : own.toFixed(2)}
                </label>
                {own !== undefined && (
                  <input type="range" min={0} max={1} step={0.05} value={own} onChange={(e) => set({ traits: { ...d.traits, [trait]: Number(e.target.value) } })} />
                )}
              </div>
            );
          })}
        </section>

        <section className="card-edit">
          <h2>{t('Ses dialogues')}</h2>
          <div className="checks">
            {(catalog?.dialogues ?? []).map((x) => (
              <label key={x} className="check">
                <input type="checkbox" checked={(d.dialogues ?? []).includes(x)} onChange={(e) => set({ dialogues: toggle(d.dialogues ?? [], x, e.target.checked) })} /> {x}
              </label>
            ))}
          </div>
        </section>

        <section className="card-edit">
          <h2>{t('Ses lieux')}</h2>
          <p className="muted small">{t('Un genre de lieu : il va au plus proche de ce genre qu’il voit.')}</p>
          {PLACES.map(([k, label]) => {
            const v = d[k] as Spot | undefined;
            return (
              <label key={k}>
                {t(label)}
                {v !== undefined && typeof v !== 'string' ? (
                  <span className="muted small">
                    {t('une position fixe (réglée dans le fichier)')}{' '}
                    <button className="small" onClick={() => set({ [k]: undefined })}>
                      {t('Oublier')}
                    </button>
                  </span>
                ) : (
                  <select value={(v as string) ?? ''} onChange={(e) => set({ [k]: e.target.value || undefined })}>
                    <option value="">{k === 'home' ? t('là où il apparaît') : 'aucun'}</option>
                    {(catalog?.places ?? []).map((p) => (
                      <option key={p} value={p}>
                        {p}
                      </option>
                    ))}
                  </select>
                )}
              </label>
            );
          })}
        </section>

        <section className="card-edit">
          <h2>{t('Son emploi du temps')}</h2>
          <label className="check">
            <input type="checkbox" checked={!!d.schedule} onChange={(e) => set({ schedule: e.target.checked ? { days: [offDay()] } : undefined })} /> {t('Il a des horaires')}
          </label>
          {d.schedule && <Timetable days={d.schedule.days} letters={catalog?.scheduleLetters} onChange={(days) => set({ schedule: { ...d.schedule!, days } })} />}
          {d.schedule && (
            <label className="check">
              <input
                type="checkbox"
                checked={d.schedule.leave_when_off ?? true}
                onChange={(e) => set({ schedule: { ...d.schedule!, leave_when_off: e.target.checked } })}
              />{' '}
              {t('Il quitte le jeu une fois rentré, hors de ses heures')}
            </label>
          )}
        </section>

        <section className="card-edit">
          <h2>{t('Ce qu’il sait faire')}</h2>
          <div className="checks">
            {(catalog?.actions ?? Object.keys(ACTION_LABELS)).map((a) => (
              <label key={a} className="check">
                <input type="checkbox" checked={d.action_profile.includes(a)} onChange={(e) => set({ action_profile: toggle(d.action_profile, a, e.target.checked) })} />{' '}
                {ACTION_LABELS[a] ? t(ACTION_LABELS[a]) : a}
              </label>
            ))}
          </div>
        </section>
      </div>
    </section>
  );
}

/** One line per day of the rota, one cell per planetary hour; a click changes the activity. */
function Timetable({ days, letters, onChange }: { days: string[]; letters?: Record<string, string>; onChange: (days: string[]) => void }) {
  // The client's words (French) are keys of the interface's texts.
  const legend = Object.fromEntries(
    Object.entries(letters ?? { T: tx('travail'), t: tx('relève'), r: tx('repas'), a: tx('activités obligatoires'), '.': tx('repos'), l: tx('loisirs') }).map(([k, v]) => [k, t(v)]),
  );
  return (
    <div className="timetable">
      <div className="hours">
        <span />
        {Array.from({ length: HOURS }, (_, h) => (
          <span key={h}>{h}</span>
        ))}
      </div>
      {days.map((day, i) => (
        <div key={i} className="day">
          <span className="muted small">{t('jour')} {i + 1}</span>
          {[...day.padEnd(HOURS, '.').slice(0, HOURS)].map((c, h) => (
            <button
              key={h}
              className={`cell c-${c === '.' ? 'off' : c}`}
              title={`${h} h : ${legend[c] ?? c}`}
              onClick={() => onChange(days.map((x, j) => (j === i ? x.slice(0, h) + nextLetter(c) + x.slice(h + 1) : x)))}
            >
              {c === '.' ? '' : c}
            </button>
          ))}
          <button className="icon" title={t('Retirer ce jour')} onClick={() => onChange(days.filter((_, j) => j !== i))}>
            {t('×')}
          </button>
        </div>
      ))}
      <button className="small" onClick={() => onChange([...days, days[days.length - 1] ?? offDay()])}>
        {t('+ Jour')}
      </button>
      <div className="legend small muted">
        {Object.entries(legend).map(([k, v]) => (
          <span key={k}>
            <span className={`cell c-${k === '.' ? 'off' : k}`}>{k === '.' ? '' : k}</span> {v}
          </span>
        ))}
        <span>{t('— cliquez une case pour changer l’activité de cette heure.')}</span>
      </div>
    </div>
  );
}
