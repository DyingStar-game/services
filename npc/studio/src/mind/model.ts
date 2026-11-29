// A mind as written (`config/minds/*.yaml`, docs/NPC_CERVEAU.md): its needs,
// its character, its goals and how it reaches them.

export type Span = { from: number; to: number };
export type Curve =
  | 'bool'
  | 'not'
  | 'linear'
  | 'inverse'
  | { linear: Span }
  | { inverse: Span }
  | { logistic: { mid: number; steep: number } }
  | { threshold: number };
export type Consider = { input: string; curve?: Curve };
export type Goal = { weight?: number; consider?: Consider[]; task: string; urgent?: boolean; about?: string; promise?: boolean };
export type Need = { start?: number; per_hour?: number; high?: string; low?: string };
export type TraitDef = number | { min?: number; max?: number; high?: string; low?: string };
export type Step = string | Record<string, unknown>;
export type Method = { when?: string[]; do: Step[] };
export type MindForm = {
  format_version: number;
  needs?: Record<string, Need>;
  traits?: Record<string, TraitDef>;
  goals: Record<string, Goal>;
  tasks: Record<string, Method[]>;
  operators?: Record<string, unknown>;
  dialogues?: string[];
};

/** A small mind that works: hungry, it eats; otherwise it strolls. */
export function blankMind(): MindForm {
  return {
    format_version: 1,
    needs: { faim: { start: 20, per_hour: 4, high: 'tu as faim' } },
    traits: { curieux: { min: 0.2, max: 0.9, high: 'curieux de tout', low: 'casanier' } },
    goals: {
      manger: { about: 'aller manger', consider: [{ input: 'need.faim', curve: { logistic: { mid: 65, steep: 0.15 } } }], task: 'manger' },
      flaner: { weight: 0.2, about: 'flâner', consider: [{ input: 'trait.curieux', curve: 'linear' }], task: 'flaner' },
    },
    tasks: {
      manger: [{ do: [{ walk_to: 'cantine' }, { wait: 900 }] }],
      flaner: [{ do: [{ stroll: 40 }] }],
    },
  };
}

// ─── Curves ──────────────────────────────────────────────────────────────────

export type CurveKind = 'bool' | 'not' | 'linear' | 'inverse' | 'logistic' | 'threshold';

export function curveKind(c: Curve | undefined): CurveKind {
  if (!c) return 'bool';
  if (typeof c === 'string') return c;
  return Object.keys(c)[0] as CurveKind;
}

/** The natural range of an input, for its graph and its slider. */
export function range(input: string): [number, number] {
  if (input.startsWith('need.')) return [0, 100];
  if (input === 'hour') return [0, 25];
  if (input === 'money') return [0, 1000];
  return [0, 1];
}

/** What a curve makes of a value, as the client computes it (`mind::utility::curve`). */
export function curveValue(c: Curve | undefined, x: number, input: string): number {
  const top = input.startsWith('need.') ? 100 : 1;
  const lin = (from: number, to: number) => Math.min(1, Math.max(0, (x - from) / (to - from)));
  let y: number;
  if (!c || c === 'bool') y = x > 0 ? 1 : 0;
  else if (c === 'not') y = x <= 0 ? 1 : 0;
  else if (c === 'linear') y = lin(0, top);
  else if (c === 'inverse') y = 1 - lin(0, top);
  else if ('linear' in c) y = lin(c.linear.from, c.linear.to);
  else if ('inverse' in c) y = 1 - lin(c.inverse.from, c.inverse.to);
  else if ('logistic' in c) y = 1 / (1 + Math.exp(-c.logistic.steep * (x - c.logistic.mid)));
  else y = x >= c.threshold ? 1 : 0;
  return Number.isFinite(y) ? Math.min(1, Math.max(0, y)) : 0;
}

/** A curve of a kind, with sensible parameters for its input. */
export function makeCurve(kind: CurveKind, input: string): Curve {
  const [lo, hi] = range(input);
  const mid = lo + (hi - lo) * 0.6;
  switch (kind) {
    case 'logistic':
      return { logistic: { mid, steep: hi > 10 ? 0.15 : 10 } };
    case 'threshold':
      return { threshold: mid };
    default:
      return kind;
  }
}

// ─── Steps ───────────────────────────────────────────────────────────────────

export type StepKind = 'named' | 'walk_to' | 'wait' | 'stroll' | 'meet' | 'chat' | 'action' | 'routine' | 'achieve';

export const STEP_LABELS: Record<StepKind, string> = {
  named: 'faire une autre tâche',
  walk_to: 'marcher jusqu’à un lieu',
  wait: 'attendre (minutes)',
  stroll: 'flâner (rayon en m)',
  meet: 'aller trouver quelqu’un',
  chat: 'discuter (minutes)',
  action: 'faire une action du jeu',
  routine: 'travailler (minutes)',
  achieve: 'obtenir (conditions)',
};

export function stepKind(s: Step): StepKind {
  return typeof s === 'string' ? 'named' : (Object.keys(s)[0] as StepKind);
}

/** A step in words, as the bench says it. */
export function describeStep(s: Step): string {
  if (typeof s === 'string') return `faire « ${s.replace(/_/g, ' ')} »`;
  const [k, v] = Object.entries(s)[0] ?? ['', ''];
  const minutes = (x: unknown) => Math.ceil(Number(x) / 60);
  switch (k) {
    case 'walk_to':
      return `marcher jusqu’à ${v}`;
    case 'wait':
      return `attendre ${minutes(v)} min`;
    case 'stroll':
      return `flâner (rayon ${v} m)`;
    case 'meet':
      return `aller trouver ${v}`;
    case 'chat':
      return `discuter ${minutes(v)} min`;
    case 'action':
      return `faire « ${v} »`;
    case 'routine': {
      const r = v as { actions?: string[]; seconds?: number };
      return `travailler (${(r.actions ?? []).join(', ')}) ${minutes(r.seconds ?? 0)} min`;
    }
    case 'achieve':
      return `obtenir ${(v as string[]).join(', ')}`;
    default:
      return k;
  }
}

/** A new step of a kind. */
export function makeStep(kind: StepKind, tasks: string[]): Step {
  switch (kind) {
    case 'named':
      return tasks[0] ?? 'flaner';
    case 'walk_to':
      return { walk_to: 'cantine' };
    case 'wait':
      return { wait: 600 };
    case 'stroll':
      return { stroll: 40 };
    case 'meet':
      return { meet: 'someone' };
    case 'chat':
      return { chat: 300 };
    case 'action':
      return { action: 'take_a_walk' };
    case 'routine':
      return { routine: { actions: [], seconds: 3600 } };
    case 'achieve':
      return { achieve: [] };
  }
}

// ─── Checks ──────────────────────────────────────────────────────────────────

export type Issue = { where: string; text: string; blocking: boolean };

const NAME = /^[a-z0-9_]{1,40}$/;

/** What is wrong, in plain words; blocking issues prevent saving. */
export function checkMind(m: MindForm): Issue[] {
  const out: Issue[] = [];
  const tasks = Object.keys(m.tasks ?? {});
  const needs = Object.keys(m.needs ?? {});
  const traits = Object.keys(m.traits ?? {});
  for (const [n, d] of Object.entries(m.needs ?? {})) {
    if (!NAME.test(n)) out.push({ where: `besoin ${n}`, text: 'Un nom de besoin : minuscules, chiffres et « _ ».', blocking: true });
    if ((d.start ?? 0) < 0 || (d.start ?? 0) > 100) out.push({ where: `besoin ${n}`, text: 'Il démarre entre 0 et 100.', blocking: true });
  }
  for (const [n, t] of Object.entries(m.traits ?? {})) {
    if (!NAME.test(n)) out.push({ where: `trait ${n}`, text: 'Un nom de trait : minuscules, chiffres et « _ ».', blocking: true });
    if (typeof t === 'object' && (t.min ?? 0) > (t.max ?? 1)) out.push({ where: `trait ${n}`, text: 'Le minimum dépasse le maximum.', blocking: true });
  }
  if (!Object.keys(m.goals ?? {}).length) out.push({ where: 'buts', text: 'Sans but, le PNJ ne fait rien.', blocking: true });
  for (const [n, g] of Object.entries(m.goals ?? {})) {
    if (!NAME.test(n)) out.push({ where: `but ${n}`, text: 'Un nom de but : minuscules, chiffres et « _ ».', blocking: true });
    if (!tasks.includes(g.task)) out.push({ where: `but ${n}`, text: `La tâche « ${g.task} » n’existe pas.`, blocking: true });
    for (const c of g.consider ?? []) {
      const [p, name] = c.input.split('.');
      if (p === 'need' && !needs.includes(name)) out.push({ where: `but ${n}`, text: `Il regarde le besoin « ${name} », qui n’existe pas.`, blocking: true });
      if (p === 'trait' && !traits.includes(name)) out.push({ where: `but ${n}`, text: `Il regarde le trait « ${name} », qui n’existe pas.`, blocking: true });
    }
    if (!(g.consider ?? []).length) out.push({ where: `but ${n}`, text: 'Rien ne le motive : il vaut toujours son poids.', blocking: false });
  }
  for (const [n, methods] of Object.entries(m.tasks ?? {})) {
    if (!methods.length) out.push({ where: `tâche ${n}`, text: 'Cette tâche n’a aucune façon de se faire.', blocking: true });
    for (const meth of methods) {
      if (!meth.do.length) out.push({ where: `tâche ${n}`, text: 'Une façon de faire sans étape.', blocking: true });
      for (const s of meth.do)
        if (typeof s === 'string' && !tasks.includes(s) && !(m.operators ?? {})[s])
          out.push({ where: `tâche ${n}`, text: `L’étape « ${s} » n’est ni une tâche ni une opération.`, blocking: true });
    }
  }
  const used = new Set(Object.values(m.goals ?? {}).map((g) => g.task));
  for (const methods of Object.values(m.tasks ?? {})) for (const meth of methods) for (const s of meth.do) if (typeof s === 'string') used.add(s);
  for (const t of tasks) if (!used.has(t)) out.push({ where: `tâche ${t}`, text: 'Aucun but ni aucune tâche ne s’en sert.', blocking: false });
  return out;
}
