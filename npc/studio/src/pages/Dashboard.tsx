import { useEffect, useState } from 'react';
import { api, type Dashboard as Data } from '../api';
import { t } from '../i18n';
import { href } from '../router';

/**
 * How it is going, at a glance, above its NPCs: how many are in game, off, blocked by the
 * game; the game and the model (its answers, its fallbacks, its speed); and the NPCs worth
 * a look. Read every few seconds.
 */
export function Dashboard() {
  const [d, setD] = useState<Data | null>(null);
  useEffect(() => {
    let stop = false;
    const read = () => api.dashboard().then((r) => !stop && setD(r), () => {});
    void read();
    const every = setInterval(read, 5000);
    return () => {
      stop = true;
      clearInterval(every);
    };
  }, []);
  if (!d) return null;
  const s = d.model.stats;
  const seconds = (ms: number | null | undefined) => (ms == null ? '—' : `${(ms / 1000).toFixed(1)} s`);
  return (
    <section className="dashboard" aria-label={t('dash.title')}>
      <div className="tiles">
        <div className="tile">
          <strong>
            {d.npcs.playing}
            <span className="muted"> / {d.npcs.held}</span>
          </strong>
          <span className="muted small">{t('dash.inGame')}</span>
        </div>
        <div className="tile">
          <strong>{d.npcs.off}</strong>
          <span className="muted small">{t('dash.off')}</span>
        </div>
        <div className={`tile ${d.npcs.blocked ? 'warn' : ''}`}>
          <strong>{d.npcs.blocked}</strong>
          <span className="muted small">{t('dash.blocked')}</span>
        </div>
        <div className={`tile ${d.gateway.reachable ? 'ok' : 'ko'}`}>
          <strong>{d.gateway.reachable ? t('dash.connected') : t('dash.unreachable')}</strong>
          <span className="muted small">{t('dash.game')}</span>
        </div>
        <div className={`tile ${!d.model.on ? 'warn' : s && s.fallbackRate > 0.2 ? 'warn' : ''}`}>
          {!d.model.on ? (
            <>
              <strong>{t('dash.modelOff')}</strong>
              <a className="small" href="#/settings">
                {t('dash.turnOn')}
              </a>
            </>
          ) : (
            <>
              <strong>{d.model.model || '—'}</strong>
              <span className="muted small">
                {s && s.turns > 0
                  ? t('dash.modelStats', { turns: s.turns, fallbacks: Math.round(s.fallbackRate * 100), latency: seconds(s.latencyMs.p50) })
                  : t('dash.modelIdle')}
              </span>
            </>
          )}
        </div>
      </div>
      {d.model.costly.length > 0 && (
        <div className="attention">
          <h2>{t('dash.costly')}</h2>
          <ul>
            {d.model.costly.map((c) => (
              <li key={c.id}>
                <a href={href({ page: 'npc', id: c.id })}>{c.name}</a>{' '}
                <span className="muted small">
                  {t('dash.costlyLine', { turns: c.turns, tokens: c.tokensIn + c.tokensOut, fallbacks: c.fallbacks, latency: seconds(c.latencyMs) })}
                </span>
              </li>
            ))}
          </ul>
        </div>
      )}
      {d.attention.length > 0 && (
        <div className="attention">
          <h2>{t('dash.attention', { minutes: d.windowMinutes })}</h2>
          <ul>
            {d.attention.map((a) => (
              <li key={a.id}>
                <a href={href({ page: 'npc', id: a.id })}>{a.name}</a>{' '}
                <span className={a.errors ? 'tag warn' : 'tag'}>
                  {a.errors ? t('dash.errors', { n: a.errors }) : t('dash.warnings', { n: a.warnings })}
                </span>{' '}
                <span className="muted small">{a.last.message}</span>
              </li>
            ))}
          </ul>
        </div>
      )}
    </section>
  );
}
