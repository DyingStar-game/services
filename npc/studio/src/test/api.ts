// The client's API, simulated for the tests: answers by `METHOD /path` (a value, or a
// function of the request body), every call kept to be checked.
import { vi } from 'vitest';

export type Answer = unknown | ((body: unknown, path: string) => unknown);
export type Call = { method: string; path: string; body: unknown; auth: string | null };

export function mockApi(answers: Record<string, Answer>) {
  const calls: Call[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (path: string, init?: RequestInit) => {
      const method = init?.method ?? 'GET';
      const raw = init?.body;
      // A form (Keycloak's token endpoint) as its fields, anything else as JSON.
      const body =
        raw instanceof URLSearchParams ? Object.fromEntries(raw) : raw ? JSON.parse(String(raw)) : undefined;
      const headers = (init?.headers ?? {}) as Record<string, string>;
      calls.push({ method, path, body, auth: headers.Authorization ?? null });
      const key = `${method} ${path.split('?')[0]}`;
      const found = key in answers ? answers[key] : answers[`${method} ${path}`];
      if (found === undefined) return json({ error: 'NOT_FOUND', message: `no answer for ${key}` }, 404);
      const value = typeof found === 'function' ? (found as (b: unknown, p: string) => unknown)(body, path) : found;
      if (value instanceof Response) return value;
      if (value === null) return new Response(null, { status: 204 });
      return json(value, method === 'POST' && path === '/api/npcs' ? 201 : 200);
    }),
  );
  return {
    calls,
    /** The calls that change something. */
    writes: () => calls.filter((c) => c.method !== 'GET').map((c) => ({ call: `${c.method} ${c.path}`, body: c.body })),
  };
}

export const json = (value: unknown, status = 200) =>
  new Response(JSON.stringify(value), { status, headers: { 'Content-Type': 'application/json' } });

/** What jsdom lacks: the canvas measures itself, the live view streams. */
export function browserStubs() {
  globalThis.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
  const opened: string[] = [];
  globalThis.EventSource = class {
    constructor(url: string) {
      opened.push(url);
    }
    addEventListener() {}
    close() {}
    onerror = null;
  } as unknown as typeof EventSource;
  return { opened };
}
