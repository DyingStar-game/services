// Before a mind is saved: the kept situations (the bench's), replayed on the mind as it was
// saved and as it is now, so a change that moves what an NPC chooses is seen before it is kept.
import { createElement, type ReactNode } from 'react';
import { api } from '../api';
import { t } from '../i18n';
import { goal as goalLabel } from '../labels';
import { loadScenarios } from '../mind/Scenarios';

export type Moved = { name: string; before: string | null; now: string | null };

/** The kept situations of `mind` that choose another goal with `next` than with what is saved. */
export async function movedSituations(mind: string | undefined, next: unknown): Promise<Moved[]> {
  if (!mind) return [];
  const scenarios = loadScenarios(mind);
  if (scenarios.length === 0) return [];
  try {
    const saved = (await api.get<unknown>('minds', mind)).form;
    if (!saved) return [];
    const pick = async (form: unknown, s: (typeof scenarios)[number]) => (await api.tryMind(form, s.situation.set, s.situation.event)).winner ?? null;
    const rows = await Promise.all(
      scenarios.map(async (s) => ({ name: s.name, before: await pick(saved, s), now: await pick(next, s) })),
    );
    return rows.filter((r) => r.before !== r.now);
  } catch {
    // A preview that cannot run never stops a save.
    return [];
  }
}

/** What the confirmation shows: the moved situations, one per line, in words. */
export function movedBody(moved: Moved[]): ReactNode {
  const say = (g: string | null) => (g ? (goalLabel(g) ?? g) : t('preview.none'));
  return createElement(
    'div',
    null,
    createElement('p', null, t('preview.body', { n: moved.length })),
    createElement(
      'ul',
      null,
      moved.map((m) => createElement('li', { key: m.name }, t('preview.line', { name: m.name, before: say(m.before), now: say(m.now) }))),
    ),
  );
}
