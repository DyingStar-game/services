
import { t, tx, type Key } from '../i18n';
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
export type Trigger = { hears: string[] } | { meets: 'player' | 'npc' } | { becomes: string };
export type RuleEffect =
  | { say: string }
  | { dialogue: string }
  | { want: { goal: string; strength?: number; for?: number } }
  | { set: Record<string, unknown> };
export type RuleDef = { about?: string; on: Trigger; when?: string[]; then: RuleEffect[]; cooldown?: number };

export type MindForm = {
  format_version: number;
  needs?: Record<string, Need>;
  traits?: Record<string, TraitDef>;
  goals: Record<string, Goal>;
  tasks: Record<string, Method[]>;
  operators?: Record<string, unknown>;
  dialogues?: string[];
  rules?: Record<string, RuleDef>;
};

export type TriggerKind = 'hears' | 'meets_player' | 'meets_npc' | 'becomes';
export const TRIGGERS: [TriggerKind, Key][] = [
  ['meets_player', tx('mind.playerComesNear')],
  ['meets_npc', tx('mind.anotherNpcComesNear')],
  ['hears', tx('mind.playerSays')],
  ['becomes', tx('mind.conditionBecomesTrue')],
];

export function triggerKind(t: Trigger): TriggerKind {
  if ('hears' in t) return 'hears';
  if ('becomes' in t) return 'becomes';
  return t.meets === 'npc' ? 'meets_npc' : 'meets_player';
}

export function makeTrigger(k: TriggerKind): Trigger {
  switch (k) {
    case 'hears':
      return { hears: ['bonjour'] };
    case 'becomes':
      return { becomes: 'need.social < 20' };
    case 'meets_npc':
      return { meets: 'npc' };
    default:
      return { meets: 'player' };
  }
}

export type EffectKind = 'say' | 'dialogue' | 'want' | 'set';
export const EFFECTS: [EffectKind, Key][] = [
  ['say', tx('mind.says')],
  ['dialogue', tx('mind.opensDialogue')],
  ['want', tx('mind.wants')],
  ['set', tx('mind.remembers')],
];

export const effectKind = (e: RuleEffect): EffectKind => Object.keys(e)[0] as EffectKind;

export function makeEffect(k: EffectKind, m: MindForm): RuleEffect {
  switch (k) {
    case 'say':
      return { say: '' };
    case 'dialogue':
      return { dialogue: m.dialogues?.[0] ?? '' };
    case 'want':
      return { want: { goal: Object.keys(m.goals)[0] ?? '', strength: 0.7, for: 3600 } };
    case 'set':
      return { set: { 'has.fact': true } };
  }
}

/**
 * A small mind that works with what the game has: alone, it goes to talk to someone near;
 * otherwise it strolls. Its ids are technical; its words (what it feels, what a goal is
 * about) are written in the interface language, for its model.
 */
export function blankMind(): MindForm {
  return {
    format_version: 1,
    needs: { social: { start: 60, per_hour: -5, low: t('mind.lonely') } },
    traits: { curious: { min: 0.2, max: 0.9, high: t('mind.curiousAboutEverything'), low: t('mind.homebody') } },
    goals: {
      chat: {
        about: t('labels.chat'),
        consider: [
          { input: 'need.social', curve: { inverse: { from: 0, to: 100 } } },
          { input: 'nearby.npc', curve: 'bool' },
        ],
        task: 'chat',
      },
      wander: { weight: 0.2, about: t('common.wander'), consider: [{ input: 'trait.curious', curve: 'linear' }], task: 'wander' },
    },
    tasks: {
      chat: [{ do: [{ meet: 'someone' }, 'talk'] }],
      wander: [{ do: [{ stroll: 40 }] }],
    },
    operators: { talk: { primitive: { chat: 45 }, effects: { 'need.social': 50 } } },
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

export const STEP_LABELS: Record<StepKind, Key> = {
  named: tx('mind.doAnotherTask'),
  walk_to: tx('mind.walkPlace'),
  wait: tx('mind.waitMinutes'),
  stroll: tx('mind.wanderRadiusM'),
  meet: tx('mind.goFindSomeone'),
  chat: tx('mind.chatMinutes'),
  action: tx('mind.doGameAction'),
  routine: tx('mind.workMinutes'),
  achieve: tx('mind.obtainConditions'),
};

export function stepKind(s: Step): StepKind {
  return typeof s === 'string' ? 'named' : (Object.keys(s)[0] as StepKind);
}

/** A step in words, as the bench says it. */
export function describeStep(s: Step): string {
  if (typeof s === 'string') return t('mind.do', { v1: s.replace(/_/g, ' ') });
  const [k, v] = Object.entries(s)[0] ?? ['', ''];
  const minutes = (x: unknown) => Math.ceil(Number(x) / 60);
  switch (k) {
    case 'walk_to':
      return t('mind.walk', { v: v });
    case 'wait':
      return t('mind.waitMin', { n: minutes(v) });
    case 'stroll':
      return t('mind.wanderRadius', { v: v });
    case 'meet':
      return t('mind.goFind', { v });
    case 'chat':
      return t('mind.chatMin', { n: minutes(v) });
    case 'action':
      return t('mind.doAction', { v: v });
    case 'routine': {
      const r = v as { actions?: string[]; seconds?: number };
      return t('mind.workMin', { actions: (r.actions ?? []).join(', '), n: minutes(r.seconds ?? 0) });
    }
    case 'achieve':
      return t('mind.obtain', { conditions: (v as string[]).join(', ') });
    default:
      return k;
  }
}

/** A new step of a kind. */
export function makeStep(kind: StepKind, tasks: string[]): Step {
  switch (kind) {
    case 'named':
      return tasks[0] ?? 'wander';
    case 'walk_to':
      return { walk_to: 'depot' };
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
    if (!NAME.test(n)) out.push({ where: t('mind.needN', { n }), text: t('mind.needNameLowercaseLetters'), blocking: true });
    if ((d.start ?? 0) < 0 || (d.start ?? 0) > 100) out.push({ where: t('mind.needN', { n }), text: t('mind.startHint'), blocking: true });
  }
  for (const [n, def] of Object.entries(m.traits ?? {})) {
    if (!NAME.test(n)) out.push({ where: t('mind.traitN', { n }), text: t('mind.traitNameLowercaseLetters'), blocking: true });
    if (typeof def === 'object' && (def.min ?? 0) > (def.max ?? 1)) out.push({ where: t('mind.traitN', { n }), text: t('mind.minimumExceedsMaximum'), blocking: true });
  }
  if (!Object.keys(m.goals ?? {}).length) out.push({ where: t('mind.goalsWord'), text: t('mind.withoutGoalNpcDoes'), blocking: true });
  for (const [n, g] of Object.entries(m.goals ?? {})) {
    if (!NAME.test(n)) out.push({ where: t('mind.goalN', { n }), text: t('mind.goalNameLowercaseLetters'), blocking: true });
    if (!tasks.includes(g.task)) out.push({ where: t('mind.goalN', { n }), text: t('mind.taskDoesNotExist', { task: g.task }), blocking: true });
    for (const c of g.consider ?? []) {
      const [p, name] = c.input.split('.');
      if (p === 'need' && !needs.includes(name)) out.push({ where: t('mind.goalN', { n }), text: t('mind.looksNeedWhichDoes', { name: name }), blocking: true });
      if (p === 'trait' && !traits.includes(name)) out.push({ where: t('mind.goalN', { n }), text: t('mind.looksTraitWhichDoes', { name: name }), blocking: true });
    }
    if (!(g.consider ?? []).length) out.push({ where: t('mind.goalN', { n }), text: t('mind.nothingDrivesAlwaysWorth'), blocking: false });
  }
  for (const [n, methods] of Object.entries(m.tasks ?? {})) {
    if (!methods.length) out.push({ where: t('mind.taskN', { n: n }), text: t('mind.taskHasNoWay'), blocking: true });
    for (const meth of methods) {
      if (!meth.do.length) out.push({ where: t('mind.taskN', { n: n }), text: t('mind.wayDoingNoStep'), blocking: true });
      for (const s of meth.do)
        if (typeof s === 'string' && !tasks.includes(s) && !(m.operators ?? {})[s])
          out.push({ where: t('mind.taskN', { n: n }), text: t('mind.stepNeitherTaskNor', { s: s }), blocking: true });
    }
  }
  for (const [n, r] of Object.entries(m.rules ?? {})) {
    const where = t('mind.ruleN', { n: n });
    if (!NAME.test(n)) out.push({ where, text: t('mind.ruleNameLowercaseLetters'), blocking: true });
    if ('hears' in r.on && !r.on.hears.filter((w) => w.trim()).length) out.push({ where, text: t('mind.whichWordsMustPlayer'), blocking: true });
    if (!r.then.length) out.push({ where, text: t('mind.doesNothingAddEffect'), blocking: true });
    for (const e of r.then) {
      if ('say' in e && !e.say.trim()) out.push({ where, text: t('mind.lineEmpty'), blocking: true });
      if ('want' in e && !m.goals[e.want.goal]) out.push({ where, text: t('mind.goalDoesNotExist', { goal: e.want.goal }), blocking: true });
      if ('dialogue' in e && !(m.dialogues ?? []).includes(e.dialogue))
        out.push({ where, text: t('mind.dialogueNotTickedDialogues', { dialogue: e.dialogue }), blocking: true });
      if ('set' in e && Object.keys(e.set).some((k) => !k.startsWith('has.')))
        out.push({ where, text: t('mind.onlyRemembersHasFacts'), blocking: true });
    }
  }
  const used = new Set(Object.values(m.goals ?? {}).map((g) => g.task));
  for (const methods of Object.values(m.tasks ?? {})) for (const meth of methods) for (const s of meth.do) if (typeof s === 'string') used.add(s);
  for (const task of tasks) if (!used.has(task)) out.push({ where: t('mind.taskNamed', { task }), text: t('mind.noGoalTaskUses'), blocking: false });
  return out;
}
