// What the narration writes over what a character is: the subjects it dodges, and its backstage. The same fields for a
// character and for a notable's portrait.
import { t } from '../i18n';
import { useRights } from '../rights';
import { secretName, usePeople, useSecrets } from '../lib/story';
import { Conditions } from '../ui/Conditions';
import { WordsInput } from '../ui/WordsInput';
import type { Backstage as BackstageForm, Dodge, Reveal, Stage, Tie } from './model';

/** The subjects it does not talk about, and what it says instead: works with no model. */
export function Dodges({ value, onChange, dialogues = [] }: { value: Dodge[]; onChange: (v: Dodge[] | undefined) => void; dialogues?: string[] }) {
  const { narrates } = useRights();
  const secrets = useSecrets();
  const named = [...secrets, ...value.flatMap((d) => (d.reveal?.id ? [d.reveal.id] : []))];
  const put = (all: Dodge[]) => onChange(all.length ? all : undefined);
  const change = (k: number, patch: Partial<Dodge>) => put(value.map((d, i) => (i === k ? { ...d, ...patch } : d)));
  return (
    <section className="card-edit" aria-labelledby="dodges-title">
      <h2 id="dodges-title">{t('narration.dodges')}</h2>
      <p className="muted small">{t('narration.dodgesHint')}</p>
      {value.map((d, k) => (
        <fieldset key={k} className="dodge">
          <legend className="sr-only">{t('narration.dodge', { n: k + 1 })}</legend>
          <div className="row">
          <label>
            {t('narration.about')}
            <WordsInput value={d.about} onChange={(about) => change(k, { about })} placeholder={t('narration.aboutExample')} />
          </label>
          <label>
            {t('narration.say')}
            <input value={d.say} maxLength={300} placeholder={t('narration.sayExample')} onChange={(e) => change(k, { say: e.target.value })} />
          </label>
          <button type="button" className="danger small" aria-label={t('narration.dropDodge', { n: k + 1 })} onClick={() => put(value.filter((_, i) => i !== k))}>
            ×
          </button>
          </div>
          {narrates && (
            <RevealFields
              value={d.reveal}
              start={{ id: secretName(d.about[0] ?? ''), when: ['trust >= 40'], say: '' }}
              names={{ secrets: named, dialogues }}
              onChange={(reveal) => change(k, { reveal })}
            />
          )}
        </fieldset>
      ))}
      <div>
        <button type="button" className="small" onClick={() => put([...value, { about: [], say: '' }])}>
          {t('narration.addDodge')}
        </button>
      </div>
    </section>
  );
}

/** Its family, friends and rivals: it speaks of them with no model, and hears the rumours from them first. */
export function Ties({ value, onChange }: { value: Tie[]; onChange: (v: Tie[] | undefined) => void }) {
  const people = usePeople();
  const put = (all: Tie[]) => onChange(all.length ? all : undefined);
  const change = (k: number, patch: Partial<Tie>) => put(value.map((x, i) => (i === k ? { ...x, ...patch } : x)));
  return (
    <section className="card-edit" aria-labelledby="ties-title">
      <h2 id="ties-title">{t('ties.title')}</h2>
      <p className="muted small">{t('ties.hint')}</p>
      <datalist id="ties-people">
        {people.map((p) => (
          <option key={p} value={p} />
        ))}
      </datalist>
      {value.map((x, k) => (
        <fieldset key={k} className="dodge">
          <legend className="sr-only">{t('ties.one', { n: k + 1 })}</legend>
          <div className="row">
            <label>
              {t('ties.who')}
              <input value={x.who} maxLength={64} list="ties-people" onChange={(e) => change(k, { who: e.target.value })} />
            </label>
            <label>
              {t('ties.bond')}
              <select value={x.bond} onChange={(e) => change(k, { bond: e.target.value as Tie['bond'] })}>
                <option value="kin">{t('ties.kin')}</option>
                <option value="friend">{t('ties.friend')}</option>
                <option value="rival">{t('ties.rival')}</option>
              </select>
            </label>
            <label>
              {t('ties.say')}
              <input value={x.say ?? ''} maxLength={300} placeholder={t('ties.sayExample')} onChange={(e) => change(k, { say: e.target.value || undefined })} />
            </label>
            <button type="button" className="danger small" aria-label={t('ties.drop', { n: k + 1 })} onClick={() => put(value.filter((_, i) => i !== k))}>
              ×
            </button>
          </div>
        </fieldset>
      ))}
      {value.length < 6 && (
        <div>
          <button type="button" className="small" onClick={() => put([...value, { who: '', bond: 'friend' }])}>
            {t('ties.add')}
          </button>
        </div>
      )}
    </section>
  );
}

/** The secret behind a dodged subject: told to who earned it, and to them only. */
function RevealFields({ value, start, names, onChange }: { value: Reveal | undefined; start: Reveal; names: { secrets: string[]; dialogues: string[] }; onChange: (v: Reveal | undefined) => void }) {
  if (!value)
    return (
      <button type="button" className="small" onClick={() => onChange(start)}>
        {t('narration.addReveal')}
      </button>
    );
  const set = (patch: Partial<Reveal>) => onChange({ ...value, ...patch });
  return (
    <div className="reveal">
      <p className="muted small">{t('narration.revealHint')}</p>
      <div className="field">
        <span className="label">{t('narration.revealWhen')}</span>
        <Conditions value={value.when} story={names} onChange={(when) => set({ when })} />
      </div>
      <label>
        {t('narration.revealSay')}
        <textarea rows={2} maxLength={300} value={value.say} placeholder={t('narration.revealExample')} onChange={(e) => set({ say: e.target.value })} />
      </label>
      <label>
        {t('cond.secretName')}
        <input value={value.id} onChange={(e) => set({ id: secretName(e.target.value) })} />
        <small>{t('narration.revealIdHint')}</small>
      </label>
      <div>
        <button type="button" className="danger small" onClick={() => onChange(undefined)}>
          {t('narration.dropReveal')}
        </button>
      </div>
    </div>
  );
}

/** Its story with each player, step by step: a player only goes forward. */
export function Arc({ value, onChange, dialogues = [], secrets = [] }: { value: Stage[]; onChange: (v: Stage[] | undefined) => void; dialogues?: string[]; secrets?: string[] }) {
  const { narrates } = useRights();
  const known = useSecrets();
  if (!narrates) return null;
  const put = (all: Stage[]) => onChange(all.length ? all : undefined);
  const change = (k: number, patch: Partial<Stage>) => put(value.map((s, i) => (i === k ? { ...s, ...patch } : s)));
  return (
    <section className="card-edit" aria-labelledby="arc-title">
      <h2 id="arc-title">{t('arc.title')}</h2>
      <p className="muted small">{t('arc.hint')}</p>
      {value.map((s, k) => (
        <fieldset key={k} className="stage">
          <legend>{t('arc.stage', { n: k + 1 })}</legend>
          <label>
            {t('arc.stageTitle')}
            <input value={s.title} maxLength={80} placeholder={t('arc.titleExample')} onChange={(e) => change(k, { title: e.target.value })} />
          </label>
          <div className="field">
            <span className="label">{t('arc.when')}</span>
            <Conditions value={s.when ?? []} story={{ secrets: [...known, ...secrets], dialogues }} onChange={(when) => change(k, { when: when.length ? when : undefined })} />
          </div>
          <label>
            {t('arc.told')}
            <textarea rows={2} maxLength={1000} value={s.told ?? ''} placeholder={t('arc.toldExample')} onChange={(e) => change(k, { told: e.target.value || undefined })} />
          </label>
          <div>
            <button type="button" className="danger small" onClick={() => put(value.filter((_, i) => i !== k))}>
              {t('arc.drop', { n: k + 1 })}
            </button>
          </div>
        </fieldset>
      ))}
      {value.length < 12 && (
        <div>
          <button type="button" className="small" onClick={() => put([...value, value.length ? { title: '', when: ['trust >= 20'] } : { title: '' }])}>
            {t('arc.add')}
          </button>
        </div>
      )}
    </section>
  );
}

/** Its story, its secrets, the team's notes: never told to a model nor to a player. */
export function Backstage({ value, onChange }: { value: BackstageForm | undefined; onChange: (v: BackstageForm | undefined) => void }) {
  const { narrates } = useRights();
  if (!narrates) return null;
  const put = (key: keyof BackstageForm, text: string) => {
    const next = { ...value, [key]: text || undefined };
    onChange(next.story || next.secrets || next.notes ? next : undefined);
  };
  const field = (key: keyof BackstageForm, label: string, rows: number) => (
    <label>
      {label}
      <textarea rows={rows} value={value?.[key] ?? ''} onChange={(e) => put(key, e.target.value)} />
    </label>
  );
  return (
    <section className="card-edit" aria-labelledby="backstage-title">
      <h2 id="backstage-title">{t('narration.backstage')}</h2>
      <p className="muted small">{t('narration.backstageHint')}</p>
      {field('story', t('narration.story'), 4)}
      {field('secrets', t('narration.secrets'), 3)}
      {field('notes', t('narration.notes'), 2)}
    </section>
  );
}
