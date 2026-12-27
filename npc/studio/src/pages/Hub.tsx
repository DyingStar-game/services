import { useEffect, useRef, useState } from 'react';
import { api, download, live, type Npc, type Status } from '../api';
import { Dashboard } from './Dashboard';
import { NewCharacter, createCharacter, fileOf, templateOf, useTemplates } from '../character/NewCharacter';
import { readFile } from '../character/model';
import { useMode } from '../mode';
import { explain, goal, label, role, status as statusLabel, postLabel } from '../labels';
import { t } from '../i18n';
import type { DefinitionForm } from '../definition/model';
import { href, navigate, type Kind } from '../router';
import { useRights } from '../rights';
import { useDialogs } from '../ui/dialogs';
import { Notice, type Message } from '../ui/Notice';

/** What a deleted character leaves behind: its mind and dialogues, when nobody else uses them (and none is shipped). */
async function dropLeft(mind: string | undefined, dialogues: string[]) {
  const drop = async (kind: Kind, names: string[]) => {
    const all = (await api.content(kind)).items;
    for (const n of names) if (all.some((i) => i.name === n && i.own && !i.template && !i.usedBy.length)) await api.remove(kind, n).catch(() => undefined);
  };
  const its = mind ? (await api.get<{ dialogues?: string[] }>('minds', mind).catch(() => null))?.form?.dialogues : undefined;
  if (mind) await drop('minds', [mind]);
  await drop('dialogues', [...new Set([...dialogues, ...(its ?? [])])]);
}

/**
 * My NPCs: each one a character (`#/characters/<key>`), played in game under its name, live;
 * a new one from a template and its name, pause, hand over, delete (the NPC and its
 * character). NPCs without a character of the owner's (received ones, the roles') too.
 */
export default function Hub({ status }: { status: Status | null }) {
  const [npcs, setNpcs] = useState<Npc[]>([]);
  /** The owner's characters: key and name in game. */
  const [chars, setChars] = useState<{ key: string; name: string }[]>([]);
  const [proposed, setProposed] = useState<Set<string>>(new Set());
  const [message, setMessage] = useState<Message>(null);
  const [creating, setCreating] = useState(false);
  // Finding one among many: a word, and what it does now.
  const [q, setQ] = useState('');
  const [onOff, setOnOff] = useState<'all' | 'on' | 'off'>('all');
  const [inGame, setInGame] = useState<'all' | 'in' | 'out'>('all');
  const [roleOf, setRoleOf] = useState('');
  const templates = useTemplates();
  const rights = useRights();
  const importInput = useRef<HTMLInputElement>(null);
  const sheetInput = useRef<HTMLInputElement>(null);
  const advanced = useMode() === 'advanced';
  const dialogs = useDialogs();

  const loadChars = async () => {
    try {
      const [own, all] = await Promise.all([api.content('definitions'), api.definitions()]);
      const mine = new Set(own.items.filter((i) => i.own).map((i) => i.name));
      const inUse = all.items.filter((d) => mine.has(d.key)).map((d) => ({ key: d.key, name: d.name }));
      // A narrator's new characters, not in use yet: theirs to go on with.
      const known = new Set(all.items.map((d) => d.key));
      const waiting = own.items.filter((i) => i.proposed && !known.has(i.name));
      const read = await Promise.all(waiting.map(async (i) => ({ key: i.name, name: (await api.get<{ name: string }>('definitions', i.name)).form?.name ?? i.name })));
      setProposed(new Set(own.items.filter((i) => i.proposed).map((i) => i.name)));
      setChars([...inUse, ...read]);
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
      if (character) {
        const its = (await api.get<DefinitionForm>('definitions', character).catch(() => null))?.form;
        await api.remove('definitions', character);
        await dropLeft(its?.mind, its?.dialogues ?? []);
      }
      if (npc) await api.release(npc.id);
    }, t('hub.nameDeleted', { name }));
    await loadChars();
  };

  /** A character somebody wrote, from its file: a new one, under the name it has or another. */
  const importSheet = async (file: File) => {
    try {
      const form = readFile(await file.text());
      const display = await dialogs.prompt({
        title: t('hub.importSheet'),
        label: t('definition.nameGame'),
        value: form.definition.name,
        confirm: t('character.create'),
        validate: (v) => (v.trim().split(/\s+/).length < 2 ? t('characters.nameFirstLast') : null),
      });
      if (!display) return;
      navigate({ page: 'characters', name: await createCharacter(form, display.trim(), t('character.fromFile', { file: file.name })) });
    } catch (e) {
      say(explain(e), true);
    }
  };
  const exportSheet = async (key: string) => {
    try {
      download(`${key}.json`, JSON.stringify(await fileOf(key), null, 2));
    } catch (e) {
      say(explain(e), true);
    }
  };

  /** The same character under another name: its mind and dialogues copied, its own NPC. */
  const duplicate = async (key: string, from: string) => {
    const display = await dialogs.prompt({
      title: t('hub.duplicateTitle', { name: from }),
      label: t('definition.nameGame'),
      value: '',
      confirm: t('hub.duplicate'),
      validate: (v) => (v.trim().split(/\s+/).length < 2 ? t('characters.nameFirstLast') : null),
    });
    if (!display) return;
    try {
      const made = await createCharacter(await templateOf(key), display.trim(), t('hub.copyOf', { name: from }));
      navigate({ page: 'characters', name: made });
    } catch (e) {
      say(explain(e), true);
    }
  };

  /** Several copies at once, each with a name the game suggests: to populate a village. */
  const duplicateMany = async (key: string, from: string) => {
    const room = status ? Math.max(0, status.npcs.max - status.npcs.held) : 1;
    const asked = await dialogs.prompt({
      title: t('hub.duplicateManyTitle', { name: from }),
      label: t('hub.howManyCopies', { max: room }),
      value: '',
      confirm: t('hub.duplicateMany'),
      validate: (v) => (/^\d+$/.test(v.trim()) && Number(v) >= 1 && Number(v) <= room ? null : t('hub.copiesBetween', { max: room })),
    });
    if (!asked) return;
    try {
      const template = await templateOf(key);
      const used = new Set(chars.map((c) => c.name.toLowerCase()));
      for (let i = 0; i < Number(asked); i++) {
        let name = '';
        for (let tries = 0; tries < 5 && (!name || used.has(name.toLowerCase())); tries++) name = (await api.suggestName()).name;
        if (!name || used.has(name.toLowerCase())) throw new Error(t('hub.noFreeName'));
        used.add(name.toLowerCase());
        await createCharacter(template, name, t('hub.copyOf', { name: from }));
      }
      say(t('hub.copiesMade', { n: Number(asked), name: from }));
    } catch (e) {
      say(explain(e), true);
    }
    await loadChars();
  };

  const full = status ? status.npcs.held >= status.npcs.max : false;
  const keys = new Set(chars.map((c) => c.key));
  const others = npcs.filter((n) => !n.definition || !keys.has(n.definition));
  const entries = [
    ...chars.map((c) => ({ key: c.key, name: c.name, npc: npcs.find((n) => n.definition === c.key), character: c.key as string | undefined })),
    ...others.map((n) => ({ key: n.id, name: n.name, npc: n as Npc | undefined, character: undefined as string | undefined })),
  ];
  const plain = (s: string) => s.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase();
  const words = plain(q).split(/\s+/).filter(Boolean);
  const roles = [...new Set(entries.map((e) => e.npc?.role?.role).filter((r): r is string => !!r))].sort();
  const shown = entries.filter((e) => {
    const hay = plain(`${e.name} ${e.npc?.definitionName ?? ''} ${e.npc?.role ? role(e.npc.role.role) : ''} ${e.npc?.role?.village ?? ''} ${e.npc?.post ? postLabel(e.npc.post) : ''}`);
    if (!words.every((w) => hay.includes(w))) return false;
    if (onOff === 'on' && !(e.npc && !e.npc.paused)) return false;
    if (onOff === 'off' && !e.npc?.paused) return false;
    if (inGame === 'in' && !e.npc?.playing) return false;
    if (inGame === 'out' && e.npc?.playing) return false;
    return !roleOf || e.npc?.role?.role === roleOf;
  });
  const filtering = !!words.length || onOff !== 'all' || inGame !== 'all' || !!roleOf;

  /** One card: a character and its NPC in game (if made yet), or an NPC alone. */
  const card = (key: string, name: string, n: Npc | undefined, character: string | undefined) => (
    <li key={key} className={`card ${n?.playing ? 'live' : ''}`} aria-labelledby={`npc-${key}`}>
      <h2 id={`npc-${key}`}>
        {character || rights.oversees ? <a href={character ? href({ page: 'characters', name: character }) : href({ page: 'npc', id: n!.id })}>{name}</a> : name}
      </h2>
      <div className="tags">
        {n?.role && <span className="tag">{role(n.role.role)}</span>}
        {n?.post && <span className="tag mine">{postLabel(n.post)}</span>}
        {n?.citizen && <span className="tag">{t('npc.citizen')}</span>}
        {!character && n?.definition && <span className="tag">{n.definitionName ?? n.definition}</span>}
        {character && proposed.has(character) && <span className="tag warn">{t('proposals.tag')}</span>}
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
        {character && (
          <button type="button" disabled={full} aria-label={t('hub.duplicateOf', { name })} onClick={() => void duplicate(character, name)}>
            {t('hub.duplicate')}
          </button>
        )}
        {character && (
          <button type="button" aria-label={t('hub.exportOf', { name })} onClick={() => void exportSheet(character)}>
            {t('character.export')}
          </button>
        )}
        {character && !full && rights.publishes && (
          <button type="button" aria-label={t('hub.duplicateManyOf', { name })} onClick={() => void duplicateMany(character, name)}>
            {t('hub.duplicateMany')}
          </button>
        )}
        {n &&
          rights.manages &&
          (n.paused ? (
            <button type="button" aria-label={t('hub.resumeOf', { name })} onClick={() => act(() => api.resume(n.id), t('hub.resumes', { name }))}>
              {t('hub.resume')}
            </button>
          ) : (
            <button type="button" aria-label={t('hub.pauseOf', { name })} onClick={() => act(() => api.pause(n.id), t('hub.namePaused', { name }))}>
              {t('hub.pause')}
            </button>
          ))}
        {n && rights.manages && (
          <button type="button" aria-label={t('hub.giveOf', { name })} onClick={() => handOver(n)}>
            {t('hub.give')}
          </button>
        )}
        {rights.manages && (
          <button type="button" className="danger" aria-label={t('hub.deleteOf', { name })} onClick={() => void release(name, n, character)}>
            {t('common.delete')}
          </button>
        )}
      </footer>
    </li>
  );

  return (
    <section aria-labelledby="hub-title">
      <header className="bar">
        <h1 id="hub-title">{t('common.myNpcs')}</h1>
        <div className="grow" />
        <button type="button" disabled={full} onClick={() => sheetInput.current?.click()}>
          {t('hub.importSheet')}
        </button>
        <input
          ref={sheetInput}
          type="file"
          accept=".json"
          hidden
          aria-label={t('hub.importSheet')}
          onChange={(e) => {
            const f = e.target.files?.[0];
            e.target.value = '';
            if (f) void importSheet(f);
          }}
        />
        {rights.manages && <button type="button" onClick={() => importInput.current?.click()}>{t('hub.receiveNpc')}</button>}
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
      {advanced && <Dashboard />}
      <p className="muted">{t('hub.intro')}</p>
      {creating && templates.items && <NewCharacter templates={templates.items} onCancel={() => setCreating(false)} />}
      {chars.length === 0 && npcs.length === 0 && <p className="muted">{t('hub.noNpcYetCreate')}</p>}
      {entries.length > 1 && (
        <div className="filters" role="search" aria-label={t('hub.search')}>
          <input type="search" value={q} placeholder={t('hub.searchPlaceholder')} aria-label={t('hub.search')} onChange={(e) => setQ(e.target.value)} />
          <select value={onOff} aria-label={t('hub.filterOnOff')} onChange={(e) => setOnOff(e.target.value as typeof onOff)}>
            <option value="all">{t('hub.allStates')}</option>
            <option value="on">{t('hub.onlyOn')}</option>
            <option value="off">{t('hub.onlyOff')}</option>
          </select>
          <select value={inGame} aria-label={t('hub.filterInGame')} onChange={(e) => setInGame(e.target.value as typeof inGame)}>
            <option value="all">{t('hub.everywhere')}</option>
            <option value="in">{t('hub.onlyInGame')}</option>
            <option value="out">{t('hub.onlyOutGame')}</option>
          </select>
          {roles.length > 0 && (
            <select value={roleOf} aria-label={t('hub.filterRole')} onChange={(e) => setRoleOf(e.target.value)}>
              <option value="">{t('hub.allRoles')}</option>
              {roles.map((r) => (
                <option key={r} value={r}>
                  {label('role', r)}
                </option>
              ))}
            </select>
          )}
          <span className="muted small" role="status">
            {t('hub.shownOf', { n: shown.length, total: entries.length })}
          </span>
          {filtering && (
            <button
              type="button"
              className="small"
              onClick={() => {
                setQ('');
                setOnOff('all');
                setInGame('all');
                setRoleOf('');
              }}
            >
              {t('hub.clearFilters')}
            </button>
          )}
        </div>
      )}
      {filtering && shown.length === 0 && <p className="muted">{t('hub.nothingMatches')}</p>}
      <ul className="cards" aria-label={t('common.myNpcs')}>
        {shown.map((e) => card(e.key, e.name, e.npc, e.character))}
      </ul>
    </section>
  );
}
