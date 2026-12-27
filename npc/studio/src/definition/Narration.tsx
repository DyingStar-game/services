// What the narration writes over what a character is: the subjects it dodges, and its backstage. The same fields for a
// character and for a notable's portrait.
import { t } from '../i18n';
import { useRights } from '../rights';
import { WordsInput } from '../ui/WordsInput';
import type { Backstage as BackstageForm, Dodge } from './model';

/** The subjects it does not talk about, and what it says instead: works with no model. */
export function Dodges({ value, onChange }: { value: Dodge[]; onChange: (v: Dodge[] | undefined) => void }) {
  const put = (all: Dodge[]) => onChange(all.length ? all : undefined);
  const change = (k: number, patch: Partial<Dodge>) => put(value.map((d, i) => (i === k ? { ...d, ...patch } : d)));
  return (
    <section className="card-edit" aria-labelledby="dodges-title">
      <h2 id="dodges-title">{t('narration.dodges')}</h2>
      <p className="muted small">{t('narration.dodgesHint')}</p>
      {value.map((d, k) => (
        <fieldset key={k} className="row dodge">
          <legend className="sr-only">{t('narration.dodge', { n: k + 1 })}</legend>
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
