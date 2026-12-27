
import { t } from '../i18n';
import { unfinished } from '../lib/conditions';
// A definition: one NPC (or several alike) as its owner describes it
// (`config/client/*.yaml`, docs/NPC_CLIENT.md §5).

export type Spot = string | Record<string, unknown>;
export type Timetable = { days: string[]; actions?: Record<string, string[]>; always?: string[]; leave_when_off?: boolean };
export type Llm = {
  enabled?: boolean;
  model?: string;
  provider?: string;
  tools?: string[];
  persona?: string;
  /** The only language it speaks (`français`, `la langue des mineurs`); absent: the player's. */
  language?: string;
  [k: string]: unknown;
};
/** A subject a character does not talk about, and what it says instead. */
export type Dodge = { about: string[]; say: string; reveal?: Reveal };
/** The secret behind it: what it takes to be told, and what the character says then. */
export type Reveal = { id: string; when: string[]; say: string };
/** A step of its story with a player: what brings them there, who it is with them from then on. */
export type Stage = { title: string; when?: string[]; told?: string };
/** For the narration only. */
export type Backstage = { story?: string; secrets?: string; notes?: string };

/** What a dodge lacks: the client refuses it. */
export function checkDodges(dodges: Dodge[] | undefined): Issue[] {
  const out: Issue[] = [];
  if ((dodges ?? []).some((d) => !d.about.length || !d.say.trim())) out.push({ text: t('narration.dodgeIncomplete'), blocking: true });
  const lacks = (r: Reveal) => !r.id || !r.say.trim() || !r.when.length || r.when.some(unfinished);
  if ((dodges ?? []).some((d) => d.reveal && lacks(d.reveal))) out.push({ text: t('narration.revealIncomplete'), blocking: true });
  return out;
}

/** What a step lacks: the client refuses it. */
export type Tie = { who: string; bond: 'kin' | 'friend' | 'rival'; say?: string };

export function checkTies(ties: Tie[] | undefined): Issue[] {
  return (ties ?? []).some((x) => !x.who.trim()) ? [{ text: t('ties.incomplete'), blocking: true }] : [];
}

export function checkArc(arc: Stage[] | undefined): Issue[] {
  return (arc ?? []).some((s) => !s.title.trim() || (s.when ?? []).some(unfinished)) ? [{ text: t('arc.incomplete'), blocking: true }] : [];
}

export type DefinitionForm = {
  format_version: number;
  npc?: string;
  count?: number;
  name: string;
  action_profile: string[];
  home?: Spot;
  work_place?: Spot;
  schedule?: Timetable;
  mind?: string;
  dialogues?: string[];
  traits?: Record<string, number>;
  llm?: Llm;
  dodges?: Dodge[];
  backstage?: Backstage;
  arc?: Stage[];
  ties?: Tie[];
  [k: string]: unknown;
};

export type { DefinitionCatalog } from '../api';

export const HOURS = 25;
/** The grid's letters: `T` at work, `.` off (what the game has). */
export const LETTERS = ['T', '.'];

export function blankDefinition(): DefinitionForm {
  return {
    format_version: 1,
    name: t('definition.firstLast'),
    action_profile: ['llm_turn', 'detect_player_and_greet'],
    llm: { tools: ['say', 'no_op', 'remember'], persona: '' },
  };
}

/** A new day, off all day. */
export const offDay = () => '.'.repeat(HOURS);

/** The next letter of a cell, as a click cycles them. */
export function nextLetter(c: string): string {
  const i = LETTERS.indexOf(c);
  return LETTERS[(i + 1) % LETTERS.length];
}

export type Issue = { text: string; blocking: boolean };

/**
 * What the client knows around a definition: whether a language model is on, and the
 * dialogues that exist. Without it, only what the definition says on its own is checked.
 */
export type Around = { modelOn?: boolean; dialogues?: string[] };

export function checkDefinition(d: DefinitionForm, around: Around = {}): Issue[] {
  const out: Issue[] = [...checkDodges(d.dodges), ...checkArc(d.arc), ...checkTies(d.ties)];
  if (!d.name.trim() || d.name.length > 64) out.push({ text: t('definition.name164Characters'), blocking: true });
  if (!d.npc && d.count !== undefined && (d.count < 1 || d.count > 500)) out.push({ text: t('definition.countHint'), blocking: true });
  if (!d.action_profile.length && !d.mind) out.push({ text: t('definition.withoutMindSkillsNpc'), blocking: false });
  if (d.llm && !d.action_profile.includes('llm_turn'))
    out.push({ text: t('definition.hasPersonalityButCannot'), blocking: false });
  if (d.llm?.provider && d.llm.provider !== 'default' && !d.llm.model) out.push({ text: t('definition.anotherServerNameModel'), blocking: true });
  for (const [i, day] of (d.schedule?.days ?? []).entries()) {
    if (day.length !== HOURS) out.push({ text: t('definition.dayDoesNotHave', { v1: i + 1, HOURS: HOURS }), blocking: true });
    if ([...day].some((c) => !LETTERS.includes(c))) out.push({ text: t('definition.dayHasUnknownLetter', { v1: i + 1 }), blocking: true });
  }
  if (d.schedule && !d.schedule.days.length) out.push({ text: t('definition.timetableHasLeastOne'), blocking: true });
  // What the client would refuse, said before saving.
  if (d.action_profile.includes('going_to_work') && !d.work_place)
    out.push({ text: t('definition.workNeedsPlace'), blocking: true });
  if (d.action_profile.some((a) => a === 'going_to_work' || a === 'go_home') && !d.schedule)
    out.push({ text: t('definition.hoursNeedTimetable'), blocking: true });
  if (d.action_profile.includes('llm_turn') && !d.llm) out.push({ text: t('definition.speechNeedsPersonality'), blocking: true });
  // What would leave it silent or lost.
  if (d.llm && around.modelOn === false) out.push({ text: t('definition.noModelOn'), blocking: false });
  if (around.dialogues) {
    const known = new Set(around.dialogues);
    for (const id of d.dialogues ?? []) if (!known.has(id)) out.push({ text: t('definition.dialogueMissing', { id }), blocking: false });
  }
  return out;
}
