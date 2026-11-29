// Where the studio is, kept in the address (`#/minds/villager`): a reload stays there, Back
// goes back, a link opens a behaviour or an NPC. An editor with unsaved changes holds the
// way out (`useLeaveGuard`): leaving asks first, closing the tab warns.
import { useEffect, useSyncExternalStore } from 'react';

/** The kinds of behaviours the client keeps. */
export type Kind = 'dialogues' | 'minds' | 'definitions' | 'templates';
export type Route =
  | { page: 'npcs' }
  | { page: 'npc'; id: string }
  | { page: 'characters'; name?: string; dialogue?: string }
  | { page: 'templates' }
  /** The roles' minds (villager, storekeeper), on a client that plays roles. */
  | { page: 'roles'; name?: string };

export function parse(hash: string): Route {
  const parts = hash.replace(/^#\/?/, '').split('/').map(decodeURIComponent);
  const [page, arg, sub, subArg] = parts;
  if (page === 'npcs' && arg) return { page: 'npc', id: arg };
  // A character is a definition: the old addresses still lead to it.
  if (page === 'characters' || page === 'definitions')
    return sub === 'dialogues' && subArg ? { page: 'characters', name: arg, dialogue: subArg } : { page: 'characters', name: arg || undefined };
  if (page === 'templates') return { page: 'templates' };
  // Minds and dialogues are inside their characters now; the old addresses of minds lead
  // to the roles', those of dialogues to the characters.
  if (page === 'roles' || page === 'minds') return { page: 'roles', name: arg || undefined };
  if (page === 'dialogues') return { page: 'characters' };
  return { page: 'npcs' };
}

export function href(r: Route): string {
  const e = encodeURIComponent;
  if (r.page === 'npc') return `#/npcs/${e(r.id)}`;
  if (r.page === 'npcs' || r.page === 'templates') return `#/${r.page}`;
  if (r.page === 'characters')
    return `#/characters${r.name ? `/${e(r.name)}` : ''}${r.name && r.dialogue ? `/dialogues/${e(r.dialogue)}` : ''}`;
  return `#/${r.page}${r.name ? `/${e(r.name)}` : ''}`;
}

/** Asks whether to leave; `true`: go. */
type Guard = () => Promise<boolean>;
let guard: Guard | null = null;
let current = typeof location !== 'undefined' ? location.hash : '';
let shown = current;
const listeners = new Set<() => void>();
const notify = () => listeners.forEach((f) => f());

if (typeof window !== 'undefined')
  window.addEventListener('hashchange', async () => {
    const target = location.hash;
    if (target === current) return;
    if (guard) {
      // Back where it was while the question is asked; on, if the answer is yes.
      const from = current;
      history.replaceState(null, '', from || '#/npcs');
      if (!(await guard())) return;
      guard = null;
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
    guard = ask;
    const warn = (e: BeforeUnloadEvent) => e.preventDefault();
    window.addEventListener('beforeunload', warn);
    return () => {
      if (guard === ask) guard = null;
      window.removeEventListener('beforeunload', warn);
    };
  }, [dirty, ask]);
}

/** For the tests: start again from an address. */
export function resetRouter(hash = '') {
  guard = null;
  history.replaceState(null, '', hash || location.pathname);
  current = hash;
  shown = hash;
  notify();
}
