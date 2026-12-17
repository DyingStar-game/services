// Conditions as a sentence made of lists (« si compagnie est sous 40 »), not a line of code.
// A condition the lists cannot say stays a text line, so every condition remains possible.
import { t } from '../i18n';
import { label } from '../labels';
import { formatCond, newCond, parseCond, type Cond } from '../lib/conditions';

type Props = {
  value: string[];
  onChange: (v: string[]) => void;
  /** The needs of the NPC's mind. */
  needs?: string[];
  /** The places the game knows. */
  places?: string[];
  /** What a free line looks like. */
  example?: string;
};

export function Conditions({ value, onChange, needs = [], places = [], example }: Props) {
  const rows = value.map(parseCond);
  const set = (i: number, c: Cond) => onChange(value.map((v, j) => (j === i ? formatCond(c) : v)));
  const kinds: [Cond['kind'], string][] = [
    ...(needs.length ? ([['need', t('cond.need')]] as [Cond['kind'], string][]) : []),
    ...(places.length ? ([['at', t('cond.place')]] as [Cond['kind'], string][]) : []),
    ['other', t('cond.other')],
  ];
  return (
    <div className="conditions" role="group" aria-label={t('mind.if')}>
      {rows.length === 0 && <span className="muted">{t('cond.always')}</span>}
      {rows.map((c, i) => (
        <div key={i} className="condition-row">
          <select
            aria-label={t('cond.kind')}
            value={c.kind}
            onChange={(e) => {
              const k = e.target.value as Cond['kind'];
              set(i, k === 'need' ? newCond(needs, []) : k === 'at' ? newCond([], places) : { kind: 'other', text: '' });
            }}
          >
            {kinds.map(([k, w]) => (
              <option key={k} value={k}>
                {w}
              </option>
            ))}
            {!kinds.some(([k]) => k === c.kind) && <option value={c.kind}>{t('cond.other')}</option>}
          </select>
          {c.kind === 'need' && (
            <>
              <select aria-label={t('cond.need')} value={c.need} onChange={(e) => set(i, { ...c, need: e.target.value })}>
                {[...new Set([...needs, c.need])].map((n) => (
                  <option key={n} value={n}>
                    {label('need', n)}
                  </option>
                ))}
              </select>
              <select aria-label={t('cond.op')} value={c.op} onChange={(e) => set(i, { ...c, op: e.target.value as '<' | '>' })}>
                <option value="<">{t('cond.below')}</option>
                <option value=">">{t('cond.above')}</option>
              </select>
              <input
                type="number"
                min={0}
                max={100}
                aria-label={t('cond.value')}
                value={c.value}
                onChange={(e) => set(i, { ...c, value: Number(e.target.value) })}
              />
            </>
          )}
          {c.kind === 'at' && (
            <>
              <select aria-label={t('cond.is')} value={c.not ? 'not' : 'at'} onChange={(e) => set(i, { ...c, not: e.target.value === 'not' })}>
                <option value="at">{t('cond.isAt')}</option>
                <option value="not">{t('cond.isNotAt')}</option>
              </select>
              <select aria-label={t('cond.place')} value={c.place} onChange={(e) => set(i, { ...c, place: e.target.value })}>
                {[...new Set([...places, c.place])].map((p) => (
                  <option key={p} value={p}>
                    {label('place', p)}
                  </option>
                ))}
              </select>
            </>
          )}
          {c.kind === 'other' && (
            <input aria-label={t('cond.other')} value={c.text} placeholder={example} onChange={(e) => set(i, { kind: 'other', text: e.target.value })} />
          )}
          <button type="button" className="icon" title={t('common.remove')} onClick={() => onChange(value.filter((_, j) => j !== i))}>
            ×
          </button>
        </div>
      ))}
      <button type="button" className="small" onClick={() => onChange([...value, formatCond(newCond(needs, places))])}>
        {t('cond.add')}
      </button>
    </div>
  );
}
