import { useEffect, useRef, useState } from 'react';
import { api, download, live, type Npc, type Status } from '../api';
import { NewCharacter, useTemplates } from '../character/NewCharacter';
import { explain, goal, role, status as statusLabel } from '../labels';
import { t } from '../i18n';
import { href, navigate } from '../router';
import { useDialogs } from '../ui/dialogs';
import { Notice, type Message } from '../ui/Notice';

/**
 * My NPCs: each one a character (`#/characters/<key>`), played in game under its name, live;
 * a new one from a template and its name, pause, hand over, delete (the NPC and its
 * character). NPCs without a character of the owner's (received ones, the roles') too.
 */
export default function Hub({ status }: { status: Status | null }) {
  const [npcs, setNpcs] = useState<Npc[]>([]);
  /** The owner's characters: key and name in game. */
  const [chars, setChars] = useState<{ key: string; name: string }[]>([]);
  const [message, setMessage] = useState<Message>(null);
  const [creating, setCreating] = useState(false);
  const templates = useTemplates();
  const importInput = useRef<HTMLInputElement>(null);
  const dialogs = useDialogs();

  const loadChars = async () => {
    try {
      const [own, all] = await Promise.all([api.content('definitions'), api.definitions()]);
      const mine = new Set(own.items.filter((i) => i.own).map((i) => i.name));
      setChars(all.items.filter((d) => mine.has(d.key)).map((d) => ({ key: d.key, name: d.name })));
    } catch (e) {
      say(explain(e), true);
    }
  };
  useEffect(() => {
    api.npcs().then((r) => setNpcs(r.items), (e) => say(explain(e), true));
    void loadChars();
    return live(setNpcs, () => {});
  }, []);

  const say = (text: string, bad = false) => setMessage({ text, bad });
  const act = async (f: () => Promise<unknown>, done: string) => {
    try {
      await f();
      say(done);
      setNpcs((await api.npcs()).items);
    } catch (e) {
      say(explain(e), true);
    }
  };

  const handOver = async (n: Npc) => {
    try {
      const pkg = await api.exportNpc(n.id);
      download(`pnj-${n.name.replace(/\s+/g, '-').toLowerCase()}.json`, JSON.stringify(pkg, null, 2));
      say(t('hub.fileDownloadedWhoeverReceives', { name: n.name, v2: n.name }));
    } catch (e) {
      say(explain(e), true);
    }
  };

  const importFile = async (file: File) => {
    try {
      const pkg = JSON.parse(await file.text());
      const n = await api.importNpc(pkg);
      say(t('hub.nowYours', { name: n.name }));
      setNpcs((await api.npcs()).items);
    } catch (e) {
      say(e instanceof SyntaxError ? t('hub.fileNotExportedNpc') : explain(e), true);
    }
  };

  /**
   * Deleted for good, its name typed back first: its character first (the client would
   * make it again otherwise), then the NPC in game, with its memory.
   */
  const release = async (name: string, npc: Npc | undefined, character: string | undefined) => {
    const ok = await dialogs.confirm({
      title: t('hub.deleteTitle', { name }),
      body: t('hub.deleteBody'),
      confirm: t('hub.deleteForGood'),
      danger: true,
      typeToConfirm: name,
    });
    if (!ok) return;
    await act(async () => {
      if (character) await api.remove('definitions', character);
      if (npc) await api.release(npc.id);
    }, t('hub.nameDeleted', { name }));
    await loadChars();
  };

  const full = status ? status.npcs.held >= status.npcs.max : false;
  const keys = new Set(chars.map((c) => c.key));
  const others = npcs.filter((n) => !n.definition || !keys.has(n.definition));

  /** One card: a character and its NPC in game (if made yet), or an NPC alone. */
  const card = (key: string, name: string, n: Npc | undefined, character: string | undefined) => (
    <li key={key} className={`card ${n?.playing ? 'live' : ''}`} aria-labelledby={`npc-${key}`}>
      <h2 id={`npc-${key}`}>
        <a href={character ? href({ page: 'characters', name: character }) : href({ page: 'npc', id: n!.id })}>{name}</a>
      </h2>
      <div className="tags">
        {n?.role && <span className="tag">{role(n.role.role)}</span>}
        {!character && n?.definition && <span className="tag">{n.definitionName ?? n.definition}</span>}
        {n?.paused && <span className="tag warn">{t('hub.paused')}</span>}
        {n && !n.mayPlay && <span className="tag warn">{t('hub.blockedGame')}</span>}
      </div>
      <p className="now">
        {!n ? (
          <span className="muted">{t('hub.notInGameYet')}</span>
        ) : n.playing ? (
          statusLabel(n.status)
        ) : n.paused ? (
          t('hub.pausedNow')
        ) : (
          t('hub.outGame')
        )}
        {n?.playing && goal(n.goal) && <span className="muted"> {t('hub.wants')} {goal(n.goal)}</span>}
      </p>
      <footer>
        {character && (
          <button type="button" aria-label={t('hub.editOf', { name })} onClick={() => navigate({ page: 'characters', name: character })}>
            {t('hub.edit')}
          </button>
        )}
        {n &&
          (n.paused ? (
            <button type="button" aria-label={t('hub.resumeOf', { name })} onClick={() => act(() => api.resume(n.id), t('hub.resumes', { name }))}>
              {t('hub.resume')}
            </button>
          ) : (
            <button type="button" aria-label={t('hub.pauseOf', { name })} onClick={() => act(() => api.pause(n.id), t('hub.namePaused', { name }))}>
              {t('hub.pause')}
            </button>
          ))}
        {n && (
          <button type="button" aria-label={t('hub.giveOf', { name })} onClick={() => handOver(n)}>
            {t('hub.give')}
          </button>
        )}
        <button type="button" className="danger" aria-label={t('hub.deleteOf', { name })} onClick={() => void release(name, n, character)}>
          {t('common.delete')}
        </button>
      </footer>
    </li>
  );

  return (
    <section aria-labelledby="hub-title">
      <header className="bar">
        <h1 id="hub-title">{t('common.myNpcs')}</h1>
        <div className="grow" />
        <button type="button" onClick={() => importInput.current?.click()}>{t('hub.receiveNpc')}</button>
        <input
          ref={importInput}
          type="file"
          accept=".json"
          hidden
          onChange={(e) => {
            const f = e.target.files?.[0];
            e.target.value = '';
            if (f) void importFile(f);
          }}
        />
        <button type="button" className="primary" aria-expanded={creating} disabled={full} title={full ? t('hub.maximumNumberNpcsReached') : ''} onClick={() => setCreating(true)}>
          {t('hub.newNpc')}
        </button>
      </header>
      <Notice message={message ?? (templates.error ? { text: templates.error, bad: true } : null)} onClose={() => setMessage(null)} />
      <p className="muted">{t('hub.intro')}</p>
      {creating && templates.items && <NewCharacter templates={templates.items} onCancel={() => setCreating(false)} />}
      {chars.length === 0 && npcs.length === 0 && <p className="muted">{t('hub.noNpcYetCreate')}</p>}
      <ul className="cards" aria-label={t('common.myNpcs')}>
        {chars.map((c) => card(c.key, c.name, npcs.find((n) => n.definition === c.key), c.key))}
        {others.map((n) => card(n.id, n.name, n, undefined))}
      </ul>
    </section>
  );
}
