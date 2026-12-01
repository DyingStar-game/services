// Undo and redo of a dialogue's edits. Each change keeps what was before it; changes close
// together (typing in a line, dragging a card) are one step, so that Undo takes back a gesture,
// not a keystroke.

export type History<T> = { past: T[]; future: T[]; at: number };

/** Changes closer than this are one step. */
export const SAME_GESTURE_MS = 800;
/** Steps kept. */
export const KEPT = 100;

export const empty = <T>(): History<T> => ({ past: [], future: [], at: 0 });

/** `before` is about to change at `now`: kept, unless the same gesture goes on. */
export function record<T>(h: History<T>, before: T, now: number): History<T> {
  const same = h.past.length > 0 && now - h.at < SAME_GESTURE_MS;
  return { past: same ? h.past : [...h.past, before].slice(-KEPT), future: [], at: now };
}

/** One step back from `current`: the value to show, and the history after it; `null` when there is none. */
export function undo<T>(h: History<T>, current: T): { value: T; history: History<T> } | null {
  if (!h.past.length) return null;
  const value = h.past[h.past.length - 1];
  return { value, history: { past: h.past.slice(0, -1), future: [current, ...h.future], at: 0 } };
}

export function redo<T>(h: History<T>, current: T): { value: T; history: History<T> } | null {
  if (!h.future.length) return null;
  const [value, ...future] = h.future;
  return { value, history: { past: [...h.past, current], future, at: 0 } };
}
