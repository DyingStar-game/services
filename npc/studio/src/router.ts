// Where the studio is, kept in the address (`#/minds/villager`): a reload stays there, Back
// goes back, a link opens a behaviour or an NPC. An editor with unsaved changes holds the
// way out (`useLeaveGuard`): leaving asks first, closing the tab warns.
import { useEffect, useSyncExternalStore } from 'react';

/** The kinds of behaviours the client keeps. */
export type Kind = 'dialogues' | 'minds' | 'definitions' | 'templates' | 'portraits';
export type Route =
  | { page: 'npcs' }
  | { page: 'npc'; id: string }
  | { page: 'characters'; name: string; dialogue?: string }
  | { page: 'templates'; name?: string }
  /** What the narration writes of the notables. */
  | { page: 'portraits'; name?: string }
  /** What the narrators propose. */
  | { page: 'proposals' }
  /** The secrets, and what everybody knows. */
  | { page: 'story' }
  /** The world's lore, read only. */
  | { page: 'lore' }
  /** The client's settings (its language model). */
  | { page: 'settings' }
  /** The roles' minds (villager, storekeeper), on a client that plays roles. */
  | { page: 'roles'; name?: string };

export function parse(hash: string): Route {
  const parts = hash.replace(/^#\/?/, '').split('/').map(decodeURIComponent);
  const [page, arg, sub, subArg] = parts;
  if (page === 'npcs' && arg) return { page: 'npc', id: arg };
  // A character is an NPC: the list is My NPCs; one opens in its editor. A character is a
  // definition: the old addresses still lead to it.
  if ((page === 'characters' || page === 'definitions') && arg)
    return sub === 'dialogues' && subArg ? { page: 'characters', name: arg, dialogue: subArg } : { page: 'characters', name: arg };
  if (page === 'templates') return { page: 'templates', name: arg || undefined };
  if (page === 'portraits') return { page: 'portraits', name: arg || undefined };
  if (page === 'proposals' || page === 'story' || page === 'lore') return { page };
  if (page === 'settings') return { page: 'settings' };
  // Minds are inside their characters now; their old addresses lead to the roles'. The
  // characters' and dialogues' lists are My NPCs.
  if (page === 'roles' || page === 'minds') return { page: 'roles', name: arg || undefined };
  return { page: 'npcs' };
}

export function href(r: Route): string {
  const e = encodeURIComponent;
  if (r.page === 'npc') return `#/npcs/${e(r.id)}`;
  if (r.page === 'npcs' || r.page === 'settings' || r.page === 'proposals' || r.page === 'story' || r.page === 'lore') return `#/${r.page}`;
  if (r.page === 'characters')
    return `#/characters/${e(r.name)}${r.dialogue ? `/dialogues/${e(r.dialogue)}` : ''}`;
  return `#/${r.page}${r.name ? `/${e(r.name)}` : ''}`;
}

/** Asks whether to leave; `true`: go. */
type Guard = () => Promise<boolean>;
/** The editors holding the way out now (a character and its dialogue can both be). */
const guards = new Set<Guard>();
let current = typeof location !== 'undefined' ? location.hash : '';
let shown = current;
const listeners = new Set<() => void>();
const notify = () => listeners.forEach((f) => f());

if (typeof window !== 'undefined')
  window.addEventListener('hashchange', async () => {
    const target = location.hash;
    if (target === current) return;
    const guard = guards.values().next().value;
    if (guard) {
      // Back where it was while the question is asked; on, if the answer is yes.
      const from = current;
      history.replaceState(null, '', from || '#/npcs');
      if (!(await guard())) return;
      guards.clear();
      history.pushState(null, '', target);
    }
    current = target;
    shown = target;
    notify();
  });

/** The route shown now. */
export function useRoute(): Route {
  const hash = useSyncExternalStore(
    (f) => {
      listeners.add(f);
      return () => listeners.delete(f);
    },
    () => shown,
  );
  return parse(hash);
}

/** Goes to a route (asked first when an editor holds the way out). */
export function navigate(r: Route) {
  location.hash = href(r);
}

/** While `dirty`, leaving asks `ask()` first, and closing the tab warns. */
export function useLeaveGuard(dirty: boolean, ask: Guard) {
  useEffect(() => {
    if (!dirty) return;
    guards.add(ask);
    const warn = (e: BeforeUnloadEvent) => e.preventDefault();
    window.addEventListener('beforeunload', warn);
    return () => {
      guards.delete(ask);
      window.removeEventListener('beforeunload', warn);
    };
  }, [dirty, ask]);
}

/** For the tests: start again from an address. */
export function resetRouter(hash = '') {
  guards.clear();
  history.replaceState(null, '', hash || location.pathname);
  current = hash;
  shown = hash;
  notify();
}
