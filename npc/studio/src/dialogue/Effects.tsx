// What a line changes, without code: a fact the NPC keeps in mind, or a secret this player now knows.
import { useId } from 'react';
import { t } from '../i18n';
import { secretName, useSecrets } from '../lib/story';

const PREFIXES = ['has', 'knows'] as const;

export function Effects({ value, onChange }: { value: Record<string, unknown>; onChange: (v: Record<string, unknown> | undefined) => void }) {
  const list = useId();
  const secrets = useSecrets();
  const rows = Object.entries(value).map(([key, v]) => {
    const prefix = PREFIXES.find((p) => key.startsWith(`${p}.`)) ?? 'has';
    return { prefix, name: key.startsWith(`${prefix}.`) ? key.slice(prefix.length + 1) : key, v };
  });
  type Row = (typeof rows)[number];
  const put = (all: Row[]) => onChange(all.length ? Object.fromEntries(all.map((r) => [`${r.prefix}.${r.name}`, r.v])) : undefined);
  const change = (i: number, patch: Partial<Row>) => {
    const next = rows.map((r, j) => (j === i ? { ...r, ...patch } : r));
    // Two rows of one name would be one: the change waits for another name.
    if (new Set(next.map((r) => `${r.prefix}.${r.name}`)).size === next.length) put(next);
  };
  return (
    <div className="conditions" role="group" aria-label={t('dialogue.whatLineChangesNpc')}>
      {rows.map((r, i) => (
        <div key={i} className="condition-row">
          <select aria-label={t('effect.kind')} value={r.prefix} onChange={(e) => change(i, { prefix: e.target.value as Row['prefix'], v: e.target.value === 'knows' ? true : r.v })}>
            <option value="has">{t('effect.has')}</option>
            <option value="knows">{t('effect.knows')}</option>
          </select>
          <input
            aria-label={r.prefix === 'knows' ? t('cond.secretName') : t('effect.name')}
            placeholder={r.prefix === 'knows' ? t('cond.secretName') : t('effect.name')}
            list={r.prefix === 'knows' ? list : undefined}
            value={r.name}
            onChange={(e) => change(i, { name: secretName(e.target.value) })}
          />
          {r.prefix === 'has' &&
            (typeof r.v === 'number' ? (
              <input type="number" aria-label={t('cond.value')} value={r.v} onChange={(e) => change(i, { v: Math.round(Number(e.target.value)) })} />
            ) : (
              <select aria-label={t('cond.value')} value={r.v ? 'yes' : 'no'} onChange={(e) => change(i, { v: e.target.value === 'number' ? 1 : e.target.value === 'yes' })}>
                <option value="yes">{t('effect.yes')}</option>
                <option value="no">{t('effect.no')}</option>
                <option value="number">{t('effect.number')}</option>
              </select>
            ))}
          <button type="button" className="icon" title={t('common.remove')} onClick={() => put(rows.filter((_, j) => j !== i))}>
            ×
          </button>
        </div>
      ))}
      <button type="button" className="small" disabled={rows.some((r) => !r.name)} onClick={() => put([...rows, { prefix: 'has', name: '', v: true }])}>
        {t('effect.add')}
      </button>
      <datalist id={list}>
        {secrets.map((s) => (
          <option key={s} value={s} />
        ))}
      </datalist>
    </div>
  );
}
