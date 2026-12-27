/**
 * What does not hold together in a law, alone or beside the others. Pure: no database, no clock.
 *
 * Laws of every level add up in a place (its commune, its country, its federation...): none cancels
 * another. So what matters is what they do together: the same act punished twice, somebody one spares and
 * the other punishes, two laws nobody could obey at once.
 */
import { ACTIVE_DETECTIONS, ACTS, attributesOf, isGood, type ActCode, type Detection, type Subject } from './catalogue.js';
import { comparisonsOf, isGroup, meets, POI_PREFIX, type Comparison, type Condition, type Exemption, type Sanction } from './rules.js';

/** `error`: the law is refused. `warning`: it may be meant, somebody should look. */
export interface Finding {
  code:
    | 'never_met'
    | 'everybody_guilty'
    | 'dead_branch'
    | 'everybody_spared'
    | 'unknown_value'
    | 'nobody_watches'
    | 'milder_repeat'
    | 'unknown_place'
    | 'unknown_zone'
    | 'zone_elsewhere'
    | 'applies_nowhere'
    | 'punished_twice'
    | 'exemption_undone'
    | 'undoes_exemption'
    | 'impossible_to_obey';
  severity: 'error' | 'warning';
  /** The part of the law concerned. */
  path?: string;
  /** What is concerned: a value nobody sends, an exemption. */
  detail?: string;
  /** The other law, when it takes two. */
  otherId?: string;
}

/** What a review looks at. */
export interface Reviewed {
  authorityId: string;
  act: ActCode;
  subjects: Subject[];
  conditions: Condition[];
  exemptions: Exemption[];
  detections: Detection[];
  steps: Sanction[][];
}

// ── Can conditions be met? ───────────────────────────────────────────────────

/** How many steps a search may take; beyond, it is said possible: no finding rather than a wrong one. */
const BUDGET = 20_000;

type Candidates = Map<string, (number | string)[]>;
/** A condition that must hold (true) or must not. */
type Goal = [Condition, boolean];

/** Between a zone attribute and one zone: "is it in this one", a yes or no of its own. */
const IN = '@in:';

/** `c` with each zone asked for by itself: a fact may be in several at once. */
function eachZone(act: ActCode, c: Condition): Condition {
  if (isGroup(c)) return { ...c, of: c.of.map((inner) => eachZone(act, inner)) };
  if (!('values' in c) || !attributesOf(act)[c.attribute]?.zones) return c;
  return { op: c.op === 'one_of' ? 'any' : 'none', of: c.values.map((zone) => inZone(c.attribute, zone)) };
}
const inZone = (attribute: string, zone: string): Condition => ({ attribute: `${attribute}${IN}${zone}`, op: 'one_of', values: ['yes'] });

/** A circle on the ground, in metres from any one point of the body it is on. */
export interface Circle {
  code: string;
  x: number;
  y: number;
  z: number;
  radiusM: number;
}

/** What the map says of zones, as conditions always true: two apart are never both, one within another brings it. */
export function geometryOf(zones: Circle[]): Condition[] {
  const zone = (z: Circle): Condition => ({ attribute: 'zone', op: 'one_of', values: [z.code] });
  const never = (...of: Condition[]): Condition => ({ op: 'none', of: [{ op: 'all', of }] });
  return zones.flatMap((a, i) =>
    zones.slice(i + 1).flatMap((b) => {
      const apart = Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z);
      if (apart >= a.radiusM + b.radiusM) return [never(zone(a), zone(b))];
      const [small, big] = a.radiusM <= b.radiusM ? [a, b] : [b, a];
      return apart + small.radiusM <= big.radiusM ? [never(zone(small), { op: 'none', of: [zone(big)] })] : [];
    }),
  );
}

/** Marks an attribute as the other power's: it is not the same measure. */
const OTHERS = '@other';

const constantsOf = (c: Comparison): number[] => {
  if (c.op === 'between') return [c.from, c.to];
  return (c.op === 'at_least' || c.op === 'at_most') && typeof c.value === 'number' ? [c.value] : [];
};
const isRelation = (c: Comparison): boolean => (c.op === 'at_least' || c.op === 'at_most') && typeof c.value === 'object';

/**
 * The values worth trying for each attribute: a comparison only changes its answer at its own constants, so
 * those, one value between each two and one beyond each end stand for all the others.
 */
function candidatesFor(act: ActCode, goals: Goal[]): Candidates {
  const attributes = attributesOf(act);
  const comparisons = comparisonsOf(goals.map(([c]) => c));
  const out: Candidates = new Map();
  for (const name of new Set(comparisons.map((c) => c.attribute))) {
    const own = comparisons.filter((c) => c.attribute === name);
    if (name.includes(IN)) {
      out.set(name, ['yes', 'no']);
      continue;
    }
    const { type, choices, min = -Infinity, max = Infinity } = attributes[name.replace(OTHERS, '')];
    if (type === 'text') {
      const named = own.flatMap((c) => ('values' in c ? c.values : []));
      out.set(name, choices ? [...choices] : [...new Set(['', ...named])]);
      continue;
    }
    const at = [...new Set([...own.flatMap(constantsOf), ...(Number.isFinite(min) ? [min] : [])])].sort((a, b) => a - b);
    if (at.length === 0) at.push(0);
    const tried = [at[0] - 1, ...at.flatMap((v, i) => [v, i + 1 < at.length ? (v + at[i + 1]) / 2 : v + 1])];
    out.set(name, tried.filter((v) => v >= min && v < max));
  }
  return out;
}

function search(goals: Goal[], candidates: Candidates, relations: Map<string, boolean>, budget: { left: number }): boolean {
  if (--budget.left < 0) return true;
  const branches: Goal[] = [];
  const todo = [...goals];
  for (let goal = todo.pop(); goal; goal = todo.pop()) {
    const [c, wanted] = goal;
    if (isGroup(c)) {
      // "One of" that must hold, or "all" that must not: a choice, left for later.
      if (wanted === (c.op === 'any')) branches.push(goal);
      else todo.push(...c.of.map((inner): Goal => [inner, c.op === 'all']));
    } else if (isRelation(c)) {
      const key = JSON.stringify(c);
      if ((relations.get(key) ?? wanted) !== wanted) return false;
      relations = new Map(relations).set(key, wanted);
    } else {
      const left = (candidates.get(c.attribute) ?? []).filter((v) => meets(c, { [c.attribute]: v }) === wanted);
      if (left.length === 0) return false;
      candidates = new Map(candidates).set(c.attribute, left);
    }
  }
  const [branch, ...others] = branches;
  if (!branch) return true;
  const [group] = branch as [Extract<Condition, { of: Condition[] }>, boolean];
  // An "all" that must not hold: one of its parts fails. The two others: one of their parts holds.
  return group.of.some((inner) => search([...others, [inner, group.op !== 'all']], candidates, relations, budget));
}

/** Whether some fact meets every goal at once, `known` being true of any fact. */
function possible(act: ActCode, asked: Goal[], known: Condition[]): boolean {
  const goals = [...asked, ...known.map((c): Goal => [c, true])].map(([c, wanted]): Goal => [eachZone(act, c), wanted]);
  return search(goals, candidatesFor(act, goals), new Map(), { left: BUDGET });
}

const all = (of: Condition[]): Condition => ({ op: 'all', of });
/** Whether whatever meets `a` meets `b`. */
const implies = (act: ActCode, a: Condition[], b: Condition[], known: Condition[]): boolean =>
  !possible(act, [[all(a), true], [all(b), false]], known);

// ── A law alone ──────────────────────────────────────────────────────────────

/** The exemptions that can be told from a condition. */
function asCondition(e: Exemption): Condition | null {
  if (e.type === 'member') return { attribute: 'member', op: 'one_of', values: ['yes'] };
  if (e.type === 'standing') return { attribute: `standing_${e.domain}`, op: 'at_least', value: e.min };
  return null;
}

/** What a step takes: fixed credits, credits by unit, points. */
const weightOf = (step: Sanction[]): number[] => [
  step.reduce((n, s) => n + (s.type === 'fine' ? s.amount : 0), 0),
  step.reduce((n, s) => n + (s.type === 'fine' && s.per ? s.per.rate : 0), 0),
  step.reduce((n, s) => n + (s.type === 'standing' ? s.points : 0), 0),
];

/** What is wrong with a law whose rules read (`problemsOf`), whatever the others say; `known`: see {@link geometryOf}. */
export function reviewAlone(law: Omit<Reviewed, 'authorityId'>, known: Condition[] = []): Finding[] {
  const { act, conditions } = law;
  if (!possible(act, [[all(conditions), true]], known)) return [{ code: 'never_met', severity: 'error', path: 'conditions' }];
  const found: Finding[] = [];
  if (ACTS[act].common && !possible(act, [[all(conditions), false]], known)) {
    found.push({ code: 'everybody_guilty', severity: 'error', path: 'conditions' });
  }
  conditions.forEach((c, i) => {
    if (!isGroup(c) || c.op !== 'any') return;
    c.of.forEach((branch, j) => {
      const rest = conditions.filter((_, k) => k !== i);
      if (!possible(act, [[all([...rest, branch]), true]], known)) {
        found.push({ code: 'dead_branch', severity: 'warning', path: `conditions.${i}.of.${j}` });
      }
    });
  });
  const attributes = attributesOf(act);
  for (const c of comparisonsOf(conditions)) {
    const sent = attributes[c.attribute].suggestions;
    if (!sent || !('values' in c)) continue;
    const unknown = c.values.filter((v) => !sent.includes(v) && !(attributes[c.attribute].zones && v.startsWith(POI_PREFIX)));
    if (unknown.length > 0) found.push({ code: 'unknown_value', severity: 'warning', path: 'conditions', detail: unknown.join(', ') });
  }
  law.exemptions.forEach((e, i) => {
    const spared = asCondition(e);
    if (spared && implies(act, conditions, [spared], known)) {
      found.push({ code: 'everybody_spared', severity: 'warning', path: `exemptions.${i}` });
    }
  });
  if (!law.detections.some((d) => ACTIVE_DETECTIONS.includes(d))) {
    found.push({ code: 'nobody_watches', severity: 'warning', path: 'detections' });
  }
  law.steps.slice(1).forEach((step, i) => {
    const [before, after] = [weightOf(law.steps[i]), weightOf(step)];
    if (after.every((n, k) => n <= before[k]) && after.some((n, k) => n < before[k])) {
      found.push({ code: 'milder_repeat', severity: 'warning', path: `steps.${i + 1}` });
    }
  });
  return found;
}

// ── Two laws in the same place ───────────────────────────────────────────────

/** What depends on the power that asks: a citizen of the country may be a stranger to the village. */
const BY_POWER = ['member', 'offences', 'unpaid'];

function asOther(c: Condition): Condition {
  if (isGroup(c)) return { ...c, of: c.of.map(asOther) };
  const named = <T extends { attribute: string }>(x: T): T =>
    BY_POWER.includes(x.attribute) ? { ...x, attribute: `${x.attribute}${OTHERS}` } : x;
  const own = named(c);
  return (own.op === 'at_least' || own.op === 'at_most') && typeof own.value === 'object'
    ? { ...own, value: named(own.value) }
    : own;
}

/** The exemptions of `a` that `b` does not have. An authorization, or belonging, is worth something to its own power. */
function onlyIn(a: Reviewed, b: Reviewed): Exemption[] {
  const key = (e: Exemption, law: Reviewed) =>
    JSON.stringify(e.type === 'authorization' || e.type === 'member' ? [e, law.authorityId] : e);
  const others = new Set(b.exemptions.map((e) => key(e, b)));
  return a.exemptions.filter((e) => !others.has(key(e, a)));
}
const nameOf = (e: Exemption): string => (e.type === 'authorization' ? `authorization:${e.code}` : e.type);

/** What `law` and `other` do together, in a place and at a time both apply. */
export function reviewTogether(law: Reviewed, other: Reviewed & { id: string }, known: Condition[] = []): Finding[] {
  if (isGood(law.act) || law.act !== other.act || !law.subjects.some((s) => other.subjects.includes(s)) || !law.detections.some((d) => other.detections.includes(d))) return [];
  const { act } = law;
  const theirs = law.authorityId === other.authorityId ? other.conditions : other.conditions.map(asOther);
  const found: Finding[] = [];
  const add = (code: Finding['code'], more: Partial<Finding> = {}) =>
    found.push({ code, severity: 'warning', otherId: other.id, ...more });
  const covered = implies(act, law.conditions, theirs, known);
  const covers = implies(act, theirs, law.conditions, known);
  if (covered || covers) add('punished_twice', { detail: covered && covers ? 'same' : covered ? 'covered' : 'covers' });
  if (covered) for (const e of onlyIn(law, other)) add('exemption_undone', { path: 'exemptions', detail: nameOf(e) });
  if (covers) for (const e of onlyIn(other, law)) add('undoes_exemption', { detail: nameOf(e) });
  if (ACTS[act].common && !possible(act, [[all(law.conditions), false], [all(theirs), false]], known)) add('impossible_to_obey');
  return found;
}
