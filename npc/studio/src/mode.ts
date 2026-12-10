// Simple or advanced studio: the simple one shows what makes a character; the advanced one
// adds the mechanics (needs, tasks, rules, curves' fine settings, model and tools).
import { useSyncExternalStore } from 'react';

export type Mode = 'simple' | 'advanced';
const STORE = 'studio.mode';

function initial(): Mode {
  try {
    if (localStorage.getItem(STORE) === 'advanced') return 'advanced';
  } catch {
    /* no storage */
  }
  return 'simple';
}

let mode: Mode = initial();
const listeners = new Set<() => void>();

export const getMode = () => mode;

export function setMode(m: Mode) {
  mode = m;
  try {
    localStorage.setItem(STORE, m);
  } catch {
    /* no storage */
  }
  listeners.forEach((f) => f());
}

/** Re-renders the component when the mode changes. */
export function useMode(): Mode {
  return useSyncExternalStore(
    (f) => {
      listeners.add(f);
      return () => listeners.delete(f);
    },
    () => mode,
  );
}
