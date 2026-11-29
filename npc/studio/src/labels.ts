
// Plain words for what the client reports.
import { ApiError } from './api';
import { t, tx, type Key } from './i18n';

const STATUS: Record<string, Key> = {
  idle: tx('labels.idle'),
  at_home: tx('labels.home'),
  going_to_work: tx('labels.headingWork'),
  at_work: tx('labels.work'),
  going_home: tx('labels.headingHome'),
  going_to_meal: tx('labels.goingEat'),
  at_meal: tx('labels.eating'),
  walking: tx('labels.takingWalk'),
  talking: tx('labels.chatting'),
  driving: tx('labels.driving'),
  following: tx('labels.followingSomeone'),
};

const ROLE: Record<string, Key> = { storekeeper: tx('labels.storekeeper'), villager: tx('labels.villager') };

const GOAL: Record<string, Key> = {
  eat: tx('common.goEat'),
  sleep: tx('labels.sleep'),
  chat: tx('labels.chat'),
  wander: tx('common.wander'),
  answer: tx('labels.answerSomeone'),
  work: tx('labels.goalWork'),
  join: tx('labels.meetSomeone'),
  visit: tx('labels.goSeePlace'),
};

export const status = (s: string | null) => (s ? (STATUS[s] ? t(STATUS[s]) : s.replace(/_/g, ' ')) : t('labels.outGame'));
export const role = (r: string | undefined) => (r ? (ROLE[r] ? t(ROLE[r]) : r) : null);
export const goal = (g: string | null) => (g ? (GOAL[g] ? t(GOAL[g]) : g.replace(/_/g, ' ')) : null);

/** What an API error means for someone who does not read code. */
export function explain(e: unknown): string {
  const m = e instanceof Error ? e.message : String(e);
  // The client's own refusals, by what they say.
  if (/another character is already named '([^']+)'/.test(m)) return t('characters.nameTaken', { name: m.match(/named '([^']+)'/)![1] });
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
