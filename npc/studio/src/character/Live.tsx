import { useEffect, useState } from 'react';
import { api, type Npc } from '../api';
import { goal, status as statusLabel } from '../labels';
import { t } from '../i18n';
import { href } from '../router';
import { Logs } from '../pages/NpcPage';

/**
 * What its NPC does now, while the character is being worked on: its state (what it does,
 * what it wants) and its journal as it goes. The page of the NPC itself (tasks, moderation)
 * is one click away.
 */
export function Live({ name }: { name: string }) {
  const [npc, setNpc] = useState<Npc | null | undefined>(undefined);
  useEffect(() => {
    let stop = false;
    const read = () =>
      api.npcs().then(
        (r) => !stop && setNpc(r.items.find((n) => n.definition === name) ?? null),
        () => !stop && setNpc(null),
      );
    void read();
    const every = setInterval(read, 3000);
    return () => {
      stop = true;
      clearInterval(every);
    };
  }, [name]);

  if (npc === undefined) return <p className="muted">{t('common.loading')}</p>;
  if (npc === null) return <p className="muted">{t('character.noNpcYet')}</p>;
  return (
    <section className="panel wide live" aria-labelledby="live-title">
      <h2 id="live-title">
        {t('live.title', { name: npc.name })}{' '}
        <a className="small" href={href({ page: 'npc', id: npc.id })}>
          {t('live.itsPage')}
        </a>
      </h2>
      <dl className="facts">
        <dt>{t('npc.now')}</dt>
        <dd>{npc.playing ? statusLabel(npc.status) : npc.paused ? t('hub.pausedNow') : t('hub.outGame')}</dd>
        <dt>{t('npc.wants')}</dt>
        <dd>{goal(npc.goal) ?? '—'}</dd>
        <dt>{t('npc.doing')}</dt>
        <dd>{npc.doing ?? '—'}</dd>
      </dl>
      {npc.playing ? <Logs id={npc.id} /> : <p className="muted">{t('live.notPlaying')}</p>}
    </section>
  );
}
