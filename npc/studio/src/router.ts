// Where the studio is, kept in the address (`#/minds/villager`): a reload stays there, Back
// goes back, a link opens a behaviour or an NPC. An editor with unsaved changes holds the
// way out (`useLeaveGuard`): leaving asks first, closing the tab warns.
import { useEffect, useSyncExternalStore } from 'react';

export type Kind = 'dialogues' | 'minds' | 'definitions';
export type Route = { page: 'npcs' } | { page: 'npc'; id: string } | { page: Kind; name?: string };

const KINDS: Kind[] = ['definitions', 'minds', 'dialogues'];

export function parse(hash: string): Route {
  const [page, rest] = hash.replace(/^#\/?/, '').split(/\/(.*)/s);
  const arg = rest ? decodeURIComponent(rest) : undefined;
  if (page === 'npcs' && arg) return { page: 'npc', id: arg };
  if ((KINDS as string[]).includes(page)) return { page: page as Kind, name: arg };
  return { page: 'npcs' };
}

export function href(r: Route): string {
  if (r.page === 'npc') return `#/npcs/${encodeURIComponent(r.id)}`;
  if (r.page === 'npcs') return '#/npcs';
  return `#/${r.page}${r.name ? `/${encodeURIComponent(r.name)}` : ''}`;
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

// A new behaviour, not saved yet: its first form waits here for its editor.
const drafts = new Map<string, unknown>();
export const keepDraft = (kind: Kind, name: string, form: unknown) => drafts.set(`${kind}/${name}`, form);
export const takeDraft = <F>(kind: Kind, name: string): F | null => {
  const f = drafts.get(`${kind}/${name}`) as F | undefined;
  return f ?? null;
};
export const dropDraft = (kind: Kind, name: string) => drafts.delete(`${kind}/${name}`);

/** For the tests: start again from an address. */
export function resetRouter(hash = '') {
  guard = null;
  drafts.clear();
  history.replaceState(null, '', hash || location.pathname);
  current = hash;
  shown = hash;
  notify();
}
