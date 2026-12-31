import { useEffect, useId, useState } from 'react';
import { api } from '../api';
import { explain, label } from '../labels';
import { t, tx, type Key } from '../i18n';
import { navigate } from '../router';
import type { DefinitionForm } from '../definition/model';
import type { DialogueFile } from '../dialogue/model';
import type { MindForm } from '../mind/model';
import { SuggestPersona } from './SuggestPersona';
import { makeCharacter, toFile, toTemplate, type TemplateForm } from './model';

export type TemplateEntry = { name: string; shipped: boolean; form: TemplateForm };

/** The templates a character starts from: shipped ones and the owner's, read in full. */
export function useTemplates() {
  const [items, setItems] = useState<TemplateEntry[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const load = async () => {
    try {
      const list = (await api.content('templates')).items;
      const read = await Promise.all(
        list.map(async (i) => {
          const r = await api.get<TemplateForm>('templates', i.name);
          return r.form ? { name: i.name, shipped: i.template && !i.own, form: r.form } : null;
        }),
      );
      setItems(read.filter((x): x is TemplateEntry => !!x));
    } catch (e) {
      setItems([]);
      setError(explain(e));
    }
  };
  useEffect(() => {
    void load();
  }, []);
  return { items, error, reload: load };
}

/** Why a name is refused, in words. */
export class NameRefused extends Error {}

/**
 * A new character under `display` (its name in game), from a template or from nothing: its
 * own copies of the template's mind and dialogues, then itself; returns its key. The name
 * must be a first and a last name, free among this client's characters and NPCs and in the
 * whole game (asked of the gateway).
 */
export async function createCharacter(
  template: TemplateForm | null,
  display: string,
  note?: string,
  /** What the owner chose on the way: a line of persona, fixed traits. */
  chosen: { persona?: string; traits?: Record<string, number> } = {},
): Promise<string> {
  const [defs, minds, dialogues, inPlay, npcs] = await Promise.all([
    api.content('definitions'),
    api.content('minds'),
    api.content('dialogues'),
    api.definitions(),
    api.npcs(),
  ]);
  await ensureNameFree(display, inPlay.items, npcs.items);
  const names = (r: { items: { name: string }[] }) => r.items.map((i) => i.name);
  const made = makeCharacter(template, display, { definitions: names(defs), minds: names(minds), dialogues: names(dialogues) });
  if (chosen.persona?.trim()) made.definition.llm = { ...(made.definition.llm ?? {}), persona: chosen.persona.trim() };
  if (chosen.traits && Object.keys(chosen.traits).length) made.definition.traits = { ...(made.definition.traits ?? {}), ...chosen.traits };
  // What it names first: its dialogues, its mind, then itself.
  for (const dlg of made.dialogues) await api.save('dialogues', dlg.id, { form: dlg, note });
  if (made.mind) await api.save('minds', made.mind.name, { form: made.mind.form, note });
  await api.save('definitions', made.name, { form: made.definition, note });
  return made.name;
}

/**
 * Whether `display` may be a new NPC's name: a first and a last name, free among this
 * client's characters and NPCs, and in the whole game (asked of the gateway). Says why not.
 */
export async function ensureNameFree(
  display: string,
  characters?: { name: string }[],
  npcs?: { name: string }[],
): Promise<void> {
  const name = display.trim();
  if (name.split(/\s+/).length < 2) throw new NameRefused(t('characters.nameFirstLast'));
  const [own, held] = [characters ?? (await api.definitions()).items, npcs ?? (await api.npcs()).items];
  const same = (x: string) => x.trim().toLowerCase() === name.toLowerCase();
  if (own.some((x) => same(x.name)) || held.some((n) => same(n.name))) throw new NameRefused(t('characters.nameTaken', { name }));
  const check = await api.checkName(name);
  if (!check.free)
    throw new NameRefused(check.reason === 'invalid' ? t('characters.nameFirstLast') : t('characters.nameTakenInGame', { name }));
}

/** A character read whole: its definition, its mind, its dialogues. */
async function whole(key: string): Promise<[DefinitionForm, MindForm | null, DialogueFile[]]> {
  const def = await api.get<DefinitionForm>('definitions', key);
  if (!def.form) throw new Error(t('character.unreadable'));
  const mind = def.form.mind ? (await api.get<MindForm>('minds', def.form.mind)).form : null;
  const ids = [...new Set([...(def.form.dialogues ?? []), ...(mind?.dialogues ?? [])])];
  const forms = await Promise.all(ids.map((id) => api.get<DialogueFile>('dialogues', id).then((r) => r.form)));
  return [def.form, mind ?? null, forms.filter((f): f is DialogueFile => !!f)];
}

/** A character as a template: what makes others like it. */
export async function templateOf(key: string): Promise<TemplateForm> {
  const [def, mind, dialogues] = await whole(key);
  return toTemplate(def.name, def, mind, dialogues);
}

/** A character as a file, with all that is written of it. */
export const fileOf = async (key: string): Promise<TemplateForm> => toFile(...(await whole(key)));

/** The traits an owner may choose in the wizard: the mind's, with its own words for each end. */
function choosable(template: TemplateForm | null) {
  const traits = template?.mind?.traits ?? {};
  return Object.entries(traits)
    .filter(([, def]) => typeof def === 'object' && def !== null)
    .map(([key, def]) => ({ key, low: (def as { low?: string }).low, high: (def as { high?: string }).high }));
}

type Step = 'who' | 'role' | 'mood';
const STEPS: Step[] = ['who', 'role', 'mood'];
const STEP_LABEL: Record<Step, Key> = { who: tx('wizard.who'), role: tx('wizard.role'), mood: tx('wizard.mood') };

/**
 * A new character, in three steps: who it is (its name in game, proposed or typed, checked
 * with the game), what it is (a template to start from, or blank), and what it is like (a
 * line of character, its traits). It gets its own copies of the template's mind and
 * dialogues, then its editor opens.
 */
export function NewCharacter({ templates, chosen, onCancel }: { templates: TemplateEntry[]; chosen?: string; onCancel: () => void }) {
  const [step, setStep] = useState<Step>('who');
  const [pick, setPick] = useState<string>(chosen ?? '');
  const [display, setDisplay] = useState('');
  const [persona, setPersona] = useState('');
  /** Per trait: left to chance, or toward its low or its high end. */
  const [traits, setTraits] = useState<Record<string, 'low' | 'high'>>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const group = useId();
  const template = templates.find((x) => x.name === pick)?.form ?? null;
  const traitChoices = choosable(template);
  const at = STEPS.indexOf(step);

  const suggest = async () => {
    setBusy(true);
    setError(null);
    try {
      setDisplay((await api.suggestName()).name);
    } catch (e) {
      setError(explain(e));
    } finally {
      setBusy(false);
    }
  };

  /** From the name on: checked with the game before going on. */
  const next = async () => {
    setError(null);
    if (step === 'who') {
      setBusy(true);
      try {
        await ensureNameFree(display);
      } catch (e) {
        setError(e instanceof NameRefused ? e.message : explain(e));
        return;
      } finally {
        setBusy(false);
      }
    }
    setStep(STEPS[at + 1]);
  };

  const create = async () => {
    setBusy(true);
    setError(null);
    try {
      const fixed = Object.fromEntries(
        traitChoices.filter((c) => traits[c.key]).map((c) => [c.key, traits[c.key] === 'high' ? 0.85 : 0.15]),
      );
      const made = await createCharacter(template, display, pick ? t('character.madeFrom', { template: pick }) : undefined, {
        persona,
        traits: fixed,
      });
      navigate({ page: 'characters', name: made });
    } catch (e) {
      setError(e instanceof NameRefused ? e.message : explain(e));
      setBusy(false);
    }
  };

  return (
    <form
      className="panel wide new-character"
      aria-labelledby={`${group}-title`}
      onSubmit={(e) => {
        e.preventDefault();
        if (busy) return;
        if (step === 'mood') void create();
        else void next();
      }}
    >
      <h2 id={`${group}-title`}>{t('character.newTitle')}</h2>
      <ol className="steps" aria-label={t('wizard.steps')}>
        {STEPS.map((k, i) => (
          <li key={k} className={i === at ? 'on' : i < at ? 'done' : ''} aria-current={i === at ? 'step' : undefined}>
            {t(STEP_LABEL[k])}
          </li>
        ))}
      </ol>
      {step === 'who' && (
        <>
          <label>
            {t('definition.nameGame')}
            <input value={display} onChange={(e) => setDisplay(e.target.value)} placeholder={t('definition.firstLast')} autoFocus />
          </label>
          <div className="row-buttons">
            <button type="button" disabled={busy} onClick={() => void suggest()}>
              {t('wizard.suggest')}
            </button>
          </div>
          <p className="muted small">{t('wizard.nameHint')}</p>
        </>
      )}
      {step === 'role' && (
        <fieldset className="templates">
          <legend>{t('character.startFrom')}</legend>
          <label className={`template-card ${pick === '' ? 'on' : ''}`}>
            <input type="radio" name={group} checked={pick === ''} onChange={() => setPick('')} />
            <strong>{t('character.blank')}</strong>
            <span className="muted small">{t('character.blankHint')}</span>
          </label>
          {templates.map((x) => (
            <label key={x.name} className={`template-card ${pick === x.name ? 'on' : ''}`}>
              <input type="radio" name={group} checked={pick === x.name} onChange={() => setPick(x.name)} />
              <strong>{x.form.title || x.name}</strong>
              {x.form.description && <span className="muted small">{x.form.description}</span>}
              <span className="small">
                {x.shipped ? t('character.shipped') : t('character.yours')}
                {x.form.mind ? ` · ${t('character.withMind')}` : ''}
                {x.form.dialogues?.length ? ` · ${t('character.withDialogues', { n: x.form.dialogues.length })}` : ''}
              </span>
            </label>
          ))}
        </fieldset>
      )}
      {step === 'mood' && (
        <>
          <label>
            {t('wizard.persona')}
            <textarea rows={3} value={persona} onChange={(e) => setPersona(e.target.value)} placeholder={template?.definition.llm?.persona ?? t('wizard.personaExample')} />
          </label>
          <SuggestPersona name={display} current={persona} onPick={setPersona} />
          <p className="muted small">{t('wizard.personaHint')}</p>
          {traitChoices.map((c) => (
            <label key={c.key}>
              {label('trait', c.key)}
              <select value={traits[c.key] ?? ''} onChange={(e) =>
                  setTraits((x) => {
                    const { [c.key]: _, ...rest } = x;
                    return e.target.value ? { ...rest, [c.key]: e.target.value as 'low' | 'high' } : rest;
                  })
                }
              >
                <option value="">{t('wizard.byChance')}</option>
                <option value="low">{c.low ?? t('wizard.lowEnd')}</option>
                <option value="high">{c.high ?? t('wizard.highEnd')}</option>
              </select>
            </label>
          ))}
        </>
      )}
      {error && (
        <p className="notice bad" role="alert">
          {error}
        </p>
      )}
      <footer>
        <button type="button" onClick={onCancel}>
          {t('common.cancel')}
        </button>
        {at > 0 && (
          <button type="button" disabled={busy} onClick={() => setStep(STEPS[at - 1])}>
            {t('wizard.back')}
          </button>
        )}
        <button type="submit" className="primary" disabled={busy || (step === 'who' && !display.trim())}>
          {step === 'mood' ? (busy ? t('hub.creating') : t('character.create')) : t('wizard.next')}
        </button>
      </footer>
    </form>
  );
}
