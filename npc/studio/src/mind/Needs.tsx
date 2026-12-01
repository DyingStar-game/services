// The needs and the character of a mind.
import { t } from '../i18n';
import { NameField, Slider, rename } from './fields';
import { type MindForm, type Need, type TraitDef } from './model';

// ─── Needs ───────────────────────────────────────────────────────────────────

export function Needs({ m, onChange }: { m: MindForm; onChange: (m: MindForm) => void }) {
  const needs = m.needs ?? {};
  const set = (n: string, patch: Partial<Need>) => onChange({ ...m, needs: { ...needs, [n]: { ...needs[n], ...patch } } });
  return (
    <div className="form">
      <p className="muted">
        {t('mind.needGoesUpDown')}
      </p>
      {Object.entries(needs).map(([n, d]) => (
        <div key={n} className="card-edit">
          <div className="row head">
            <NameField value={n} taken={Object.keys(needs)} onRename={(to) => onChange({ ...m, needs: rename(needs, n, to) })} />
            <button className="danger small" onClick={() => onChange({ ...m, needs: Object.fromEntries(Object.entries(needs).filter(([k]) => k !== n)) })}>
              {t('common.remove')}
            </button>
          </div>
          <Slider label={t('mind.start')} value={d.start ?? 0} min={0} max={100} onChange={(v) => set(n, { start: v })} />
          <Slider
            label={t('mind.perGameHour')}
            value={d.per_hour ?? 0}
            min={-20}
            max={20}
            step={0.5}
            onChange={(v) => set(n, { per_hour: v })}
            hint={(d.per_hour ?? 0) >= 0 ? t('mind.risesOverTimeHunger') : t('mind.fallsOverTimeWish')}
          />
          <div className="row">
            <label>
              {t('mind.whenHighNpcFeels')}
              <input value={d.high ?? ''} placeholder={t('mind.highExample')} onChange={(e) => set(n, { high: e.target.value || undefined })} />
            </label>
            <label>
              {t('mind.whenLow')}
              <input value={d.low ?? ''} placeholder={t('mind.feelLonely')} onChange={(e) => set(n, { low: e.target.value || undefined })} />
            </label>
          </div>
        </div>
      ))}
      <button
        onClick={() => {
          let i = 1;
          while (needs[`need_${i}`]) i++;
          onChange({ ...m, needs: { ...needs, [`need_${i}`]: { start: 20, per_hour: 2 } } });
        }}
      >
        {t('mind.need')}
      </button>
    </div>
  );
}

// ─── Character ───────────────────────────────────────────────────────────────

export function Traits({ m, onChange }: { m: MindForm; onChange: (m: MindForm) => void }) {
  const traits = m.traits ?? {};
  const set = (n: string, t: TraitDef) => onChange({ ...m, traits: { ...traits, [n]: t } });
  return (
    <div className="form">
      <p className="muted">
        {t('mind.eachNpcDrawsCharacter')}
      </p>
      {Object.entries(traits).map(([n, def]) => {
        const r = typeof def === 'number' ? { min: def, max: def } : def;
        return (
          <div key={n} className="card-edit">
            <div className="row head">
              <NameField value={n} taken={Object.keys(traits)} onRename={(to) => onChange({ ...m, traits: rename(traits, n, to) })} />
              <button className="danger small" onClick={() => onChange({ ...m, traits: Object.fromEntries(Object.entries(traits).filter(([k]) => k !== n)) })}>
                {t('common.remove')}
              </button>
            </div>
            <div className="row">
              <Slider label={t('mind.least')} value={r.min ?? 0} min={0} max={1} step={0.05} onChange={(v) => set(n, { ...r, min: v })} />
              <Slider label={t('mind.most')} value={r.max ?? 1} min={0} max={1} step={0.05} onChange={(v) => set(n, { ...r, max: v })} />
            </div>
            <div className="row">
              <label>
                {t('mind.whenHigh')}
                <input value={r.high ?? ''} placeholder={t('mind.talkativeWarm')} onChange={(e) => set(n, { ...r, high: e.target.value || undefined })} />
              </label>
              <label>
                {t('mind.whenLowIs')}
                <input value={r.low ?? ''} placeholder={t('mind.reserved')} onChange={(e) => set(n, { ...r, low: e.target.value || undefined })} />
              </label>
            </div>
          </div>
        );
      })}
      <button
        onClick={() => {
          let i = 1;
          while (traits[`trait_${i}`]) i++;
          onChange({ ...m, traits: { ...traits, [`trait_${i}`]: { min: 0.2, max: 0.8 } } });
        }}
      >
        {t('mind.trait')}
      </button>
    </div>
  );
}
