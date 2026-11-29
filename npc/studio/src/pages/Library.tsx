import { useEffect, useRef, useState } from 'react';
import { api, download, type ContentItem } from '../api';
import { explain } from '../labels';
import { t } from '../i18n';

export type Kind = 'dialogues' | 'minds' | 'definitions';

const NAME = /^[A-Za-z0-9_-]{1,64}$/;

/**
 * The behaviours of a kind: shipped templates and the owner's own. Open one,
 * create one, duplicate one, export, import, go back to the template.
 */
export default function Library(props: {
  kind: Kind;
  title: string;
  intro: string;
  /** What a new one is made of; `null`: start from a duplicate only. */
  blank: ((name: string) => unknown) | null;
  /** Rename what names it inside its form (a dialogue's id). */
  rename?: (form: unknown, name: string) => unknown;
  onOpen: (name: string, fresh: unknown | null) => void;
}) {
  const [items, setItems] = useState<ContentItem[]>([]);
  const [message, setMessage] = useState<{ text: string; bad?: boolean } | null>(null);
  const importInput = useRef<HTMLInputElement>(null);
  const { kind } = props;

  const load = () => api.content(kind).then((r) => setItems(r.items), (e) => setMessage({ text: explain(e), bad: true }));
  useEffect(() => {
    load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [kind]);

  const askName = (suggest: string): string | null => {
    const name = prompt(t('Nom (lettres, chiffres, « _ » ou « - », sans espace ni accent) :'), suggest);
    if (!name) return null;
    if (!NAME.test(name)) {
      setMessage({ text: t('Ce nom contient des caractères non permis (espaces, accents…).'), bad: true });
      return null;
    }
    if (items.some((i) => i.name === name)) {
      setMessage({ text: t('Ce nom est déjà pris.'), bad: true });
      return null;
    }
    return name;
  };

  const duplicate = async (from: string) => {
    const name = askName(`${from}_copie`);
    if (!name) return;
    try {
      const src = await api.get(kind, from);
      const form = props.rename ? props.rename(src.form, name) : src.form;
      await api.save(kind, name, { form, note: t('copie de {from}', { from: from }) });
      setMessage({ text: t('« {name} » créé à partir de « {from} ».', { name: name, from: from }) });
      load();
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };

  const importFile = async (file: File) => {
    try {
      const name = kind === 'dialogues' ? undefined : (askName(file.name.replace(/\.ya?ml$/, '').replace(/[^A-Za-z0-9_-]/g, '_')) ?? undefined);
      if (kind !== 'dialogues' && !name) return;
      const r = await api.importYaml(kind, await file.text(), name);
      setMessage({ text: t('« {name} » importé.', { name: r.name }) });
      load();
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };

  return (
    <section>
      <header className="bar">
        <h1>{props.title}</h1>
        <div className="grow" />
        <button onClick={() => importInput.current?.click()}>{t('Importer…')}</button>
        <input ref={importInput} type="file" accept=".yaml,.yml" hidden onChange={(e) => e.target.files?.[0] && importFile(e.target.files[0])} />
        {props.blank && (
          <button
            className="primary"
            onClick={() => {
              const name = askName('mon_' + kind.slice(0, -1));
              if (name) props.onOpen(name, props.blank!(name));
            }}
          >
            {t('Nouveau')}
          </button>
        )}
      </header>
      {message && (
        <div className={`notice ${message.bad ? 'bad' : ''}`} onClick={() => setMessage(null)}>
          {message.text}
        </div>
      )}
      <p className="muted">{props.intro}</p>
      <table className="list">
        <tbody>
          {items.map((i) => (
            <tr key={i.name}>
              <td>
                <button className="link" onClick={() => props.onOpen(i.name, null)}>
                  {i.name}
                </button>
              </td>
              <td>
                {i.template && <span className="tag">{t('modèle')}</span>}
                {i.own && <span className="tag mine">{t('votre version')} {i.own.version}</span>}
              </td>
              <td className="muted">{i.usedBy.length ? t('utilisé par {v1}', { v1: i.usedBy.join(', ') }) : t('utilisé par aucun PNJ')}</td>
              <td className="actions">
                <button onClick={() => duplicate(i.name)}>{t('Dupliquer')}</button>
                <button onClick={async () => download(`${i.name}.yaml`, await api.exportYaml(kind, i.name), 'application/yaml')}>{t('Exporter')}</button>
                {i.own && (
                  <button
                    className="danger"
                    onClick={async () => {
                      if (!confirm(i.template ? t('Supprimer votre version de « {name} » et revenir au modèle ?', { name: i.name }) : t('Supprimer « {name} » ?', { name: i.name }))) return;
                      try {
                        await api.remove(kind, i.name);
                        load();
                      } catch (e) {
                        setMessage({ text: explain(e), bad: true });
                      }
                    }}
                  >
                    {i.template ? t('Revenir au modèle') : t('Supprimer')}
                  </button>
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}
