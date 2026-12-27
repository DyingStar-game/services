
// Plain words for what the client reports.
import { ApiError } from './api';
import { has, t } from './i18n';

/** The kinds of ids the client names: each worded in `locales` as `<category>.<id>`. */
export type Category =
  | 'action'
  | 'tool'
  | 'place'
  | 'activity'
  | 'status'
  | 'role'
  | 'goal'
  | 'need'
  | 'trait'
  | 'input'
  | 'emote'
  | 'feeling'
  | 'benchFamily'
  | 'bark'
  | 'loreTag';

/**
 * An id the client names (an action, a place, a need…), in the interface language. Ids
 * stay technical in the files and the API; one without words (a need or a goal the owner
 * made up) is shown as written, its `_` as spaces.
 */
export function label(category: Category, id: string): string {
  const key = `${category}.${id}`;
  return has(key) ? t(key) : id.replace(/_/g, ' ');
}

export const status = (s: string | null) => (s ? label('status', s) : t('labels.outGame'));
export const role = (r: string | undefined) => (r ? label('role', r) : null);
export const goal = (g: string | null) => (g ? label('goal', g) : null);

/** What an API error means for someone who does not read code. */
export function explain(e: unknown): string {
  const m = e instanceof Error ? e.message : String(e);
  // The client's own refusals, by what they say.
  if (/another character is already named '([^']+)'/.test(m)) return t('characters.nameTaken', { name: m.match(/named '([^']+)'/)![1] });
  if (/renamed less than 24 hours ago/.test(m)) return t('labels.renamedRecently');
  if (/sanctioned NPC keeps its name/.test(m)) return t('labels.sanctionedKeepsName');
  if (/an NPC is already named (.+)/.test(m)) return t('characters.nameTakenInGame', { name: m.match(/an NPC is already named (.+?)\s*$/)![1] });
  if (/a first and a last name|firstName and lastName/.test(m)) return t('characters.nameFirstLast');
  if (/already named/.test(m)) return t('labels.nameAlreadyTakenAnother');
  if (/may hold \d+ NPCs/.test(m)) return t('labels.haveReachedMaximumNumber');
  if (/letters, spaces, hyphens/.test(m)) return t('labels.firstLastNamesMay');
  if (/unknown or expired code/.test(m)) return t('labels.npcFileHasExpired');
  if (/still used by/.test(m)) return t('labels.cannotDeleteStillUse', { v1: m.replace(/.*still used by: /, '') });
  if (/no dialogue '([^']+)'/.test(m)) return t('labels.dialogueDoesNotExist', { v1: m.match(/no dialogue '([^']+)'/)![1] });
  if (/its id is/.test(m)) return t('labels.dialogueNameDoesNot');
  // Else, by what kind of refusal it is.
  if (e instanceof ApiError) {
    switch (true) {
      case e.status === 0:
        return t('errors.noAnswer');
      // Without a body: the client's own door (its token, this machine only).
      case e.status === 401 && !e.code:
        return t('errors.token');
      case e.status === 403 && !e.code:
        return t('errors.otherAddress');
      case e.status === 401 || e.status === 403:
        return t('errors.gameRefused');
      case e.status === 404:
        return t('errors.notFound');
      case e.status === 409:
        return t('errors.conflict', { m });
      case e.status === 400:
        return t('errors.invalid', { m });
      case e.status === 502 || e.status === 503 || e.status === 504:
        return t('errors.gameUnreachable');
      case e.status >= 500:
        return t('errors.client', { m });
    }
  }
  if (/Failed to fetch|NetworkError/.test(m)) return t('errors.noAnswer');
  return t('common.error', { m });
}

/** The office a notable holds: « Greffier · M0001 ». */
export const postLabel = (p: { title: string; at: string }): string => [p.title, p.at].filter(Boolean).join(' · ');
