// The test bench: a situation, and what the mind makes of it.
import { useEffect, useRef, useState } from 'react';
import { api, type Bench } from '../api';
import { t } from '../i18n';
import { explain, goal as goalLabel, label } from '../labels';
import { Slider } from './fields';
import { type MindForm } from './model';
import { Scenarios } from './Scenarios';

// ─── The bench ───────────────────────────────────────────────────────────────

/** `name`: the mind's, when it is kept under one: its situations can then be kept and replayed. */
export function BenchPanel({ m, broken, name }: { m: MindForm; broken: boolean; name?: string }) {
  const [set, setSet] = useState<Record<string, number>>({});
  const [bench, setBench] = useState<Bench | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const [event, setEvent] = useState<{ kind: '' | 'player' | 'npc' | 'hears'; text: string }>({ kind: '', text: 'bonjour' });
  const timer = useRef<number | undefined>(undefined);

  useEffect(() => {
    if (broken) return;
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(async () => {
      try {
        const ev =
          event.kind === 'hears' ? { hears: event.text } : event.kind === 'player' || event.kind === 'npc' ? { meets: event.kind } : undefined;
        setBench(await api.tryMind(m, set, ev));
        setError(null);
      } catch (e) {
        setError(explain(e));
      }
    }, 250);
    return () => window.clearTimeout(timer.current);
  }, [m, set, broken, event]);

  const value = (k: string, fallback: number) => set[k] ?? bench?.inputs[k] ?? fallback;
  const put = (k: string, v: number) => setSet({ ...set, [k]: v });
  const best = bench?.goals[0]?.score ?? 0;

  return (
    <div className="form">
      <h2>{t('mind.testBench')}</h2>
      <p className="muted small">{t('mind.setUpSituationNpc')}</p>
      {Object.keys(m.needs ?? {}).map((n) => (
        <Slider key={n} label={label('need', n)} value={value(`need.${n}`, 0)} min={0} max={100} onChange={(v) => put(`need.${n}`, v)} />
      ))}
      {Object.keys(m.traits ?? {}).map((n) => (
        <Slider key={n} label={label('trait', n)} value={value(`trait.${n}`, 0.5)} min={0} max={1} step={0.05} onChange={(v) => put(`trait.${n}`, v)} />
      ))}
      <label className="check">
        <input type="checkbox" checked={value('nearby.npc', 0) > 0} onChange={(e) => put('nearby.npc', e.target.checked ? 1 : 0)} /> {t('mind.npcNearHim')}
      </label>
      <label className="check">
        <input type="checkbox" checked={value('nearby.player', 0) > 0} onChange={(e) => put('nearby.player', e.target.checked ? 1 : 0)} /> {t('mind.playerNearHim')}
      </label>
      <label className="check">
        <input type="checkbox" checked={value('invited', 0) > 0} onChange={(e) => put('invited', e.target.checked ? 1 : 0)} /> {t('mind.npcComesTalk')}
      </label>
      <Slider label={t('mind.hour')} value={value('hour', 12)} min={0} max={25} step={0.5} onChange={(v) => put('hour', v)} />
      {Object.keys(m.rules ?? {}).length > 0 && (
        <label>
          {t('mind.whatHappens')}
          <select value={event.kind} onChange={(e) => setEvent({ ...event, kind: e.target.value as typeof event.kind })}>
            <option value="">{t('mind.nothingSpecial')}</option>
            <option value="player">{t('mind.playerArrives')}</option>
            <option value="npc">{t('mind.anotherNpcArrives')}</option>
            <option value="hears">{t('mind.playerSays')}</option>
          </select>
          {event.kind === 'hears' && <input value={event.text} onChange={(e) => setEvent({ ...event, text: e.target.value })} />}
        </label>
      )}
      {Object.keys(set).length > 0 && (
        <button className="small" onClick={() => setSet({})}>
          {t('mind.resetSituation')}
        </button>
      )}
      {name && (
        <Scenarios
          mind={name}
          m={m}
          current={{ set, event: event.kind === 'hears' ? { hears: event.text } : event.kind === 'player' || event.kind === 'npc' ? { meets: event.kind } : undefined }}
          onLoad={(s) => {
            setSet(s.set);
            setEvent(s.event?.hears !== undefined ? { kind: 'hears', text: s.event.hears } : s.event?.meets ? { kind: s.event.meets, text: 'bonjour' } : { kind: '', text: 'bonjour' });
          }}
        />
      )}
      {broken && <div className="issue">{t('mind.fixMindErrorsTry')}</div>}
      {error && <div className="issue">{error}</div>}
      {bench && !broken && (
        <>
          {bench.rules.length > 0 && (
            <div className="fired">
              {bench.rules.map((r) => (
                <div key={r.rule}>
                  {t('mind.benchRule', { rule: r.about || r.rule, effects: r.effects.join(', ') })}
                </div>
              ))}
            </div>
          )}
          <h2>{bench.winner ? t('mind.chooses', { v1: goalLabel(bench.winner) }) : t('mind.wantsNothing')}</h2>
          <div className="scores">
            {bench.goals.map((g) => (
              <div key={g.goal} className={`score ${g.goal === bench.winner ? 'win' : ''}`}>
                <button
                  type="button"
                  className="score-head"
                  aria-expanded={open === g.goal}
                  onClick={() => setOpen(open === g.goal ? null : g.goal)}
                >
                  <span>{g.about || label('goal', g.goal)}</span>
                  <span>{g.score.toFixed(2)}</span>
                </button>
                <div className="meter" aria-hidden="true">
                  <div style={{ width: `${best > 0 ? (g.score / best) * 100 : 0}%` }} />
                </div>
                {open === g.goal && (
                  <div className="why small">
                    {g.considered.length === 0 && <div>{t('mind.nothingDrivesWorthImportance', { weight: g.weight })}</div>}
                    {g.considered.map((c) => (
                      <div key={c.input}>
                        {c.input} = {Number.isInteger(c.value) ? c.value : c.value.toFixed(2)} → {c.score.toFixed(2)}
                      </div>
                    ))}
                    {g.weight !== 1 && <div>{t('mind.timesImportance')} {g.weight}</div>}
                    {g.urgent && <div>{t('mind.urgent')}</div>}
                  </div>
                )}
              </div>
            ))}
          </div>
          {bench.winner && (
            <>
              <h2>{t('mind.plan')}</h2>
              {bench.plan ? (
                <ol className="plan">
                  {bench.plan.map((s, i) => (
                    <li key={i}>{s.text}</li>
                  ))}
                </ol>
              ) : (
                <div className="issue">{t('mind.noWayDoingWorks')}</div>
              )}
            </>
          )}
        </>
      )}
    </div>
  );
}
