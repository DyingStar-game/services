// Why a mind chose a goal, in words: what weighed on it and what came close.
import { goal, label } from './labels';
import { t } from './i18n';

type Reason = { input: string; value: number; counts: number };
export type Why = { goal: string; score: number; reasons: Reason[]; urge: number; rival: [string, number] | null };

/** The `why` the client logs with a goal change (JSON text), or null. */
export function parseWhy(raw: unknown): Why | null {
  if (typeof raw !== 'string' || !raw) return null;
  try {
    const w = JSON.parse(raw) as Why;
    return w && typeof w.goal === 'string' && Array.isArray(w.reasons) ? w : null;
  } catch {
    return null;
  }
}

/** An input as a person says it: `need.stock` → « besoin : stock ». */
export function inputName(input: string): string {
  if (input.startsWith('need.')) return t('mind.inputNeed', { n: label('need', input.slice(5)) });
  if (input.startsWith('trait.')) return t('mind.inputTrait', { n: label('trait', input.slice(6)) });
  if (input === 'nearby.npc') return t('mind.anotherNpcNear');
  if (input === 'nearby.player') return t('mind.playerNear');
  if (input === 'alarm.on') return t('mind.alarmOn');
  if (input === 'alarm.warning') return t('mind.alarmWarning');
  if (input === 'alarm.during') return t('mind.alarmDuring');
  return label('input', input.split('.')[0]);
}

const weight = (y: number) => (y < 0.15 ? t('why.notAtAll') : y < 0.45 ? t('why.little') : y < 0.8 ? t('why.quite') : t('why.much'));

/** One sentence per fact: the choice, each reason, the runner-up. */
export function whySentences(w: Why): string[] {
  const out = [t('why.chose', { goal: goal(w.goal) ?? w.goal, score: Math.round(w.score * 100) })];
  for (const r of w.reasons) out.push(t('why.reason', { input: inputName(r.input), value: Math.round(r.value * 10) / 10, counts: weight(r.counts) }));
  if (w.urge > 0) out.push(t('why.urge'));
  if (w.rival) out.push(t('why.rival', { goal: goal(w.rival[0]) ?? w.rival[0], score: Math.round(w.rival[1] * 100) }));
  return out;
}

/** Why the model's turn was dropped, from the client's `kind`, in words. */
export function fallbackReason(kind: unknown): string | null {
  switch (kind) {
    case 'timeout':
      return t('why.fallbackTimeout');
    case 'backend':
      return t('why.fallbackBackend');
    case 'rejected':
      return t('why.fallbackRejected');
    case 'disabled':
      return t('why.fallbackDisabled');
    default:
      return typeof kind === 'string' ? t('why.fallbackOther') : null;
  }
}
