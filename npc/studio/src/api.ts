// The client's API, typed from its contract (`../client-openapi.yaml` -> `api.gen.ts`,
// `npm run api`; the build fails when they differ). Same origin: the client serves this page.
import type { components, operations } from './api.gen';

type Schemas = components['schemas'];
type Json<R> = R extends { content: { 'application/json': infer T } } ? T : never;
/** What an operation answers when it succeeds (200 or 201), `void` for 204. */
type Reply<O extends keyof operations> = operations[O]['responses'] extends infer R
  ? R extends { 200: infer A }
    ? Json<A>
    : R extends { 201: infer A }
      ? Json<A>
      : void
  : never;
/** What an operation is sent. */
type Body<O extends keyof operations> = operations[O] extends { requestBody?: { content: { 'application/json': infer B } } } ? B : never;

export type Npc = Schemas['Npc'];
export type Status = Schemas['Status'];
export type LlmSettings = Schemas['LlmSettings'];
export type Dashboard = Reply<'dashboard'>;
export type LlmSettingsChange = Schemas['LlmSettingsChange'];
export type Definition = Schemas['DefinitionSummary'];
export type ContentItem = Schemas['BehaviourItem'];
export type Version = Schemas['Version'];
export type Proposal = Schemas['Proposal'];
type ProposalKey = Schemas['ProposalKey'];
export type Bench = Schemas['Bench'];
export type MindCatalog = Schemas['MindCatalog'];
export type DefinitionCatalog = Schemas['DefinitionCatalog'];
export type TryStep = Schemas['TryStep'];
/** The talk so far, as sent with each line (nothing is kept by the client). */
export type TalkPast = { history: [string, string][]; choices: (number | null)[]; lang: string; proposalsOf?: string; story?: Record<string, number> };
export type Secret = Schemas['Secret'];
export type WorldFact = Schemas['WorldFact'];
export type JournalEntry = Schemas['JournalEntry'];
export type LorePage = Reply<'lore'>['items'][number];
export type TalkAnswer = Reply<'talkToCharacter'>;
export type CharacterPrompt = Reply<'characterPrompt'>;
export type CharacterBench = Reply<'characterBench'>;
/** One case of the bench written by an author (the format of `config/eval/cases.yaml`). */
export type BenchCase = { id: string; family: string; heard: string; tools_ok: string[]; facts?: string[][]; forbid?: string[] };
export type DialogueTranslations = Reply<'dialogueTranslations'>;
export type Task = Schemas['Task'];
export type NewTask = Schemas['NewTask'];
export type LogLine = Schemas['LogLine'];
export type TaskKinds = Reply<'getTaskKinds'>;
export type LogLevel = NonNullable<operations['getNpcLogs']['parameters']['query']>['level'];
/** A behaviour's text, its form typed by the editor that reads it. */
export type BehaviourText<F> = Omit<Schemas['BehaviourText'], 'form'> & { form: F | null };

/** An error the API gave: its HTTP status (0: no answer), its code and message. */
export class ApiError extends Error {
  constructor(
    public status: number,
    message: string,
    public code: string | null = null,
  ) {
    super(message);
  }
}

const TOKEN_KEY = 'npc-studio-token';

/**
 * The client's token, when it asks for one (`NPC_CLIENT_API_TOKEN`): kept for this tab only
 * (`sessionStorage`), never in an address. Closing the tab forgets it.
 */
export function token(): string | null {
  try {
    return sessionStorage.getItem(TOKEN_KEY);
  } catch {
    return null;
  }
}

export function setToken(t: string | null) {
  try {
    if (t) sessionStorage.setItem(TOKEN_KEY, t);
    else sessionStorage.removeItem(TOKEN_KEY);
    // An older studio kept it for good: forget that copy.
    localStorage.removeItem(TOKEN_KEY);
  } catch {
    /* no storage */
  }
}

/**
 * An address of the API, beside the page: at the root of a player's client, under a path in
 * the cluster (`/studio-pnj/`), whose prefix the gateway takes off.
 */
const beside = (path: string) => location.pathname.replace(/[^/]*$/, '') + path.slice(1);

async function call<T>(method: string, path: string, body?: unknown): Promise<T> {
  const headers: Record<string, string> = {};
  const t = token();
  if (t) headers.Authorization = `Bearer ${t}`;
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  let res: Response;
  try {
    res = await fetch(beside(path), { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
  } catch (e) {
    throw new ApiError(0, e instanceof Error ? e.message : String(e));
  }
  if (!res.ok) {
    let message = res.statusText;
    let code: string | null = null;
    try {
      const err = (await res.json()) as { error?: string; message?: string };
      message = err.message ?? message;
      code = err.error ?? null;
    } catch {
      /* no JSON body */
    }
    throw new ApiError(res.status, message, code);
  }
  if (res.status === 204) return undefined as T;
  const type = res.headers.get('Content-Type') ?? '';
  return (type.includes('json') ? res.json() : res.text()) as Promise<T>;
}

const enc = encodeURIComponent;
const content = (kind: string, name: string) => `/api/content/${kind}/${enc(name)}`;

export const api = {
  status: () => call<Reply<'status'>>('GET', '/api/status'),
  dashboard: () => call<Reply<'dashboard'>>('GET', '/api/dashboard'),
  auth: () => call<Reply<'authInfo'>>('GET', '/api/auth'),
  renameCharacter: (key: string, name: string) => call<Reply<'renameCharacter'>>('POST', `/api/characters/${enc(key)}/rename`, { name }),
  talk: (form: unknown, text: string, how: TalkPast & { withoutModel: boolean }) =>
    call<TalkAnswer>('POST', '/api/characters/talk', { form, text, ...how }),
  speedLlm: () => call<Reply<'speedLlm'>>('POST', '/api/settings/llm/speed', {}),
  characterBench: (form: unknown, families: string[], cases: BenchCase[]) =>
    call<Reply<'characterBench'>>('POST', '/api/characters/bench', { form, families, cases }),
  characterPrompt: (form: unknown, text: string, past: TalkPast) =>
    call<Reply<'characterPrompt'>>('POST', '/api/characters/prompt', { form, text, ...past }),
  suggestPersona: (b: Body<'suggestPersona'>) => call<Reply<'suggestPersona'>>('POST', '/api/characters/persona', b),
  suggestName: () => call<Reply<'suggestName'>>('GET', '/api/names/suggest'),
  checkName: (name: string) => call<Reply<'checkName'>>('GET', `/api/names/check?name=${enc(name)}`),
  rememberConnection: () => call<Reply<'rememberConnection'>>('POST', '/api/settings/connection'),
  setup: (b: Body<'setup'>) => call<Reply<'setup'>>('POST', '/api/setup', b),
  llmSettings: () => call<LlmSettings>('GET', '/api/settings/llm'),
  setLlmSettings: (b: LlmSettingsChange) => call<LlmSettings>('PUT', '/api/settings/llm', b),
  testLlm: (b: Body<'testLlm'>) => call<Reply<'testLlm'>>('POST', '/api/settings/llm/test', b),
  npcs: () => call<Reply<'listNpcs'>>('GET', '/api/npcs'),
  unheard: (id: string) => call<Reply<'unheard'>>('GET', `/api/npcs/${enc(id)}/unheard`),
  forgetUnheard: (id: string, key: string) => call<void>('DELETE', `/api/npcs/${enc(id)}/unheard/${enc(key)}`),
  definitions: () => call<Reply<'definitions'>>('GET', '/api/definitions'),
  measures: (id: string) => call<Reply<'getNpcMeasures'>>('GET', `/api/npcs/${enc(id)}/measures`),
  npc: (id: string) => call<Reply<'getNpc'>>('GET', `/api/npcs/${enc(id)}`),
  declare: (b: Body<'declareNpc'>) => call<Npc>('POST', '/api/npcs', b),
  release: (id: string) => call<void>('DELETE', `/api/npcs/${enc(id)}`),
  pause: (id: string) => call<Npc>('POST', `/api/npcs/${enc(id)}/pause`),
  resume: (id: string) => call<Npc>('POST', `/api/npcs/${enc(id)}/resume`),
  exportNpc: (id: string) => call<Reply<'exportNpc'>>('POST', `/api/npcs/${enc(id)}/export`),
  importNpc: (pkg: unknown, definition?: string) => call<Npc>('POST', '/api/import', { package: pkg, definition }),
  content: (kind: string) => call<Reply<'listBehaviours'>>('GET', `/api/content/${kind}`),
  get: <F>(kind: string, name: string, version?: number) =>
    call<BehaviourText<F>>('GET', `${content(kind, name)}${version ? `?version=${version}` : ''}`),
  save: (kind: string, name: string, body: { yaml?: string; form?: unknown; note?: string; base?: number }) =>
    call<Reply<'saveBehaviour'>>('PUT', content(kind, name), body),
  remove: (kind: string, name: string) => call<void>('DELETE', content(kind, name)),
  history: (kind: string, name: string) => call<Reply<'behaviourHistory'>>('GET', `${content(kind, name)}/history`),
  restore: (kind: string, name: string, version: number) =>
    call<Reply<'restoreBehaviour'>>('POST', `${content(kind, name)}/restore`, { version }),
  proposals: () => call<Reply<'listProposals'>>('GET', '/api/proposals'),
  publish: (items: ProposalKey[], over: boolean) => call<Reply<'publishProposals'>>('POST', '/api/proposals/publish', { items, over }),
  returnProposal: (b: ProposalKey & { comment: string }) => call<void>('POST', '/api/proposals/return', b),
  withdrawProposal: (b: ProposalKey) => call<void>('POST', '/api/proposals/withdraw', b),
  story: () => call<Reply<'story'>>('GET', '/api/story'),
  tellTheWorld: (id: string, b: Body<'tellTheWorld'>) => call<WorldFact>('PUT', `/api/story/world/${enc(id)}`, b),
  untellTheWorld: (id: string) => call<void>('DELETE', `/api/story/world/${enc(id)}`),
  lore: () => call<Reply<'lore'>>('GET', '/api/lore'),
  searchLore: (text: string, knowledge: string[]) => call<Reply<'searchLore'>>('POST', '/api/lore/search', { text, knowledge }),
  backup: () => call<Reply<'backup'>>('GET', '/api/backup'),
  /** The characters to take to another client: without what players told them; `keys`: only those. */
  exportCast: (keys?: string[]) => call<Reply<'backup'>>('GET', `/api/backup?memories=false${keys ? `&keys=${enc(keys.join(','))}` : ''}`),
  clearOldNpcs: () => call<Reply<'clearOldNpcs'>>('POST', '/api/npcs/clear-old'),
  deleteCast: (b: Body<'deleteCast'>) => call<Reply<'deleteCast'>>('POST', '/api/characters/delete', b),
  restoreBackup: (file: unknown) => call<Reply<'restoreBackup'>>('POST', '/api/backup/restore', file),
  exportYaml: (kind: string, name: string) => call<string>('GET', `${content(kind, name)}/export`),
  importYaml: (kind: string, yaml: string, name?: string) =>
    call<Reply<'importBehaviour'>>('POST', `/api/content/${kind}/import`, { yaml, name }),
  tryMind: (form: unknown, inputs: Record<string, number>, event?: { hears?: string; meets?: 'player' | 'npc' }) =>
    call<Bench>('POST', '/api/minds/try', { form, inputs, event }),
  mindCatalog: () => call<MindCatalog>('GET', '/api/minds/catalog'),
  definitionCatalog: () => call<DefinitionCatalog>('GET', '/api/definitions/catalog'),
  tryDialogue: (dialogue: unknown, lines: { text: string; pick?: number }[], facts: Record<string, number>) =>
    call<Reply<'tryDialogue'>>('POST', '/api/dialogues/try', { dialogue, lines, facts }),
  translateDialogue: (dialogue: unknown, language: string) =>
    call<Reply<'translateDialogue'>>('POST', '/api/dialogues/translate', { dialogue, language }),
  dialogueTranslations: (dialogue: unknown) =>
    call<Reply<'dialogueTranslations'>>('POST', '/api/dialogues/translations', { dialogue }),
  // What its NPCs do by hand, and what they log (the operator's routes).
  taskKinds: () => call<TaskKinds>('GET', '/api/task-kinds'),
  tasks: (id: string) => call<Reply<'listTasks'>>('GET', `/api/npcs/${enc(id)}/tasks`),
  createTask: (id: string, task: NewTask) => call<Reply<'createTask'>>('POST', `/api/npcs/${enc(id)}/tasks`, task),
  cancelTask: (id: string, taskId: number) => call<Reply<'cancelTask'>>('DELETE', `/api/npcs/${enc(id)}/tasks/${taskId}`),
  logs: (id: string, since?: number, level?: LogLevel) => {
    const q = new URLSearchParams();
    if (since) q.set('since', String(since));
    if (level) q.set('level', level);
    return call<Reply<'getNpcLogs'>>('GET', `/api/npcs/${enc(id)}/logs${q.size ? `?${q}` : ''}`);
  },
  liveTicket: () => call<Reply<'liveTicket'>>('POST', '/api/live/ticket'),
  forgetSettings: () => call<Reply<'forgetSettings'>>('POST', '/api/settings/forget'),
};

/**
 * The live list of NPCs (server-sent events), every second. With a token, the stream's
 * address carries a one-time ticket, never the token; a lost stream is opened again.
 */
export function live(onNpcs: (npcs: Npc[]) => void, onLost: () => void): () => void {
  let source: EventSource | null = null;
  let stopped = false;
  let retry: ReturnType<typeof setTimeout> | undefined;
  const open = async () => {
    let query = '';
    if (token()) {
      try {
        query = `?ticket=${enc((await api.liveTicket()).ticket)}`;
      } catch {
        onLost();
        retry = setTimeout(open, 5000);
        return;
      }
    }
    if (stopped) return;
    source = new EventSource(beside(`/api/live${query}`));
    source.addEventListener('npcs', (e) => {
      const data = JSON.parse((e as MessageEvent).data);
      if (Array.isArray(data.items)) onNpcs(data.items);
    });
    source.onerror = () => {
      onLost();
      // A ticket is used once: a new stream asks for another.
      source?.close();
      if (!stopped) retry = setTimeout(open, 5000);
    };
  };
  void open();
  return () => {
    stopped = true;
    clearTimeout(retry);
    source?.close();
  };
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
