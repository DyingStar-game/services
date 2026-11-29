// The client's API (client-openapi.yaml). Same origin: the client serves this page.

export type Npc = {
  id: string;
  name: string;
  mayPlay: boolean;
  playing: boolean;
  paused: boolean;
  definition: string | null;
  role: { role: string; village: string | null; slot: number | null } | null;
  status: string | null;
  goal: string | null;
  doing: string | null;
};

export type Status = {
  /** First run: no gateway yet. */
  setup?: boolean;
  gateway: { urls: string[]; reachable: boolean };
  npcs: { held: number; max: number; playing: number };
  paused: number;
  definitions: number;
  roles: boolean;
  population: number;
  model: string | null;
};

export type Definition = { name: string; npc: string | null; count: number | null };

export type ContentItem = {
  name: string;
  template: boolean;
  own: { version: number; at: string } | null;
  usedBy: string[];
};

export type Version = { version: number; at: string; note: string | null; deleted: boolean };

/** An error the API gave, with its message. */
export class ApiError extends Error {
  constructor(
    public status: number,
    message: string,
  ) {
    super(message);
  }
}

const TOKEN_KEY = 'npc-studio-token';

export function token(): string | null {
  return localStorage.getItem(TOKEN_KEY);
}

export function setToken(t: string | null) {
  if (t) localStorage.setItem(TOKEN_KEY, t);
  else localStorage.removeItem(TOKEN_KEY);
}

async function call<T>(method: string, path: string, body?: unknown): Promise<T> {
  const headers: Record<string, string> = {};
  const t = token();
  if (t) headers.Authorization = `Bearer ${t}`;
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  const res = await fetch(path, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
  if (!res.ok) {
    let message = res.statusText;
    try {
      message = (await res.json()).message ?? message;
    } catch {
      /* no JSON body */
    }
    throw new ApiError(res.status, message);
  }
  if (res.status === 204) return undefined as T;
  const type = res.headers.get('Content-Type') ?? '';
  return (type.includes('json') ? res.json() : res.text()) as Promise<T>;
}

export const api = {
  status: () => call<Status>('GET', '/api/status'),
  setup: (b: { gatewayUrl: string; key: string; insecure: boolean }) => call<{ npcs: number; max: number }>('POST', '/api/setup', b),
  npcs: () => call<{ items: Npc[]; max: number }>('GET', '/api/npcs'),
  definitions: () => call<{ items: Definition[] }>('GET', '/api/definitions'),
  declare: (b: { firstName?: string; lastName?: string; definition?: string }) => call<Npc>('POST', '/api/npcs', b),
  release: (id: string) => call<void>('DELETE', `/api/npcs/${id}`),
  pause: (id: string) => call<Npc>('POST', `/api/npcs/${id}/pause`),
  resume: (id: string) => call<Npc>('POST', `/api/npcs/${id}/resume`),
  exportNpc: (id: string) => call<unknown>('POST', `/api/npcs/${id}/export`),
  importNpc: (pkg: unknown, definition?: string) => call<Npc>('POST', '/api/import', { package: pkg, definition }),
  content: (kind: string) => call<{ items: ContentItem[] }>('GET', `/api/content/${kind}`),
  get: <F>(kind: string, name: string, version?: number) =>
    call<{ name: string; from: 'own' | 'template'; version: number | null; template: boolean; yaml: string; form: F | null }>(
      'GET',
      `/api/content/${kind}/${encodeURIComponent(name)}${version ? `?version=${version}` : ''}`,
    ),
  save: (kind: string, name: string, body: { yaml?: string; form?: unknown; note?: string }) =>
    call<{ name: string; version: number }>('PUT', `/api/content/${kind}/${encodeURIComponent(name)}`, body),
  remove: (kind: string, name: string) => call<void>('DELETE', `/api/content/${kind}/${encodeURIComponent(name)}`),
  history: (kind: string, name: string) => call<{ items: Version[] }>('GET', `/api/content/${kind}/${encodeURIComponent(name)}/history`),
  restore: (kind: string, name: string, version: number) =>
    call<{ version: number }>('POST', `/api/content/${kind}/${encodeURIComponent(name)}/restore`, { version }),
  exportYaml: (kind: string, name: string) => call<string>('GET', `/api/content/${kind}/${encodeURIComponent(name)}/export`),
  importYaml: (kind: string, yaml: string, name?: string) => call<{ name: string; version: number }>('POST', `/api/content/${kind}/import`, { yaml, name }),
  tryMind: (form: unknown, inputs: Record<string, number>, event?: { hears?: string; meets?: string }) =>
    call<Bench>('POST', '/api/minds/try', { form, inputs, event }),
  mindCatalog: () => call<MindCatalog>('GET', '/api/minds/catalog'),
  definitionCatalog: () => call<import('./definition/model').DefinitionCatalog>('GET', '/api/definitions/catalog'),
  tryDialogue: (dialogue: unknown, lines: { text: string; pick?: number }[], facts: Record<string, number>) =>
    call<{ steps: TryStep[]; facts: Record<string, number> }>('POST', '/api/dialogues/try', { dialogue, lines, facts }),
};

export type Bench = {
  rules: { rule: string; about: string | null; effects: string[] }[];
  goals: {
    goal: string;
    about: string | null;
    weight: number;
    urgent: boolean;
    score: number;
    considered: { input: string; value: number; score: number }[];
  }[];
  winner: string | null;
  plan: { text: string; label: string }[] | null;
  inputs: Record<string, number>;
};

export type MindCatalog = {
  inputs: { prefix: string; named: boolean; label: string; names?: string[] }[];
  curves: string[];
  primitives: string[];
  actions: string[];
  dialogues: string[];
};

export type TryStep = {
  player: string;
  intents: string[] | null;
  npc: { node: string; say: string | null; brief: { brief: string; facts: string[] } | null; ended: boolean } | null;
  effects?: Record<string, unknown>;
};

/** The live list of NPCs (server-sent events), every second. */
export function live(onNpcs: (npcs: Npc[]) => void, onLost: () => void): () => void {
  const t = token();
  const source = new EventSource(`/api/live${t ? `?access_token=${encodeURIComponent(t)}` : ''}`);
  source.addEventListener('npcs', (e) => {
    const data = JSON.parse((e as MessageEvent).data);
    if (Array.isArray(data.items)) onNpcs(data.items);
  });
  source.onerror = onLost;
  return () => source.close();
}

/** Save a JSON value as a file in the browser. */
export function download(name: string, text: string, type = 'application/json') {
  const url = URL.createObjectURL(new Blob([text], { type }));
  const a = document.createElement('a');
  a.href = url;
  a.download = name;
  a.click();
  URL.revokeObjectURL(url);
}
