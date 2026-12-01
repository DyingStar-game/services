import { useEffect, useId, useState } from 'react';
import { api } from '../api';
import { explain } from '../labels';
import { t } from '../i18n';
import { navigate } from '../router';
import { makeCharacter, type TemplateForm } from './model';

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

/**
 * A new character: a template to start from (or blank), and its name in game. It gets its
 * own copies of the template's mind and dialogues, then its editor opens.
 */
export function NewCharacter({ templates, chosen, onCancel }: { templates: TemplateEntry[]; chosen?: string; onCancel: () => void }) {
  const [pick, setPick] = useState<string>(chosen ?? '');
  const [display, setDisplay] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const group = useId();
  const template = templates.find((x) => x.name === pick)?.form ?? null;

  const create = async () => {
    setBusy(true);
    setError(null);
    try {
      const [defs, minds, dialogues, inPlay, npcs] = await Promise.all([
        api.content('definitions'),
        api.content('minds'),
        api.content('dialogues'),
        api.definitions(),
        api.npcs(),
      ]);
      // Its name in game is its NPC's: no other character nor NPC of this client has it.
      const same = (x: string) => x.trim().toLowerCase() === display.trim().toLowerCase();
      if (inPlay.items.some((x) => same(x.name)) || npcs.items.some((n) => same(n.name))) {
        setError(t('characters.nameTaken', { name: display.trim() }));
        setBusy(false);
        return;
      }
      // The game's names: asked of the gateway (no NPC of the game may share one).
      const check = await api.checkName(display.trim());
      if (!check.free) {
        setError(check.reason === 'invalid' ? t('characters.nameFirstLast') : t('characters.nameTakenInGame', { name: display.trim() }));
        setBusy(false);
        return;
      }
      const names = (r: { items: { name: string }[] }) => r.items.map((i) => i.name);
      const made = makeCharacter(template, display, { definitions: names(defs), minds: names(minds), dialogues: names(dialogues) });
      const note = template ? t('character.madeFrom', { template: pick }) : undefined;
      // What it names first: its dialogues, its mind, then itself.
      for (const dlg of made.dialogues) await api.save('dialogues', dlg.id, { form: dlg, note });
      if (made.mind) await api.save('minds', made.mind.name, { form: made.mind.form, note });
      await api.save('definitions', made.name, { form: made.definition, note });
      navigate({ page: 'characters', name: made.name });
    } catch (e) {
      setError(explain(e));
      setBusy(false);
    }
  };

  return (
    <form
      className="panel wide new-character"
      aria-labelledby={`${group}-title`}
      onSubmit={(e) => {
        e.preventDefault();
        if (display.trim() && !busy) void create();
      }}
    >
      <h2 id={`${group}-title`}>{t('character.newTitle')}</h2>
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
      <label>
        {t('definition.nameGame')}
        <input value={display} onChange={(e) => setDisplay(e.target.value)} placeholder={t('definition.firstLast')} autoFocus />
      </label>
      {error && (
        <p className="notice bad" role="alert">
          {error}
        </p>
      )}
      <footer>
        <button type="button" onClick={onCancel}>
          {t('common.cancel')}
        </button>
        <button type="submit" className="primary" disabled={busy || !display.trim()}>
          {busy ? t('hub.creating') : t('character.create')}
        </button>
      </footer>
    </form>
  );
}
