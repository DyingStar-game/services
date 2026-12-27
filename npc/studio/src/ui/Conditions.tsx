// Conditions as a sentence made of lists (« si compagnie est sous 40 »), not a line of code.
// A condition the lists cannot say stays a text line, so every condition remains possible.
import { useId } from 'react';
import { t } from '../i18n';
import { label } from '../labels';
import { formatCond, isStory, isTold, newCond, parseCond, startOf, STORY, TOLD, type Cond } from '../lib/conditions';
import { secretName } from '../lib/story';

type Props = {
  value: string[];
  onChange: (v: string[]) => void;
  /** The needs of the NPC's mind. */
  needs?: string[];
  /** The places the game knows. */
  places?: string[];
  /** What a free line looks like. */
  example?: string;
  /** Where a player's story counts (a dialogue, a secret, a step of an arc): the names it may use. */
  story?: { secrets: string[]; dialogues?: string[] };
};

export function Conditions({ value, onChange, needs = [], places = [], example, story }: Props) {
  const list = useId();
  const rows = value.map(parseCond);
  const set = (i: number, c: Cond) => onChange(value.map((v, j) => (j === i ? formatCond(c) : v)));
  const kinds: [Cond['kind'], string][] = [
    ...(needs.length ? ([['need', t('cond.need')]] as [Cond['kind'], string][]) : []),
    ...(places.length ? ([['at', t('cond.place')]] as [Cond['kind'], string][]) : []),
    ...(story ? [...STORY, ...TOLD].map((k) => [k, t(`cond.${k}`)] as [Cond['kind'], string]) : []),
    ['other', t('cond.other')],
  ];
  const first = story ? startOf('trust', needs, places) : newCond(needs, places);
  return (
    <div className="conditions" role="group" aria-label={t('mind.if')}>
      {rows.length === 0 && <span className="muted">{t('cond.always')}</span>}
      {rows.map((c, i) => (
        <div key={i} className="condition-row">
          <select
            aria-label={t('cond.kind')}
            value={c.kind}
            onChange={(e) => {
              set(i, startOf(e.target.value as Cond['kind'], needs, places));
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
          {isStory(c) && (
            <>
              <select aria-label={t('cond.op')} value={c.op} onChange={(e) => set(i, { ...c, op: e.target.value as '>=' | '<' })}>
                <option value=">=">{t('cond.atLeast')}</option>
                <option value="<">{t('cond.below')}</option>
              </select>
              <input
                type="number"
                min={c.kind === 'trust' ? -100 : 0}
                max={100}
                title={t(`cond.${c.kind}Hint`)}
                aria-label={t('cond.value')}
                value={c.value}
                onChange={(e) => set(i, { ...c, value: Math.round(Number(e.target.value)) })}
              />
            </>
          )}
          {isTold(c) && (
            <>
              <select aria-label={t('cond.said')} value={c.not ? 'not' : 'yes'} onChange={(e) => set(i, { ...c, not: e.target.value === 'not' })}>
                <option value="yes">{t('cond.yes')}</option>
                <option value="not">{t('cond.no')}</option>
              </select>
              <input
                aria-label={c.kind === 'done' ? t('cond.dialogueName') : t('cond.secretName')}
                placeholder={c.kind === 'done' ? t('cond.dialogueName') : t('cond.secretName')}
                list={`${list}-${c.kind === 'done' ? 'dialogues' : 'secrets'}`}
                value={c.id}
                onChange={(e) => set(i, { ...c, id: c.kind === 'done' ? e.target.value.trim() : secretName(e.target.value) })}
              />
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
      <button type="button" className="small" onClick={() => onChange([...value, formatCond(first)])}>
        {t('cond.add')}
      </button>
      {story && (
        <>
          <Names id={`${list}-secrets`} of={story.secrets} />
          <Names id={`${list}-dialogues`} of={story.dialogues ?? []} />
        </>
      )}
    </div>
  );
}

const Names = ({ id, of }: { id: string; of: string[] }) => (
  <datalist id={id}>
    {[...new Set(of)].sort().map((n) => (
      <option key={n} value={n} />
    ))}
  </datalist>
);
