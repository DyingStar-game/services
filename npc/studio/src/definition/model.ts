
import { t, tx, type Key } from '../i18n';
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
  [k: string]: unknown;
};
export type DefinitionForm = {
  format_version: number;
  npc?: string;
  count?: number;
  name: string;
  action_profile: string[];
  home?: Spot;
  work_place?: Spot;
  meal_place?: Spot;
  mandatory_place?: Spot;
  schedule?: Timetable;
  mind?: string;
  dialogues?: string[];
  traits?: Record<string, number>;
  llm?: Llm;
  [k: string]: unknown;
};

export type { DefinitionCatalog } from '../api';

export const HOURS = 25;
export const LETTERS = ['T', 't', 'r', 'a', '.', 'l'];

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

export const ACTION_LABELS: Record<string, Key> = {
  llm_turn: tx('definition.speakLanguageModel'),
  detect_player_and_greet: tx('definition.greetPassingPlayers'),
  go_home: tx('definition.goHome'),
  going_to_work: tx('definition.goWork'),
  go_to_meal: tx('common.goEat'),
  mandatory_activity: tx('definition.goMandatoryActivities'),
  take_a_walk: tx('definition.takeWalk'),
  follow_player: tx('definition.followPlayerWhoAsks'),
};

export const TOOL_LABELS: Record<string, Key> = {
  say: tx('definition.speak'),
  no_op: tx('definition.keepQuietWhenHas'),
  stop: tx('definition.stopWhenAsked'),
  go_to_place: tx('definition.goPlace'),
  follow: tx('definition.followSomeone'),
  remember: tx('definition.remember'),
  promise: tx('definition.promise'),
  renounce: tx('definition.takeBackWord'),
  befriend: tx('definition.makeFriends'),
  social_status: tx('definition.talkAboutCorporationReputation'),
  wallet: tx('definition.talkAboutMoney'),
  pay: tx('definition.giveMoney'),
};

export type Issue = { text: string; blocking: boolean };

export function checkDefinition(d: DefinitionForm): Issue[] {
  const out: Issue[] = [];
  if (!d.name.trim() || d.name.length > 64) out.push({ text: t('definition.name164Characters'), blocking: true });
  if (!d.npc && d.count !== undefined && (d.count < 1 || d.count > 500)) out.push({ text: t('definition.countHint'), blocking: true });
  if (!d.action_profile.length && !d.mind) out.push({ text: t('definition.withoutMindSkillsNpc'), blocking: false });
  if (d.llm && !d.action_profile.includes('llm_turn'))
    out.push({ text: t('definition.hasVoiceButCannot'), blocking: false });
  if (d.llm?.provider && d.llm.provider !== 'default' && !d.llm.model) out.push({ text: t('definition.anotherServerNameModel'), blocking: true });
  for (const [i, day] of (d.schedule?.days ?? []).entries()) {
    if (day.length !== HOURS) out.push({ text: t('definition.dayDoesNotHave', { v1: i + 1, HOURS: HOURS }), blocking: true });
    if ([...day].some((c) => !LETTERS.includes(c))) out.push({ text: t('definition.dayHasUnknownLetter', { v1: i + 1 }), blocking: true });
  }
  if (d.schedule && !d.schedule.days.length) out.push({ text: t('definition.timetableHasLeastOne'), blocking: true });
  return out;
}
