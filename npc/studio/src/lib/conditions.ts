// A condition as the client reads it (`need.social < 40`, `!at.depot`, `has.quest`), and as
// someone who does not read code builds it: a sentence with lists. What the builder does not
// know (`has.quest`, `shift.work`, `done.welcome`…) stays as written, so nothing is lost.

export type Cond =
  | { kind: 'need'; need: string; op: '<' | '>'; value: number }
  | { kind: 'at'; place: string; not: boolean }
  | { kind: 'other'; text: string };

const NEED = /^need\.(\w+)\s*(<|>)\s*(\d+(?:\.\d+)?)$/;
const AT = /^(!?)at\.(\w+)$/;

export function parseCond(s: string): Cond {
  const t = s.trim();
  const n = NEED.exec(t);
  if (n) return { kind: 'need', need: n[1], op: n[2] as '<' | '>', value: Number(n[3]) };
  const a = AT.exec(t);
  if (a) return { kind: 'at', place: a[2], not: a[1] === '!' };
  return { kind: 'other', text: t };
}

export function formatCond(c: Cond): string {
  if (c.kind === 'need') return `need.${c.need} ${c.op} ${c.value}`;
  if (c.kind === 'at') return `${c.not ? '!' : ''}at.${c.place}`;
  return c.text;
}

/** What a new row starts as: the first need, else the first place, else free text. */
export function newCond(needs: string[], places: string[]): Cond {
  if (needs.length) return { kind: 'need', need: needs[0], op: '<', value: 50 };
  if (places.length) return { kind: 'at', place: places[0], not: false };
  return { kind: 'other', text: '' };
}
