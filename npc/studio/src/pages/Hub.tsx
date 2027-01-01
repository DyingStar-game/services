import { useEffect, useRef, useState } from 'react';
import { api, download, live, type Npc, type Status } from '../api';
import { Dashboard } from './Dashboard';
import { NewCharacter, createCharacter, fileOf, templateOf, useTemplates } from '../character/NewCharacter';
import { readFile } from '../character/model';
import { useMode } from '../mode';
import { explain, goal, label, role, status as statusLabel, postLabel } from '../labels';
import { t, tx, type Key } from '../i18n';
import { href, navigate } from '../router';
import { useRights } from '../rights';
import { useDialogs } from '../ui/dialogs';
import { Notice, type Message } from '../ui/Notice';

type Profile = Npc['profile'];
const PROFILE_LABELS: Record<Profile, Key> = {
  character: tx('hub.profile.character'),
  parleur: tx('hub.profile.parleur'),
  notable: tx('hub.profile.notable'),
  citizen: tx('hub.profile.citizen'),
};
const PROFILES = Object.keys(PROFILE_LABELS) as Profile[];
/** One card: a character and its NPCs in game (none yet, one, or several), or an NPC alone. */
type Entry = { key: string; name: string; npcs: Npc[]; character: string | undefined; profile: Profile };
/** The game knows a parleur by the start of its name. */
const profileOf = (name: string, npc: Npc | undefined): Profile => npc?.profile ?? (name.startsWith('Parleur') ? 'parleur' : 'character');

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
  const [profile, setProfile] = useState<'' | Profile>('');
  const [busy, setBusy] = useState(false);
  const templates = useTemplates();
  const rights = useRights();
  const importInput = useRef<HTMLInputElement>(null);
  const castInput = useRef<HTMLInputElement>(null);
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

  // A character saved a moment ago comes into use at the client's next round: its NPCs then name it.
  const named = [...new Set(npcs.flatMap((n) => (n.definition ? [n.definition] : [])))].sort().join();
  useEffect(() => {
    if (named.split(',').some((k) => k && !chars.some((c) => c.key === k))) void loadChars();
  }, [named]);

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
   * Deleted for good, its name typed back first: a character with all its NPCs in game (the client
   * deletes the character first, or it would make them again), or an NPC alone.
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
        const r = await api.deleteCast({ keys: [character] });
        if (r.failed.length) throw new Error(t('hub.notAllDeleted', { names: r.failed.map((f) => f.name).join(', ') }));
      } else if (npc) await api.release(npc.id);
    }, t('hub.nameDeleted', { name }));
    await loadChars();
  };

  const stamp = () => new Date().toISOString().slice(0, 10);
  /** The characters, their behaviours and the notables' portraits as one file, for another client. */
  const exportCast = async (keys?: string[]) => {
    const file = await api.exportCast(keys);
    download(`pnj-${stamp()}.json`, JSON.stringify(file, null, 2));
    return file.content.definition?.length ?? 0;
  };
  const takeCast = async (keys?: string[]) => {
    try {
      const n = await exportCast(keys);
      say(n ? t('hub.castExported', { n }) : t('hub.nothingToExport'), !n);
    } catch (e) {
      say(explain(e), true);
    }
  };

  const putCast = async (file: File) => {
    let cast: { content?: Record<string, unknown[]>; npcs?: unknown[] };
    try {
      cast = JSON.parse(await file.text());
    } catch {
      return say(t('hub.notACastFile'), true);
    }
    if (!cast.content) return say(t('hub.notACastFile'), true);
    const ok = await dialogs.confirm({
      title: t('hub.importCastTitle'),
      body: t('hub.importCastBody', { n: cast.content.definition?.length ?? 0, file: file.name }),
      confirm: t('hub.importCast'),
    });
    if (!ok) return;
    setBusy(true);
    try {
      // Players' memories are not carried here (that is the settings' backup).
      const r = await api.restoreBackup({ ...cast, npcs: [] });
      const why = r.skipped.map((x) => `${x.name} (${x.why})`).join(' · ');
      say(why ? t('hub.castImportedSkipped', { n: r.restored, why }) : t('hub.castImported', { n: r.restored }), !!why);
    } catch (e) {
      say(explain(e), true);
    }
    setBusy(false);
    await loadChars();
  };

  /** The NPCs of before the studio, paused: a batch after another, until none is left. */
  const old = npcs.filter((n) => n.paused && !n.definition && n.profile === 'character').length;
  const clearOld = async () => {
    const ok = await dialogs.confirm({
      title: t('hub.clearOldTitle', { n: old }),
      body: t('hub.clearOldBody'),
      confirm: t('hub.deleteForGood'),
      danger: true,
      typeToConfirm: t('hub.deleteAllWord'),
    });
    if (!ok) return;
    setBusy(true);
    let done = 0;
    try {
      let r;
      do {
        r = await api.clearOldNpcs();
        done += r.released;
        say(t('hub.clearingOld', { n: done, left: r.remaining }));
        // Nothing went this time: the game refuses what is left.
      } while (r.remaining > 0 && r.released > 0);
      say(r.remaining ? t('hub.notAllDeleted', { names: r.failed.slice(0, 5).map((f) => f.name).join(', ') }) : t('hub.clearedOld', { n: done }), !!r.remaining);
      setNpcs((await api.npcs()).items);
    } catch (e) {
      say(explain(e), true);
    }
    setBusy(false);
  };

  /** Every character and its NPCs. A copy is downloaded first. */
  const deleteAll = async () => {
    const ok = await dialogs.confirm({
      title: t('hub.deleteAllTitle'),
      body: t('hub.deleteAllBody', { n: chars.length }),
      confirm: t('hub.deleteForGood'),
      danger: true,
      typeToConfirm: t('hub.deleteAllWord'),
    });
    if (!ok) return;
    setBusy(true);
    try {
      await exportCast();
      const r = await api.deleteCast({ everything: true });
      const names = r.failed.map((f) => f.name).join(', ');
      say(names ? t('hub.notAllDeleted', { names }) : t('hub.allDeleted', { n: r.characters, npcs: r.npcs }), !!names);
      setNpcs((await api.npcs()).items);
    } catch (e) {
      say(explain(e), true);
    }
    setBusy(false);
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
  const byCharacter = new Map<string, Npc[]>(chars.map((c) => [c.key, []]));
  const others: Npc[] = [];
  for (const n of npcs) ((n.definition ? byCharacter.get(n.definition) : undefined) ?? others).push(n);
  const entries: Entry[] = [
    ...chars.map((c) => {
      const its = byCharacter.get(c.key)!;
      return { key: c.key, name: c.name, npcs: its, character: c.key, profile: profileOf(c.name, its[0]) };
    }),
    ...others.map((n) => ({ key: n.id, name: n.name, npcs: [n], character: undefined, profile: profileOf(n.name, n) })),
  ];
  const profiles = PROFILES.filter((p) => entries.some((e) => e.profile === p));
  const plain = (s: string) => s.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase();
  const words = plain(q).split(/\s+/).filter(Boolean);
  const roles = [...new Set(entries.flatMap((e) => e.npcs.map((n) => n.role?.role)).filter((r): r is string => !!r))].sort();
  const shown = entries.filter((e) => {
    const its = e.npcs.map((n) => `${n.name} ${n.definitionName ?? ''} ${n.role ? role(n.role.role) : ''} ${n.role?.village ?? ''} ${n.post ? postLabel(n.post) : ''}`);
    const hay = plain(`${e.name} ${its.join(' ')}`);
    if (!words.every((w) => hay.includes(w))) return false;
    if (profile && e.profile !== profile) return false;
    if (onOff === 'on' && !e.npcs.some((n) => !n.paused)) return false;
    if (onOff === 'off' && !e.npcs.some((n) => n.paused)) return false;
    if (inGame === 'in' && !e.npcs.some((n) => n.playing)) return false;
    if (inGame === 'out' && e.npcs.some((n) => n.playing)) return false;
    return !roleOf || e.npcs.some((n) => n.role?.role === roleOf);
  });
  const filtering = !!words.length || !!profile || onOff !== 'all' || inGame !== 'all' || !!roleOf;
  const shownChars = shown.flatMap((e) => (e.character ? [e.character] : []));
  // Parleurs apart: they are not people of the story, only bodies lent to citizens.
  const parleurs = shown.filter((e) => e.profile === 'parleur');
  const people = shown.filter((e) => e.profile !== 'parleur');

  const card = ({ key, name, npcs: its, character, profile: kind }: Entry) => {
    const n = its[0];
    const many = its.length > 1;
    const playing = its.filter((x) => x.playing).length;
    const paused = its.filter((x) => x.paused).length;
    const all = (f: (id: string) => Promise<unknown>) => Promise.all(its.map((x) => f(x.id)));
    return (
      <li key={key} className={`card ${kind} ${playing ? 'live' : ''}`} aria-labelledby={`npc-${key}`}>
        <h2 id={`npc-${key}`}>
          {character || rights.oversees ? <a href={character ? href({ page: 'characters', name: character }) : href({ page: 'npc', id: n.id })}>{name}</a> : name}
        </h2>
        <div className="tags">
          {kind !== 'character' && <span className={`tag ${kind}`}>{t(PROFILE_LABELS[kind])}</span>}
          {many && <span className="tag">{t('hub.npcCount', { n: its.length })}</span>}
          {n?.role && <span className="tag">{role(n.role.role)}</span>}
          {n?.post && <span className="tag mine">{postLabel(n.post)}</span>}
          {!character && n?.definition && kind !== 'parleur' && <span className="tag">{n.definitionName ?? n.definition}</span>}
          {character && proposed.has(character) && <span className="tag warn">{t('proposals.tag')}</span>}
          {paused > 0 && <span className="tag warn">{many ? t('hub.pausedCount', { n: paused }) : t('hub.paused')}</span>}
          {its.some((x) => !x.mayPlay) && <span className="tag warn">{t('hub.blockedGame')}</span>}
        </div>
        <p className="now">
          {!n ? (
            <span className="muted">{t('hub.notInGameYet')}</span>
          ) : many ? (
            t('hub.inGameCount', { n: playing, total: its.length })
          ) : n.playing ? (
            statusLabel(n.status)
          ) : n.paused ? (
            t('hub.pausedNow')
          ) : (
            t('hub.outGame')
          )}
          {!many && n?.playing && goal(n.goal) && <span className="muted"> {t('hub.wants')} {goal(n.goal)}</span>}
        </p>
        {many && (
          <details>
            <summary>{t('hub.itsNpcs')}</summary>
            <ul>
              {its.map((x) => (
                <li key={x.id}>
                  {rights.oversees ? <a href={href({ page: 'npc', id: x.id })}>{x.name}</a> : x.name}{' '}
                  <span className="muted small">{x.playing ? statusLabel(x.status) : x.paused ? t('hub.pausedNow') : t('hub.outGame')}</span>
                </li>
              ))}
            </ul>
          </details>
        )}
        <footer>
          {character && (
            <button type="button" aria-label={t('hub.editOf', { name })} onClick={() => navigate({ page: 'characters', name: character })}>
              {t('hub.edit')}
            </button>
          )}
          {character && kind !== 'parleur' && (
            <button type="button" disabled={full} aria-label={t('hub.duplicateOf', { name })} onClick={() => void duplicate(character, name)}>
              {t('hub.duplicate')}
            </button>
          )}
          {character && (
            <button type="button" aria-label={t('hub.exportOf', { name })} onClick={() => void exportSheet(character)}>
              {t('character.export')}
            </button>
          )}
          {character && kind !== 'parleur' && !full && rights.publishes && (
            <button type="button" aria-label={t('hub.duplicateManyOf', { name })} onClick={() => void duplicateMany(character, name)}>
              {t('hub.duplicateMany')}
            </button>
          )}
          {n &&
            rights.manages &&
            (paused === its.length ? (
              <button type="button" aria-label={t('hub.resumeOf', { name })} onClick={() => act(() => all(api.resume), t('hub.resumes', { name }))}>
                {t('hub.resume')}
              </button>
            ) : (
              <button type="button" aria-label={t('hub.pauseOf', { name })} onClick={() => act(() => all(api.pause), t('hub.namePaused', { name }))}>
                {t('hub.pause')}
              </button>
            ))}
          {n && !many && rights.manages && (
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
  };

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
      {rights.manages && (
        <div className="cast" role="group" aria-label={t('hub.cast')}>
          <span className="muted small">{t('hub.cast')}</span>
          <button type="button" disabled={busy || (filtering && !shownChars.length)} onClick={() => void takeCast(filtering ? shownChars : undefined)}>
            {filtering ? t('hub.exportShown', { n: shownChars.length }) : t('hub.exportAll')}
          </button>
          <button type="button" disabled={busy} onClick={() => castInput.current?.click()}>
            {t('hub.importCast')}
          </button>
          <input
            ref={castInput}
            type="file"
            accept=".json"
            hidden
            aria-label={t('hub.importCast')}
            onChange={(e) => {
              const f = e.target.files?.[0];
              e.target.value = '';
              if (f) void putCast(f);
            }}
          />
          <button type="button" className="danger" disabled={busy || !chars.length} onClick={() => void deleteAll()}>
            {t('hub.deleteAll')}
          </button>
          {old > 0 && (
            <button type="button" className="danger" disabled={busy} onClick={() => void clearOld()}>
              {t('hub.clearOld', { n: old })}
            </button>
          )}
          {busy && (
            <span className="muted small" role="status">
              {t('hub.working')}
            </span>
          )}
        </div>
      )}
      {creating && templates.items && <NewCharacter templates={templates.items} onCancel={() => setCreating(false)} />}
      {chars.length === 0 && npcs.length === 0 && <p className="muted">{t('hub.noNpcYetCreate')}</p>}
      {entries.length > 1 && (
        <div className="filters" role="search" aria-label={t('hub.search')}>
          <input type="search" value={q} placeholder={t('hub.searchPlaceholder')} aria-label={t('hub.search')} onChange={(e) => setQ(e.target.value)} />
          {profiles.length > 1 && (
            <select value={profile} aria-label={t('hub.filterProfile')} onChange={(e) => setProfile(e.target.value as typeof profile)}>
              <option value="">{t('hub.allProfiles')}</option>
              {profiles.map((p) => (
                <option key={p} value={p}>
                  {t(PROFILE_LABELS[p])}
                </option>
              ))}
            </select>
          )}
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
                setProfile('');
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
      {people.length > 0 && (
        <ul className="cards" aria-label={t('common.myNpcs')}>
          {people.map(card)}
        </ul>
      )}
      {parleurs.length > 0 && (
        <section className="parleurs" aria-labelledby="parleurs-title">
          <h2 id="parleurs-title">{t('hub.parleurs')}</h2>
          <p className="muted small">{t('hub.parleursIntro')}</p>
          <ul className="cards" aria-label={t('hub.parleurs')}>
            {parleurs.map(card)}
          </ul>
        </section>
      )}
    </section>
  );
}
