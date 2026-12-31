// Save a behaviour without erasing a colleague's work: when another version came in since the one on the screen,
// the author is told whose it is and chooses.
import { api } from '../api';
import { getLang, t } from '../i18n';
import type { Kind } from '../router';
import type { Dialogs } from './dialogs';

/** `base`: the version on the screen (`null`: none was kept yet). `null`: the author kept the other one, nothing is saved. */
export async function saveOver(
  dialogs: Dialogs,
  kind: Kind,
  name: string,
  body: { form: unknown; note?: string },
  base: number | null,
): Promise<{ version: number } | null> {
  try {
    return await api.save(kind, name, { ...body, base: base ?? 0 });
  } catch (e) {
    if (!(e instanceof Error) || !/changed meanwhile/.test(e.message)) throw e;
  }
  const last = (await api.history(kind, name)).items[0];
  const at = last ? new Date(last.at).toLocaleString(getLang() === 'fr' ? 'fr-FR' : 'en-GB') : '';
  const mine = await dialogs.confirm({
    title: t('conflict.title', { name }),
    body: last?.deleted
      ? t('conflict.deleted', { at })
      : last?.author
        ? t('conflict.bodyBy', { author: last.author, at, version: last.version })
        : t('conflict.body', { at, version: last?.version ?? 0 }),
    confirm: t('conflict.saveMine'),
    danger: true,
  });
  if (!mine) return null;
  // Over the version just told of: a third one coming in now asks again.
  return saveOver(dialogs, kind, name, body, last && !last.deleted ? last.version : 0);
}
