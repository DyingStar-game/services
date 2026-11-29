
import { t, tx } from '../i18n';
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

export type DefinitionCatalog = {
  actions: string[];
  tools: string[];
  places: string[];
  minds: string[];
  dialogues: string[];
  model: { enabled: boolean; default: string; providers: string[] };
  scheduleLetters: Record<string, string>;
};

export const HOURS = 25;
export const LETTERS = ['T', 't', 'r', 'a', '.', 'l'];

export function blankDefinition(): DefinitionForm {
  return {
    format_version: 1,
    name: t('Prénom Nom'),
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

export const ACTION_LABELS: Record<string, string> = {
  llm_turn: tx('parler avec un modèle de langage'),
  detect_player_and_greet: tx('saluer les joueurs qui passent'),
  go_home: tx('rentrer chez lui'),
  going_to_work: tx('aller au travail'),
  go_to_meal: tx('aller manger'),
  mandatory_activity: tx('aller à ses activités obligatoires'),
  take_a_walk: tx('se promener'),
  follow_player: tx('suivre un joueur qui le demande'),
};

export const TOOL_LABELS: Record<string, string> = {
  say: tx('parler'),
  no_op: tx('se taire quand il n’a rien à dire'),
  stop: tx('s’arrêter quand on le lui demande'),
  go_to_place: tx('aller à un lieu'),
  follow: tx('suivre quelqu’un'),
  remember: tx('se souvenir'),
  promise: tx('promettre'),
  renounce: tx('se dédire'),
  befriend: tx('se faire des amis'),
  social_status: tx('parler de sa corporation, de sa réputation'),
  wallet: tx('parler de son argent'),
  pay: tx('donner de l’argent'),
};

export type Issue = { text: string; blocking: boolean };

export function checkDefinition(d: DefinitionForm): Issue[] {
  const out: Issue[] = [];
  if (!d.name.trim() || d.name.length > 64) out.push({ text: t('Le nom : 1 à 64 caractères.'), blocking: true });
  if (!d.npc && d.count !== undefined && (d.count < 1 || d.count > 500)) out.push({ text: t('Combien : de 1 à 500.'), blocking: true });
  if (!d.action_profile.length && !d.mind) out.push({ text: t('Sans esprit ni savoir-faire, le PNJ ne fait rien.'), blocking: false });
  if (d.llm && !d.action_profile.includes('llm_turn'))
    out.push({ text: t('Il a une voix mais ne sait pas parler : cochez « parler avec un modèle de langage ».'), blocking: false });
  if (d.llm?.provider && d.llm.provider !== 'default' && !d.llm.model) out.push({ text: t('Avec un autre serveur, nommez le modèle.'), blocking: true });
  for (const [i, day] of (d.schedule?.days ?? []).entries()) {
    if (day.length !== HOURS) out.push({ text: t('Le jour {v1} n’a pas {HOURS} heures.', { v1: i + 1, HOURS: HOURS }), blocking: true });
    if ([...day].some((c) => !LETTERS.includes(c))) out.push({ text: t('Le jour {v1} a une lettre inconnue.', { v1: i + 1 }), blocking: true });
  }
  if (d.schedule && !d.schedule.days.length) out.push({ text: t('Un emploi du temps a au moins un jour.'), blocking: true });
  return out;
}
