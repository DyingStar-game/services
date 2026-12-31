// A condition as the client reads it (`need.social < 40`, `!at.depot`, `trust >= 40`), and as
// someone who does not read code builds it: a sentence with lists. What the builder does not
// know (`has.quest`, `shift.work`…) stays as written, so nothing is lost.

/** How far a player's story with the character is: its trust, the days they met, the step of the arc. */
export const STORY = ['trust', 'days', 'stage'] as const;
/** Something said once and for all: a secret told to this player, known to all, a dialogue led to its end. */
export const TOLD = ['knows', 'world', 'done'] as const;
type Story = (typeof STORY)[number];
type Told = (typeof TOLD)[number];

export type Cond =
  | { kind: 'need'; need: string; op: '<' | '>'; value: number }
  | { kind: 'at'; place: string; not: boolean }
  | { kind: Story; op: '>=' | '<'; value: number }
  | { kind: Told; id: string; not: boolean }
  | { kind: 'other'; text: string };

const NEED = /^need\.(\w+)\s*(<|>)\s*(\d+(?:\.\d+)?)$/;
const AT = /^(!?)at\.(\w+)$/;
const FAR = /^(trust|days|stage)\s*(>=|<)\s*(-?\d+)$/;
const SAID = /^(!?)(knows|world|done)\.([\p{L}\p{N}_-]*)$/u;

export function parseCond(s: string): Cond {
  const t = s.trim();
  const n = NEED.exec(t);
  if (n) return { kind: 'need', need: n[1], op: n[2] as '<' | '>', value: Number(n[3]) };
  const a = AT.exec(t);
  if (a) return { kind: 'at', place: a[2], not: a[1] === '!' };
  const f = FAR.exec(t);
  if (f) return { kind: f[1] as Story, op: f[2] as '>=' | '<', value: Number(f[3]) };
  const d = SAID.exec(t);
  if (d) return { kind: d[2] as Told, id: d[3], not: d[1] === '!' };
  return { kind: 'other', text: t };
}

export const isStory = (c: Cond): c is Extract<Cond, { kind: Story }> => (STORY as readonly string[]).includes(c.kind);
export const isTold = (c: Cond): c is Extract<Cond, { kind: Told }> => (TOLD as readonly string[]).includes(c.kind);

export function formatCond(c: Cond): string {
  if (c.kind === 'need') return `need.${c.need} ${c.op} ${c.value}`;
  if (c.kind === 'at') return `${c.not ? '!' : ''}at.${c.place}`;
  if (isStory(c)) return `${c.kind} ${c.op} ${c.value}`;
  if (isTold(c)) return `${c.not ? '!' : ''}${c.kind}.${c.id}`;
  return c.text;
}

/** What a row of this kind starts as. */
export function startOf(kind: Cond['kind'], needs: string[], places: string[]): Cond {
  switch (kind) {
    case 'need':
      return { kind, need: needs[0], op: '<', value: 50 };
    case 'at':
      return { kind, place: places[0], not: false };
    case 'trust':
      return { kind, op: '>=', value: 20 };
    case 'days':
    case 'stage':
      return { kind, op: '>=', value: 2 };
    case 'knows':
    case 'world':
    case 'done':
      return { kind, id: '', not: false };
    default:
      return { kind: 'other', text: '' };
  }
}

/** What a new row starts as: the first need, else the first place, else free text. */
export const newCond = (needs: string[], places: string[]): Cond => startOf(needs.length ? 'need' : places.length ? 'at' : 'other', needs, places);

/** A condition still to be filled in: the client would refuse it. */
export const unfinished = (s: string): boolean => {
  const c = parseCond(s);
  return isTold(c) ? !c.id : c.kind === 'other' && !c.text;
};
