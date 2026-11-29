// The parts of a character's definition, as edited in its editor (`character/Editor.tsx`).
import {
  ACTION_LABELS,
  HOURS,
  TOOL_LABELS,
  nextLetter,
  offDay,
  type DefinitionCatalog,
  type DefinitionForm,
  type Llm,
  type Spot,
} from './model';
import { fromServer, t, tx, type Key } from '../i18n';

const DEFAULT_LETTERS: Record<string, Key> = {
  T: tx('definition.letterWork'),
  t: tx('definition.handover'),
  r: tx('definition.meal'),
  a: tx('definition.letterMandatory'),
  '.': tx('definition.rest'),
  l: tx('definition.leisure'),
};

const PLACES: [keyof DefinitionForm, Key][] = [
  ['home', tx('definition.home')],
  ['work_place', tx('definition.work')],
  ['meal_place', tx('definition.whereEats')],
  ['mandatory_place', tx('definition.mandatoryActivities')],
];

export const toggle = (list: string[], x: string, on: boolean) => (on ? [...new Set([...list, x])] : list.filter((y) => y !== x));

/** Its name in game, and whether the client creates it (how many) or it is one already held. */
export function Who({ d, set, catalog }: { d: DefinitionForm; set: (patch: Partial<DefinitionForm>) => void; catalog: DefinitionCatalog | null }) {
  void catalog;
  return (
    <section className="card-edit">
      <h2>{t('definition.who')}</h2>
      <label>
        {t('definition.nameGame')}
        <input value={d.name} onChange={(e) => set({ name: e.target.value })} />
      </label>
      <div className="seg" role="group">
        <button type="button" aria-pressed={!d.npc} className={!d.npc ? 'on' : ''} onClick={() => set({ npc: undefined, count: d.count ?? 1 })}>
          {t('definition.clientCreatesNpc')}
        </button>
        <button type="button" aria-pressed={!!d.npc} className={d.npc ? 'on' : ''} onClick={() => set({ npc: d.name, count: undefined })}>
          {t('definition.npcIAlreadyHave')}
        </button>
      </div>
      {d.npc ? (
        <label>
          {t('definition.nameId')}
          <input value={d.npc} onChange={(e) => set({ npc: e.target.value })} />
        </label>
      ) : (
        <label>
          {t('definition.howMany')}
          <input type="number" min={1} max={500} value={d.count ?? 1} onChange={(e) => set({ count: Number(e.target.value) })} />
          <small>{t('definition.onlyOneBearsName')}</small>
        </label>
      )}
    </section>
  );
}

/** Whether it speaks with a language model: who it is, which model, what it may do. */
export function Voice({ d, set, catalog }: { d: DefinitionForm; set: (patch: Partial<DefinitionForm>) => void; catalog: DefinitionCatalog | null }) {
  const setLlm = (patch: Partial<Llm>) => set({ llm: { ...(d.llm ?? {}), ...patch } });
  return (
    <section className="card-edit">
      <h2>{t('definition.voice')}</h2>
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
        {t('definition.speaksLanguageModel')}
      </label>
      {d.llm && (
        <>
          <label>
            {t('definition.whoItIs')}
            <textarea
              rows={4}
              value={d.llm.persona ?? ''}
              placeholder={t('definition.villageCanteenKeeperServes')}
              onChange={(e) => setLlm({ persona: e.target.value || undefined })}
            />
            <small>{t('definition.threeFiveTraitsTone')}</small>
          </label>
          <div className="row">
            <label>
              {t('definition.modelServer')}
              <select value={d.llm.provider ?? 'default'} onChange={(e) => setLlm({ provider: e.target.value === 'default' ? undefined : e.target.value })}>
                {(catalog?.model.providers ?? ['default']).map((p) => (
                  <option key={p} value={p}>
                    {p === 'default' ? t('definition.client') : p}
                  </option>
                ))}
              </select>
            </label>
            <label>
              {t('definition.model')}
              <input value={d.llm.model ?? ''} placeholder={catalog?.model.default || t('definition.client')} onChange={(e) => setLlm({ model: e.target.value || undefined })} />
            </label>
          </div>
          {catalog && !catalog.model.enabled && <small className="warn">{t('definition.clientHasNoModel')}</small>}
          <div className="label">{t('definition.whatCanDoWhile')}</div>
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
  );
}

/** Its own traits, set over what its mind would draw. */
export function FixedTraits({ d, set, traits }: { d: DefinitionForm; set: (patch: Partial<DefinitionForm>) => void; traits: string[] }) {
  const mindTraits = traits;
  return (
    <>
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
                {trait} : {own === undefined ? t('definition.drawnMind') : own.toFixed(2)}
              </label>
              {own !== undefined && (
                <input type="range" min={0} max={1} step={0.05} value={own} onChange={(e) => set({ traits: { ...d.traits, [trait]: Number(e.target.value) } })} />
              )}
            </div>
          );
        })}
    </>
  );
}

/** The kinds of places it goes to. */
export function Places({ d, set, catalog }: { d: DefinitionForm; set: (patch: Partial<DefinitionForm>) => void; catalog: DefinitionCatalog | null }) {
  return (
    <section className="card-edit">
      <h2>{t('definition.places')}</h2>
      <p className="muted small">{t('definition.kindPlaceGoesNearest')}</p>
      {PLACES.map(([k, label]) => {
        const v = d[k] as Spot | undefined;
        return (
          <label key={k}>
            {t(label)}
            {v !== undefined && typeof v !== 'string' ? (
              <span className="muted small">
                {t('definition.fixedPositionSetFile')}{' '}
                <button className="small" onClick={() => set({ [k]: undefined })}>
                  {t('definition.forget')}
                </button>
              </span>
            ) : (
              <select value={(v as string) ?? ''} onChange={(e) => set({ [k]: e.target.value || undefined })}>
                <option value="">{k === 'home' ? t('definition.whereAppears') : 'aucun'}</option>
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
  );
}

/** Its timetable: one line per day of the rota. */
export function Schedule({ d, set, catalog }: { d: DefinitionForm; set: (patch: Partial<DefinitionForm>) => void; catalog: DefinitionCatalog | null }) {
  return (
    <section className="card-edit">
      <h2>{t('definition.timetable')}</h2>
      <label className="check">
        <input type="checkbox" checked={!!d.schedule} onChange={(e) => set({ schedule: e.target.checked ? { days: [offDay()] } : undefined })} /> {t('definition.hasHours')}
      </label>
      {d.schedule && <Timetable days={d.schedule.days} letters={catalog?.scheduleLetters} onChange={(days) => set({ schedule: { ...d.schedule!, days } })} />}
      {d.schedule && (
        <label className="check">
          <input
            type="checkbox"
            checked={d.schedule.leave_when_off ?? true}
            onChange={(e) => set({ schedule: { ...d.schedule!, leave_when_off: e.target.checked } })}
          />{' '}
          {t('definition.leavesGameOnceHome')}
        </label>
      )}
    </section>
  );
}

/** What it knows how to do (its actions). */
export function Actions({ d, set, catalog }: { d: DefinitionForm; set: (patch: Partial<DefinitionForm>) => void; catalog: DefinitionCatalog | null }) {
  return (
    <section className="card-edit">
      <h2>{t('definition.whatCanDo')}</h2>
      <div className="checks">
        {(catalog?.actions ?? Object.keys(ACTION_LABELS)).map((a) => (
          <label key={a} className="check">
            <input type="checkbox" checked={d.action_profile.includes(a)} onChange={(e) => set({ action_profile: toggle(d.action_profile, a, e.target.checked) })} />{' '}
            {ACTION_LABELS[a] ? t(ACTION_LABELS[a]) : a}
          </label>
        ))}
      </div>
    </section>
  );
}

/** One line per day of the rota, one cell per planetary hour; a click changes the activity. */
function Timetable({ days, letters, onChange }: { days: string[]; letters?: Record<string, string>; onChange: (days: string[]) => void }) {
  // The client's words are French: shown in the interface language when known.
  const legend: Record<string, string> = letters
    ? Object.fromEntries(Object.entries(letters).map(([k, v]) => [k, fromServer(v)]))
    : Object.fromEntries(Object.entries(DEFAULT_LETTERS).map(([k, v]) => [k, t(v)]));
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
          <span className="muted small">{t('definition.day')} {i + 1}</span>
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
          <button className="icon" title={t('definition.removeDay')} onClick={() => onChange(days.filter((_, j) => j !== i))}>
            {t('common.text')}
          </button>
        </div>
      ))}
      <button className="small" onClick={() => onChange([...days, days[days.length - 1] ?? offDay()])}>
        {t('definition.addDay')}
      </button>
      <div className="legend small muted">
        {Object.entries(legend).map(([k, v]) => (
          <span key={k}>
            <span className={`cell c-${k === '.' ? 'off' : k}`}>{k === '.' ? '' : k}</span> {v}
          </span>
        ))}
        <span>{t('definition.clickCellChangeHour')}</span>
      </div>
    </div>
  );
}
