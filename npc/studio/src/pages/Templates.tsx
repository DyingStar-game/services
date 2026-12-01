import { useRef, useState } from 'react';
import { api, download } from '../api';
import { NewCharacter, useTemplates, type TemplateEntry } from '../character/NewCharacter';
import TemplateEditor from '../character/TemplateEditor';
import { validName } from '../character/model';
import { explain } from '../labels';
import { t } from '../i18n';
import { navigate } from '../router';
import { useDialogs } from '../ui/dialogs';
import { Notice, type Message } from '../ui/Notice';

/**
 * The templates (`#/templates`): whole characters to start from (a definition, a mind,
 * dialogues). Shipped with the client, or the owner's (`Save as a template` in a character).
 */
export default function Templates({ name }: { name?: string }) {
  if (name) return <TemplateEditor key={name} name={name} onClose={() => navigate({ page: 'templates' })} />;
  return <TemplateList />;
}

function TemplateList() {
  const { items, error, reload } = useTemplates();
  const [using, setUsing] = useState<string | null>(null);
  const [message, setMessage] = useState<Message>(null);
  const importInput = useRef<HTMLInputElement>(null);
  const dialogs = useDialogs();

  const remove = async (x: TemplateEntry) => {
    const ok = await dialogs.confirm({ title: t('templates.deleteTitle', { name: x.form.title || x.name }), body: t('templates.deleteBody'), confirm: t('common.delete'), danger: true });
    if (!ok) return;
    try {
      await api.remove('templates', x.name);
      setMessage({ text: t('library.deleted', { name: x.form.title || x.name }) });
      await reload();
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };

  const importFile = async (file: File) => {
    const taken = (items ?? []).map((x) => x.name);
    const name = await dialogs.prompt({
      title: t('library.importTitle'),
      label: t('library.nameLabel'),
      value: file.name.replace(/\.ya?ml$/, '').replace(/[^A-Za-z0-9_-]/g, '_'),
      confirm: t('library.nameConfirm'),
      validate: (v) => (!validName(v) ? t('library.nameContainsCharactersNot') : taken.includes(v) ? t('library.nameAlreadyTaken') : null),
    });
    if (!name) return;
    try {
      await api.importYaml('templates', await file.text(), name);
      setMessage({ text: t('library.imported', { name }) });
      await reload();
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };

  return (
    <section aria-labelledby="templates-title">
      <header className="bar">
        <h1 id="templates-title">{t('templates.title')}</h1>
        <div className="grow" />
        <button type="button" onClick={() => importInput.current?.click()}>
          {t('library.import')}
        </button>
        <input
          ref={importInput}
          type="file"
          accept=".yaml,.yml"
          hidden
          onChange={(e) => {
            const f = e.target.files?.[0];
            e.target.value = '';
            if (f) void importFile(f);
          }}
        />
      </header>
      <Notice message={message ?? (error ? { text: error, bad: true } : null)} onClose={() => setMessage(null)} />
      <p className="muted">{t('templates.intro')}</p>
      {using !== null && items && <NewCharacter templates={items} chosen={using} onCancel={() => setUsing(null)} />}
      {items?.length === 0 && <p className="muted">{t('templates.none')}</p>}
      <ul className="cards">
        {items?.map((x) => (
          <li key={x.name} className="card" aria-labelledby={`tpl-${x.name}`}>
            <h2 id={`tpl-${x.name}`}>{x.form.title || x.name}</h2>
            <div className="tags">
              <span className={`tag ${x.shipped ? '' : 'mine'}`}>{x.shipped ? t('character.shipped') : t('character.yours')}</span>
              {x.form.mind && <span className="tag">{t('character.withMind')}</span>}
              {!!x.form.dialogues?.length && <span className="tag">{t('character.withDialogues', { n: x.form.dialogues.length })}</span>}
            </div>
            {x.form.description && <p className="muted small">{x.form.description}</p>}
            <footer>
              <button type="button" className="primary" onClick={() => setUsing(x.name)}>
                {t('templates.use')}
              </button>
              <button type="button" aria-label={t('templates.editOf', { name: x.form.title || x.name })} onClick={() => navigate({ page: 'templates', name: x.name })}>
                {t('templates.edit')}
              </button>
              <button
                type="button"
                aria-label={t('library.exportOf', { name: x.name })}
                onClick={async () => {
                  try {
                    download(`${x.name}.yaml`, await api.exportYaml('templates', x.name), 'application/yaml');
                  } catch (e) {
                    setMessage({ text: explain(e), bad: true });
                  }
                }}
              >
                {t('library.export')}
              </button>
              {!x.shipped && (
                <button type="button" className="danger" aria-label={t('library.deleteOf', { name: x.name })} onClick={() => void remove(x)}>
                  {t('common.delete')}
                </button>
              )}
            </footer>
          </li>
        ))}
      </ul>
    </section>
  );
}
