// The parts of a character's definition, as edited in its editor (`character/Editor.tsx`).
import {
  HOURS,
  LETTERS,
  nextLetter,
  offDay,
  type DefinitionCatalog,
  type DefinitionForm,
  type Llm,
  type Spot,
} from './model';
import { useMode } from '../mode';
import { t, tx, type Key } from '../i18n';
import { SuggestPersona } from '../character/SuggestPersona';
import { label } from '../labels';

const PLACES: [keyof DefinitionForm, Key][] = [
  ['home', tx('definition.home')],
  ['work_place', tx('definition.work')],
];

export const toggle = (list: string[], x: string, on: boolean) => (on ? [...new Set([...list, x])] : list.filter((y) => y !== x));

/** Its name in game, and whether the client creates it (how many) or it is one already held. */
/**
 * Who it is: its name in game, fixed once its NPC is made (`fixed`), or none (`hidden`: a
 * template, whose characters get theirs when made). One character is one NPC.
 */
export function Who({ d, name, onRename }: { d: DefinitionForm; name: 'fixed' | 'hidden'; onRename?: () => void }) {
  if (name === 'hidden') return null;
  return (
    <section className="card-edit">
      <h2>{t('definition.who')}</h2>
      <p>
        <span className="muted small">{t('definition.nameGame')}</span>
        <br />
        <strong>{d.name}</strong>{' '}
        {onRename && (
          <button type="button" className="small" onClick={onRename}>
            {t('definition.rename')}
          </button>
        )}
      </p>
      <small className="muted">{t('definition.nameFixed')}</small>
    </section>
  );
}

/** Whether it speaks with a language model: who it is, which model, what it may do. */
export function Personality({ d, set, catalog }: { d: DefinitionForm; set: (patch: Partial<DefinitionForm>) => void; catalog: DefinitionCatalog | null }) {
  const advanced = useMode() === 'advanced';
  const setLlm = (patch: Partial<Llm>) => set({ llm: { ...(d.llm ?? {}), ...patch } });
  return (
    <section className="card-edit">
      <h2>{t('definition.personality')}</h2>
      <label className="check">
        <input
          type="checkbox"
          checked={!!d.llm}
          onChange={(e) =>
            e.target.checked
              ? set({ llm: { tools: catalog?.tools?.length ? [...catalog.tools] : ['say', 'no_op', 'remember'], persona: '' }, action_profile: toggle(d.action_profile, 'llm_turn', true) })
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
            <small className="warn">{t('definition.personaIsTold')}</small>
          </label>
          <label>
            {t('definition.onlyLanguage')}
            <input value={d.llm.language ?? ''} placeholder={t('definition.onlyLanguageHint')} onChange={(e) => setLlm({ language: e.target.value || undefined })} />
            <small>{t('definition.onlyLanguageHelp')}</small>
          </label>
          <SuggestPersona name={d.name} current={d.llm.persona ?? ''} onPick={(persona) => setLlm({ persona: persona || undefined })} />
          {advanced && (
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
          )}
          {catalog && !catalog.model.enabled && <small className="warn">{t('definition.clientHasNoModel')}</small>}
          {catalog && catalog.tools.some((tool) => !(d.llm?.tools ?? []).includes(tool)) && (
            <p className="muted small">
              {t('definition.limitedTools')}{' '}
              <button className="small" onClick={() => setLlm({ tools: [...catalog.tools] })}>
                {t('definition.allowEverything')}
              </button>
            </p>
          )}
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
                {label('trait', trait)} : {own === undefined ? t('definition.drawnMind') : own.toFixed(2)}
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
      {PLACES.map(([k, name]) => {
        const v = d[k] as Spot | undefined;
        return (
          <label key={k}>
            {t(name)}
            {v !== undefined && typeof v !== 'string' ? (
              <span className="muted small">
                {t('definition.fixedPositionSetFile')}{' '}
                <button className="small" onClick={() => set({ [k]: undefined })}>
                  {t('definition.forget')}
                </button>
              </span>
            ) : (
              <select value={(v as string) ?? ''} onChange={(e) => set({ [k]: e.target.value || undefined })}>
                <option value="">{k === 'home' ? t('definition.whereAppears') : t('definition.none')}</option>
                {(catalog?.places ?? []).map((p) => (
                  <option key={p} value={p}>
                    {label('place', p)}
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
        {(catalog?.actions ?? []).map((a) => (
          <label key={a} className="check">
            <input type="checkbox" checked={d.action_profile.includes(a)} onChange={(e) => set({ action_profile: toggle(d.action_profile, a, e.target.checked) })} />{' '}
            {label('action', a)}
          </label>
        ))}
      </div>
    </section>
  );
}

/** One line per day of the rota, one cell per planetary hour; a click changes the activity. */
function Timetable({ days, letters, onChange }: { days: string[]; letters?: Record<string, string>; onChange: (days: string[]) => void }) {
  // Each letter's activity id, worded in the interface language.
  const ids: Record<string, string> = letters ?? { T: 'work', '.': 'off' };
  const legend: Record<string, string> = Object.fromEntries(LETTERS.map((k) => [k, label('activity', ids[k] ?? 'off')]));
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
