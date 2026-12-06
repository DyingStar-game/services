// The rules of a mind: when something happens, what it does at once.
import { t } from '../i18n';
import { Conditions } from '../ui/Conditions';
import { NameField, Slider, rename } from './fields';
import {
  EFFECTS,
  TRIGGERS,
  effectKind,
  makeEffect,
  makeTrigger,
  triggerKind,
  type EffectKind,
  type MindForm,
  type RuleDef,
  type RuleEffect,
  type TriggerKind,
} from './model';

// ─── Rules ───────────────────────────────────────────────────────────────────

export const list = (s: string) =>
  s
    .split(',')
    .map((w) => w.trim())
    .filter(Boolean);

export function Rules({ m, onChange }: { m: MindForm; onChange: (m: MindForm) => void }) {
  const rules = m.rules ?? {};
  const set = (n: string, patch: Partial<RuleDef>) => onChange({ ...m, rules: { ...rules, [n]: { ...rules[n], ...patch } } });
  const setEffect = (n: string, i: number, e: RuleEffect) => set(n, { then: rules[n].then.map((x, j) => (j === i ? e : x)) });
  return (
    <div className="form">
      <p className="muted">
        {t('mind.ruleAddsReflex')} <strong>{t('mind.when')}</strong> {t('mind.somethingHappens')} <strong>{t('mind.ifWord')}</strong> {t('mind.situationAllows')}{' '}
        <strong>{t('mind.then')}</strong> {t('mind.npcSaysSomethingOpens')}
      </p>
      {Object.entries(rules).map(([n, r]) => {
        const tk = triggerKind(r.on);
        return (
          <div key={n} className="card-edit rule">
            <div className="row head">
              <NameField value={n} taken={Object.keys(rules)} onRename={(to) => onChange({ ...m, rules: rename(rules, n, to) })} />
              <button className="danger small" onClick={() => onChange({ ...m, rules: Object.fromEntries(Object.entries(rules).filter(([k]) => k !== n)) })}>
                {t('common.remove')}
              </button>
            </div>
            <input value={r.about ?? ''} placeholder={t('mind.whatRuleDoesFew')} onChange={(e) => set(n, { about: e.target.value || undefined })} />
            <div className="chain">
              <div className="node when-node">
                <div className="node-title">{t('mind.whenTitle')}</div>
                <select value={tk} onChange={(e) => set(n, { on: makeTrigger(e.target.value as TriggerKind) })}>
                  {TRIGGERS.map(([k, label]) => (
                    <option key={k} value={k}>
                      {t(label)}
                    </option>
                  ))}
                </select>
                {'hears' in r.on && (
                  <input value={r.on.hears.join(', ')} placeholder={t('mind.workMission')} onChange={(e) => set(n, { on: { hears: list(e.target.value) } })} />
                )}
                {'becomes' in r.on && (
                  <input value={r.on.becomes} placeholder={t('mind.urgentExample')} onChange={(e) => set(n, { on: { becomes: e.target.value } })} />
                )}
              </div>
              <div className="arrow">→</div>
              <div className="node if-node">
                <div className="node-title">{t('mind.if')}</div>
                <Conditions
                  value={r.when ?? []}
                  needs={Object.keys(m.needs ?? {})}
                  example={t('mind.alwaysShiftWorkNeed')}
                  onChange={(when) => set(n, { when })}
                />
              </div>
              <div className="arrow">→</div>
              <div className="node then-node">
                <div className="node-title">{t('mind.thenTitle')}</div>
                {r.then.map((e, i) => (
                  <EffectEditor
                    key={i}
                    e={e}
                    m={m}
                    onChange={(x) => setEffect(n, i, x)}
                    onRemove={() => set(n, { then: r.then.filter((_, j) => j !== i) })}
                  />
                ))}
                <select
                  value=""
                  onChange={(e) => e.target.value && set(n, { then: [...r.then, makeEffect(e.target.value as EffectKind, m)] })}
                >
                  <option value="">{t('mind.addEffect')}</option>
                  {EFFECTS.map(([k, label]) => (
                    <option key={k} value={k}>
                      {t(label)}
                    </option>
                  ))}
                </select>
              </div>
            </div>
            <Slider
              label={t('mind.noMoreThanOnce')}
              value={Math.round((r.cooldown ?? 60) / 60)}
              min={0}
              max={240}
              onChange={(v) => set(n, { cooldown: v * 60 })}
              hint={tk === 'meets_player' || tk === 'hears' ? t('mind.countedEachPlayer') : undefined}
            />
          </div>
        );
      })}
      <button
        onClick={() => {
          let i = 1;
          while (rules[`rule_${i}`]) i++;
          onChange({ ...m, rules: { ...rules, [`rule_${i}`]: { about: '', on: { meets: 'player' }, then: [{ say: t('mind.hello') }], cooldown: 300 } } });
        }}
      >
        {t('mind.rule')}
      </button>
    </div>
  );
}

export function EffectEditor({ e, m, onChange, onRemove }: { e: RuleEffect; m: MindForm; onChange: (e: RuleEffect) => void; onRemove: () => void }) {
  const k = effectKind(e);
  return (
    <div className="effect">
      <span className="effect-kind">{EFFECTS.find(([x]) => x === k) ? t(EFFECTS.find(([x]) => x === k)![1]) : k}</span>
      {'say' in e && <input value={e.say} placeholder={t('mind.welcomeVillage')} onChange={(x) => onChange({ say: x.target.value })} />}
      {'dialogue' in e && (
        <select value={e.dialogue} onChange={(x) => onChange({ dialogue: x.target.value })}>
          {(m.dialogues ?? []).length === 0 && <option value="">{t('mind.tickDialogueFirstDialogues')}</option>}
          {(m.dialogues ?? []).map((d) => (
            <option key={d} value={d}>
              {d}
            </option>
          ))}
        </select>
      )}
      {'want' in e && (
        <>
          <select value={e.want.goal} onChange={(x) => onChange({ want: { ...e.want, goal: x.target.value } })}>
            {Object.entries(m.goals).map(([g, def]) => (
              <option key={g} value={g}>
                {def.about || g}
              </option>
            ))}
          </select>
          <input
            type="number"
            min={0}
            max={100}
            title={t('mind.strengthWish')}
            value={Math.round((e.want.strength ?? 0.6) * 100)}
            onChange={(x) => onChange({ want: { ...e.want, strength: Number(x.target.value) / 100 } })}
          />
          <span className="muted small">%</span>
        </>
      )}
      {'set' in e && (
        <input
          value={Object.keys(e.set).join(', ')}
          placeholder="has.saw_player"
          onChange={(x) => onChange({ set: Object.fromEntries(list(x.target.value).map((f) => [f.startsWith('has.') ? f : `has.${f}`, true])) })}
        />
      )}
      <button className="icon" title={t('common.remove')} onClick={onRemove}>
        {t('common.text')}
      </button>
    </div>
  );
}
