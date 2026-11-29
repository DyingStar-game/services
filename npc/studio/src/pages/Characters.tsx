import { useEffect, useState } from 'react';
import { api, type ContentItem } from '../api';
import CharacterEditor from '../character/Editor';
import { NewCharacter, useTemplates } from '../character/NewCharacter';
import DialogueEditor from '../dialogue/Editor';
import { explain } from '../labels';
import { t } from '../i18n';
import { href, navigate } from '../router';
import { useDialogs } from '../ui/dialogs';
import { Notice, type Message } from '../ui/Notice';

/**
 * The characters (`#/characters`): each one a definition with its own mind and dialogues.
 * One opens in its editor; one of its dialogues on its canvas (`…/dialogues/<id>`).
 */
export default function Characters({ name, dialogue }: { name?: string; dialogue?: string }) {
  if (name && dialogue)
    return <DialogueEditor key={dialogue} name={dialogue} fresh={null} onClose={() => navigate({ page: 'characters', name })} />;
  if (name) return <CharacterEditor key={name} name={name} onClose={() => navigate({ page: 'characters' })} />;
  return <CharacterList />;
}

function CharacterList() {
  const [items, setItems] = useState<ContentItem[]>([]);
  const [creating, setCreating] = useState(false);
  const [message, setMessage] = useState<Message>(null);
  const templates = useTemplates();
  const dialogs = useDialogs();

  // The owner's characters only: the shipped definitions are templates (`#/templates`).
  const load = () =>
    api.content('definitions').then(
      (r) => setItems(r.items.filter((i) => i.own)),
      (e) => setMessage({ text: explain(e), bad: true }),
    );
  useEffect(() => {
    void load();
  }, []);

  const remove = async (i: ContentItem) => {
    const ok = await dialogs.confirm({
      title: t('characters.deleteTitle', { name: i.name }),
      body: t('characters.deleteBody'),
      confirm: t('common.delete'),
      danger: true,
    });
    if (!ok) return;
    try {
      await api.remove('definitions', i.name);
      setMessage({ text: t('library.deleted', { name: i.name }) });
      await load();
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };

  return (
    <section aria-labelledby="characters-title">
      <header className="bar">
        <h1 id="characters-title">{t('characters.title')}</h1>
        <div className="grow" />
        <button type="button" className="primary" aria-expanded={creating} onClick={() => setCreating(true)}>
          {t('characters.new')}
        </button>
      </header>
      <Notice message={message ?? (templates.error ? { text: templates.error, bad: true } : null)} onClose={() => setMessage(null)} />
      <p className="muted">{t('characters.intro')}</p>
      {creating && templates.items && <NewCharacter templates={templates.items} onCancel={() => setCreating(false)} />}
      {items.length === 0 ? (
        <p className="muted">{t('characters.none')}</p>
      ) : (
        <table className="list">
          <caption className="sr-only">{t('characters.title')}</caption>
          <tbody>
            {items.map((i) => (
              <tr key={i.name}>
                <th scope="row">
                  <a className="link" href={href({ page: 'characters', name: i.name })}>
                    {i.name}
                  </a>
                </th>
                <td>{i.own && <span className="tag mine">{t('library.yourVersion', { version: i.own.version })}</span>}</td>
                <td className="actions">
                  {i.own && (
                    <button type="button" className="danger" aria-label={t('library.deleteOf', { name: i.name })} onClick={() => void remove(i)}>
                      {i.template ? t('library.backToTemplate') : t('common.delete')}
                    </button>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}
