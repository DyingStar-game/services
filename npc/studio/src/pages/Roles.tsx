import { useEffect, useState } from 'react';
import { api, type ContentItem } from '../api';
import { explain, label } from '../labels';
import MindEditor from '../mind/Editor';
import { t } from '../i18n';
import { href, navigate } from '../router';
import { Notice, type Message } from '../ui/Notice';

/** The minds the roles play (`role villager`, `role storekeeper`), on a client that plays roles. */
const isRoles = (i: ContentItem) => i.usedBy.some((u) => u.startsWith('role '));

/**
 * The roles (`#/roles`): on a client that plays roles (the cluster's), the minds of its
 * villagers and storekeepers. A player's characters have their own minds, in them.
 */
export default function Roles({ name }: { name?: string }) {
  if (name) return <MindEditor key={name} name={name} fresh={null} onClose={() => navigate({ page: 'roles' })} />;
  return <RoleList />;
}

function RoleList() {
  const [items, setItems] = useState<ContentItem[] | null>(null);
  const [message, setMessage] = useState<Message>(null);
  useEffect(() => {
    api.content('minds').then(
      (r) => setItems(r.items.filter(isRoles)),
      (e) => setMessage({ text: explain(e), bad: true }),
    );
  }, []);
  return (
    <section aria-labelledby="roles-title">
      <header className="bar">
        <h1 id="roles-title">{t('roles.title')}</h1>
      </header>
      <Notice message={message} onClose={() => setMessage(null)} />
      <p className="muted">{t('roles.intro')}</p>
      {items?.length === 0 && <p className="muted">{t('roles.none')}</p>}
      <table className="list">
        <caption className="sr-only">{t('roles.title')}</caption>
        <tbody>
          {items?.map((i) => (
            <tr key={i.name}>
              <th scope="row">
                <a className="link" href={href({ page: 'roles', name: i.name })}>
                  {label('role', i.name)}
                </a>
              </th>
              <td className="muted">{i.usedBy.join(', ')}</td>
              <td>{i.own ? <span className="tag mine">{t('library.yourVersion', { version: i.own.version })}</span> : <span className="tag">{t('common.template')}</span>}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}
