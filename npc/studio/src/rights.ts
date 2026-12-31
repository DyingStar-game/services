// What the person signed in may do here (`GET /api/status`): the game's Keycloak roles on the cluster's studio, all on a
// player's own client. The client checks them; the studio only hides what would be refused.
import { useSyncExternalStore } from 'react';
import type { Status } from './api';

export type Rights = NonNullable<Status['rights']>;

const OWNER: Rights = { name: null, narrates: true, publishes: true, oversees: true, manages: true };
let rights = OWNER;
const listeners = new Set<() => void>();

export function setRights(r: Rights | undefined) {
  const next = r ?? OWNER;
  if (JSON.stringify(next) === JSON.stringify(rights)) return;
  rights = next;
  listeners.forEach((f) => f());
}

export function useRights(): Rights {
  return useSyncExternalStore(
    (f) => (listeners.add(f), () => listeners.delete(f)),
    () => rights,
  );
}
