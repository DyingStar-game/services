// A dialogue as written (the client's `DialogueFile`), its canvas, and the
// checks a non-technical author understands.

import type { Edge, Node } from '@xyflow/react';
import { t } from '../i18n';

export type Choice = { match?: string[]; intent?: string; to: string; when?: string[] };
export type Otherwise = { say?: string; llm?: string; to?: string };
export type NodeDef = {
  say?: string;
  llm?: string;
  facts?: string[];
  effects?: Record<string, unknown>;
  /** A gesture of the game's emote wheel played with the line. */
  emote?: string;
  choices?: Choice[];
  otherwise?: Otherwise;
  end?: boolean;
};
/** One text of a translation (or the words of a `match`), with the fingerprint of the source it was made from. */
export type TranslationEntry = { src: string; text?: string; words?: string[] };
export type Translation = { reviewed?: boolean; entries: Record<string, TranslationEntry> };
export type DialogueFile = {
  format_version: number;
  id: string;
  /** Names kept as they are when it is translated (places, corporations). */
  glossary?: string[];
  /** The same tree in other languages, by language; read by the author before it is played. */
  translations?: Record<string, Translation>;
  /** Lines said with no model and no tree, by occasion (`greeting`, `busy`). */
  barks?: Record<string, string[]>;
  style?: { tone?: string; language?: string; examples?: { player: string; npc: string }[] };
  start: { match?: string[]; intent?: string; node: string; when?: string[]; once?: boolean };
  nodes: Record<string, NodeDef>;
  layout?: Record<string, [number, number]>;
};

export const START = '__start__';

/** A new dialogue: one line, said when someone greets the NPC. */
export function blank(id: string): DialogueFile {
  return {
    format_version: 1,
    id,
    start: { match: ['bonjour'], node: 'accueil' },
    nodes: { accueil: { say: t('dialogue.helloWhatCanI'), end: true } },
    layout: { [START]: [0, 0], accueil: [0, 140] },
  };
}

export type CardData = { id: string; node: NodeDef; first: boolean; issues: string[] };
export type StartData = { start: DialogueFile['start'] };

/** The canvas: a start card, a card per line, an arrow per answer. */
export function toFlow(d: DialogueFile): { nodes: Node[]; edges: Edge[] } {
  const issues = check(d);
  const at = (id: string, i: number): { x: number; y: number } => {
    const p = d.layout?.[id];
    return p ? { x: p[0], y: p[1] } : { x: (i % 4) * 300, y: 160 + Math.floor(i / 4) * 220 };
  };
  const nodes: Node[] = [
    { id: START, type: 'start', position: at(START, 0), data: { start: d.start } satisfies StartData, deletable: false },
    ...Object.entries(d.nodes).map(([id, node], i) => ({
      id,
      type: 'line',
      position: at(id, i),
      data: { id, node, first: d.start.node === id, issues: issues.filter((x) => x.node === id).map((x) => x.text) } satisfies CardData,
    })),
  ];
  const edges: Edge[] = [{ id: 'start', source: START, target: d.start.node, deletable: false, label: t('dialogue.playerStarts') }];
  for (const [id, n] of Object.entries(d.nodes)) {
    (n.choices ?? []).forEach((c, i) =>
      edges.push({ id: `${id}#${i}`, source: id, target: c.to, label: answerLabel(c), data: { from: id, index: i } }),
    );
    if (n.otherwise?.to)
      edges.push({ id: `${id}#otherwise`, source: id, target: n.otherwise.to, label: 'sinon', style: { strokeDasharray: '6 4' }, data: { from: id, otherwise: true } });
  }
  return { nodes, edges };
}

export function answerLabel(c: Choice): string {
  if (c.match?.length) return c.match.map((w) => t('dialogue.text', { w: w })).join(' / ');
  if (c.intent) return c.intent;
  return t('dialogue.answerSpecified');
}

/** Positions back into the dialogue, so it opens as it was left. */
export function withLayout(d: DialogueFile, nodes: Node[]): DialogueFile {
  const layout: Record<string, [number, number]> = {};
  for (const n of nodes) layout[n.id] = [Math.round(n.position.x), Math.round(n.position.y)];
  return { ...d, layout };
}

/** A name for a new line: `etape_2`, `etape_3`… */
export function freshId(d: DialogueFile): string {
  for (let i = 2; ; i++) if (!d.nodes[`step_${i}`]) return `step_${i}`;
}

export type Issue = { node: string | null; text: string; blocking: boolean };

/** What is wrong, in plain words; blocking issues prevent saving. */
export function check(d: DialogueFile): Issue[] {
  const out: Issue[] = [];
  const ids = Object.keys(d.nodes);
  if (!/^[A-Za-z0-9_-]{1,64}$/.test(d.id)) out.push({ node: null, text: t('dialogue.dialogueNameLettersDigits'), blocking: true });
  if (!d.nodes[d.start.node]) out.push({ node: null, text: t('dialogue.dialogueStartsNoLine'), blocking: true });
  if (!d.start.match?.length && !d.start.intent)
    out.push({ node: null, text: t('dialogue.nothingOpensAddWord'), blocking: false });
  for (const [id, n] of Object.entries(d.nodes)) {
    if (!n.say?.trim() && !n.llm?.trim()) out.push({ node: id, text: t('dialogue.lineEmptyWriteWhat'), blocking: true });
    if (Object.keys(n.effects ?? {}).some((k) => /^(has|knows)\.$/.test(k))) out.push({ node: id, text: t('dialogue.effectNoName'), blocking: true });
    // What needs a model: with none on, the player gets a silence, or is not understood.
    if (n.llm?.trim() && !n.say?.trim()) out.push({ node: id, text: t('dialogue.lineMuteWithoutModel'), blocking: false });
    if ((n.choices ?? []).some((c) => c.intent && !c.match?.length))
      out.push({ node: id, text: t('dialogue.answerNeedsModel'), blocking: false });
    for (const c of n.choices ?? []) {
      if (!d.nodes[c.to]) out.push({ node: id, text: t('dialogue.answerLeadsLineNo'), blocking: true });
      if (!c.match?.length && !c.intent) out.push({ node: id, text: t('dialogue.answerHasNeitherKeyword'), blocking: true });
    }
    if (n.otherwise?.to && !d.nodes[n.otherwise.to]) out.push({ node: id, text: t('dialogue.otherwiseLeadsLineNo'), blocking: true });
    if (!n.end && !(n.choices ?? []).length && !n.otherwise)
      out.push({ node: id, text: t('dialogue.nothingFollowsLineAdd'), blocking: false });
  }
  // Lines nobody reaches.
  const seen = new Set<string>();
  const walk = (id: string) => {
    if (seen.has(id) || !d.nodes[id]) return;
    seen.add(id);
    const n = d.nodes[id];
    (n.choices ?? []).forEach((c) => walk(c.to));
    if (n.otherwise?.to) walk(n.otherwise.to);
  };
  walk(d.start.node);
  for (const id of ids) if (!seen.has(id)) out.push({ node: id, text: t('dialogue.noAnswerLeadsLine'), blocking: false });
  return out;
}

/** Remove a line, and the answers that led to it. */
export function removeNode(d: DialogueFile, id: string): DialogueFile {
  const nodes: Record<string, NodeDef> = {};
  for (const [k, n] of Object.entries(d.nodes)) {
    if (k === id) continue;
    nodes[k] = {
      ...n,
      choices: (n.choices ?? []).filter((c) => c.to !== id),
      otherwise: n.otherwise?.to === id ? undefined : n.otherwise,
    };
  }
  const layout = { ...(d.layout ?? {}) };
  delete layout[id];
  return { ...d, nodes, layout };
}

/** Rename a line everywhere it is named. */
export function renameNode(d: DialogueFile, from: string, to: string): DialogueFile {
  if (from === to || d.nodes[to]) return d;
  const fix = (x: string) => (x === from ? to : x);
  const nodes: Record<string, NodeDef> = {};
  for (const [k, n] of Object.entries(d.nodes)) {
    nodes[fix(k)] = {
      ...n,
      choices: n.choices?.map((c) => ({ ...c, to: fix(c.to) })),
      otherwise: n.otherwise ? { ...n.otherwise, to: n.otherwise.to && fix(n.otherwise.to) } : undefined,
    };
  }
  const layout: Record<string, [number, number]> = {};
  for (const [k, p] of Object.entries(d.layout ?? {})) layout[fix(k)] = p;
  return { ...d, nodes, layout, start: { ...d.start, node: fix(d.start.node) } };
}

/** Without what is empty, as the client keeps it. */
export function clean(d: DialogueFile): DialogueFile {
  const nodes: Record<string, NodeDef> = {};
  for (const [k, n] of Object.entries(d.nodes)) {
    const c: NodeDef = {};
    if (n.say?.trim()) c.say = n.say.trim();
    if (n.llm?.trim()) c.llm = n.llm.trim();
    if (n.facts?.length) c.facts = n.facts.filter((f) => f.trim());
    if (n.effects && Object.keys(n.effects).length) c.effects = n.effects;
    if (n.emote) c.emote = n.emote;
    if (n.choices?.length) c.choices = n.choices.map((x) => ({ ...x, match: x.match?.filter((w) => w.trim()), when: x.when?.filter((w) => w.trim()) }));
    if (n.otherwise && (n.otherwise.say || n.otherwise.llm || n.otherwise.to)) c.otherwise = n.otherwise;
    if (n.end) c.end = true;
    nodes[k] = c;
  }
  const barks = Object.fromEntries(
    Object.entries(d.barks ?? {})
      .map(([k, v]) => [k, v.map((l) => l.trim()).filter(Boolean)] as const)
      .filter(([, v]) => v.length),
  );
  const { barks: _drop, ...rest } = d;
  return { ...rest, ...(Object.keys(barks).length ? { barks } : {}), nodes };
}
