import { useEffect, useRef, useState } from 'react';
import { api, download, type ContentItem } from '../api';
import { explain } from '../labels';
import { t } from '../i18n';
import { href, keepDraft, navigate } from '../router';
import { useDialogs } from '../ui/dialogs';
import { Notice, type Message } from '../ui/Notice';

/** The shared behaviours listed here (characters and templates have their own pages). */
export type Kind = 'minds' | 'dialogues';

const NAME = /^[A-Za-z0-9_-]{1,64}$/;

/**
 * The behaviours of a kind: shipped templates and the owner's own. Open one (its address),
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
}) {
  const [items, setItems] = useState<ContentItem[]>([]);
  const [message, setMessage] = useState<Message>(null);
  const importInput = useRef<HTMLInputElement>(null);
  const dialogs = useDialogs();
  const { kind } = props;

  const load = () => api.content(kind).then((r) => setItems(r.items), (e) => setMessage({ text: explain(e), bad: true }));
  useEffect(() => {
    load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [kind]);

  /** A free name, asked for (its rules said as it is typed). */
  const askName = (title: string, suggest: string) =>
    dialogs.prompt({
      title,
      label: t('library.nameLabel'),
      value: suggest,
      confirm: t('library.nameConfirm'),
      validate: (name) =>
        !NAME.test(name) ? t('library.nameContainsCharactersNot') : items.some((i) => i.name === name) ? t('library.nameAlreadyTaken') : null,
    });

  const duplicate = async (from: string) => {
    const name = await askName(t('library.duplicateTitle', { name: from }), `${from}_copy`);
    if (!name) return;
    try {
      const src = await api.get(kind, from);
      const form = props.rename ? props.rename(src.form, name) : src.form;
      await api.save(kind, name, { form, note: t('library.copy', { from }) });
      setMessage({ text: t('library.createdFrom', { name, from }) });
      load();
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };

  const importFile = async (file: File) => {
    try {
      const yaml = await file.text();
      // A dialogue is named by its id; anything else is named here.
      let name: string | undefined;
      if (kind !== 'dialogues') {
        const asked = await askName(t('library.importTitle'), file.name.replace(/\.ya?ml$/, '').replace(/[^A-Za-z0-9_-]/g, '_'));
        if (!asked) return;
        name = asked;
      }
      const r = await api.importYaml(kind, yaml, name);
      setMessage({ text: t('library.imported', { name: r.name }) });
      load();
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };

  const remove = async (i: ContentItem) => {
    const ok = await dialogs.confirm(
      i.template
        ? { title: t('library.backToTemplateTitle', { name: i.name }), body: t('library.backToTemplateBody'), confirm: t('library.backToTemplate'), danger: true }
        : { title: t('library.deleteTitle', { name: i.name }), body: t('library.deleteBody'), confirm: t('common.delete'), danger: true },
    );
    if (!ok) return;
    try {
      await api.remove(kind, i.name);
      setMessage({ text: i.template ? t('library.backToTemplateDone', { name: i.name }) : t('library.deleted', { name: i.name }) });
      load();
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };

  const create = async () => {
    if (!props.blank) return;
    const name = await askName(t('library.newTitle'), 'my_' + kind.slice(0, -1));
    if (!name) return;
    keepDraft(kind, name, props.blank(name));
    navigate({ page: kind, name });
  };

  return (
    <section aria-labelledby="library-title">
      <header className="bar">
        <h1 id="library-title">{props.title}</h1>
        <div className="grow" />
        <button type="button" onClick={() => importInput.current?.click()}>
          {t('library.import')}
        </button>
        <input
          ref={importInput}
          type="file"
          accept=".yaml,.yml"
          hidden
          aria-label={t('library.import')}
          onChange={(e) => {
            const f = e.target.files?.[0];
            e.target.value = '';
            if (f) void importFile(f);
          }}
        />
        {props.blank && (
          <button type="button" className="primary" onClick={() => void create()}>
            {t('library.new')}
          </button>
        )}
      </header>
      <Notice message={message} onClose={() => setMessage(null)} />
      <p className="muted">{props.intro}</p>
      <table className="list">
        <caption className="sr-only">{props.title}</caption>
        <thead className="sr-only">
          <tr>
            <th scope="col">{t('library.colName')}</th>
            <th scope="col">{t('library.colVersion')}</th>
            <th scope="col">{t('library.colUsedBy')}</th>
            <th scope="col">{t('library.colActions')}</th>
          </tr>
        </thead>
        <tbody>
          {items.map((i) => (
            <tr key={i.name}>
              <th scope="row">
                <a className="link" href={href({ page: kind, name: i.name })}>
                  {i.name}
                </a>
              </th>
              <td>
                {i.template && <span className="tag">{t('common.template')}</span>}
                {i.own && <span className="tag mine">{t('library.yourVersion', { version: i.own.version })}</span>}
              </td>
              <td className="muted">{i.usedBy.length ? t('library.usedBy', { v1: i.usedBy.join(', ') }) : t('library.usedNoNpc')}</td>
              <td className="actions">
                <button type="button" onClick={() => void duplicate(i.name)} aria-label={t('library.duplicateOf', { name: i.name })}>
                  {t('library.duplicate')}
                </button>
                <button
                  type="button"
                  aria-label={t('library.exportOf', { name: i.name })}
                  onClick={async () => {
                    try {
                      download(`${i.name}.yaml`, await api.exportYaml(kind, i.name), 'application/yaml');
                    } catch (e) {
                      setMessage({ text: explain(e), bad: true });
                    }
                  }}
                >
                  {t('library.export')}
                </button>
                {i.own && (
                  <button
                    type="button"
                    className="danger"
                    aria-label={i.template ? t('library.backToTemplateOf', { name: i.name }) : t('library.deleteOf', { name: i.name })}
                    onClick={() => void remove(i)}
                  >
                    {i.template ? t('library.backToTemplate') : t('common.delete')}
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
