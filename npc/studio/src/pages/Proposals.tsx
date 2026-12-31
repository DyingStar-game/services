// What the narrators propose (`#/proposals`): a lead reads what each changes, publishes it or says what to change; a
// narrator follows their own.
import { useCallback, useEffect, useMemo, useState } from 'react';
import { api, type Proposal } from '../api';
import { Talk } from '../character/Talk';
import type { DefinitionForm } from '../definition/model';
import { getLang, t, tx, type Key } from '../i18n';
import { explain } from '../labels';
import { around, diffLines } from '../lib/diff';
import { useRights } from '../rights';
import { href, type Route } from '../router';
import { Diff } from '../ui/Diff';
import { useDialogs } from '../ui/dialogs';
import { Notice, type Message } from '../ui/Notice';
import { triedAs, type PortraitForm } from './Portraits';

const KINDS: Record<Proposal['kind'], Key> = {
  definition: tx('proposals.character'),
  dialogue: tx('proposals.dialogue'),
  mind: tx('proposals.mind'),
  template: tx('proposals.template'),
  portrait: tx('proposals.portrait'),
};
const key = (p: Proposal) => `${p.kind}/${p.name}/${p.author}`;

/** Where it is written, when it has a page of its own. */
const page = (p: Proposal): Route | null =>
  p.kind === 'definition'
    ? { page: 'characters', name: p.name }
    : p.kind === 'portrait'
      ? { page: 'portraits', name: p.name }
      : p.kind === 'template'
        ? { page: 'templates', name: p.name }
        : null;

/** Whom to talk to, to hear what is proposed; none for a behaviour or a template, which say nothing alone. */
function tried(p: Proposal): DefinitionForm | null {
  if (!p.form) return null;
  if (p.kind === 'definition') return p.form as DefinitionForm;
  if (p.kind === 'portrait') return triedAs(p.form as PortraitForm);
  if (p.kind === 'dialogue') return { format_version: 1, name: p.name, action_profile: ['take_a_walk'], dialogues: [p.name] };
  return null;
}

export default function Proposals() {
  const [items, setItems] = useState<Proposal[] | null>(null);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [message, setMessage] = useState<Message>(null);
  const [busy, setBusy] = useState(false);
  /** The one being tried. */
  const [trying, setTrying] = useState<string | null>(null);
  const { publishes, name } = useRights();
  const dialogs = useDialogs();

  const load = useCallback(async () => {
    try {
      setItems((await api.proposals()).items);
      setPicked(new Set());
    } catch (e) {
      setItems([]);
      setMessage({ text: explain(e), bad: true });
    }
  }, []);
  useEffect(() => void load(), [load]);

  const byAuthor = useMemo(() => {
    const out = new Map<string, Proposal[]>();
    for (const p of items ?? []) out.set(p.author, [...(out.get(p.author) ?? []), p]);
    return [...out];
  }, [items]);

  const publish = async () => {
    const chosen = (items ?? []).filter((p) => picked.has(key(p)));
    const old = chosen.filter((p) => p.outdated);
    const over = old.length > 0;
    if (over && !(await dialogs.confirm({ title: t('proposals.overTitle'), body: t('proposals.overBody', { names: old.map((p) => p.name).join(', ') }), confirm: t('proposals.publish'), danger: true }))) return;
    setBusy(true);
    try {
      const r = await api.publish(chosen.map(({ kind, name, author }) => ({ kind, name, author })), over);
      await load();
      const why = r.refused.map((x) => `${x.name} : ${explain(new Error(x.why))}`).join(' — ');
      setMessage(r.refused.length ? { text: t('proposals.publishedBut', { n: r.published.length, why }), bad: true } : { text: t('proposals.published', { n: r.published.length }) });
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
    setBusy(false);
  };
  const act = async (f: () => Promise<unknown>, done: string) => {
    try {
      await f();
      await load();
      setMessage({ text: done });
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };
  const sendBack = async (p: Proposal) => {
    const comment = await dialogs.prompt({
      title: t('proposals.returnTitle', { name: p.name }),
      label: t('proposals.whatToChange'),
      value: p.comment ?? '',
      confirm: t('proposals.return'),
      validate: (v) => (v.trim() ? null : t('proposals.whatToChange')),
    });
    if (comment) await act(() => api.returnProposal({ kind: p.kind, name: p.name, author: p.author, comment }), t('proposals.returned', { author: p.author }));
  };
  const withdraw = async (p: Proposal) => {
    const ok = await dialogs.confirm({ title: t('proposals.withdrawTitle', { name: p.name }), body: t('proposals.withdrawBody'), confirm: t('proposals.withdraw'), danger: true });
    if (ok) await act(() => api.withdrawProposal({ kind: p.kind, name: p.name, author: p.author }), t('proposals.withdrawn'));
  };
  const toggle = (all: Proposal[], on: boolean) =>
    setPicked((x) => {
      const next = new Set(x);
      for (const p of all) if (on) next.add(key(p));
      else next.delete(key(p));
      return next;
    });

  return (
    <section aria-labelledby="proposals-title">
      <header className="bar">
        <h1 id="proposals-title">{t('proposals.title')}</h1>
        <div className="grow" />
        {publishes && (
          <button type="button" className="primary" disabled={busy || picked.size === 0} onClick={() => void publish()}>
            {t('proposals.publishN', { n: picked.size })}
          </button>
        )}
      </header>
      <Notice message={message} onClose={() => setMessage(null)} />
      <p className="muted">{publishes ? t('proposals.introLead') : t('proposals.introNarrator')}</p>
      {items === null && <p className="muted">{t('common.loading')}</p>}
      {items?.length === 0 && <p className="muted">{t('proposals.none')}</p>}
      {byAuthor.map(([author, all]) => (
        <section key={author} className="card-edit proposals" aria-label={author || t('proposals.title')}>
          {publishes && (
            <label className="check">
              <input type="checkbox" checked={all.every((p) => picked.has(key(p)))} onChange={(e) => toggle(all, e.target.checked)} /> <strong>{author}</strong>
            </label>
          )}
          {all.map((p) => {
            const at = page(p);
            const label = `${t(KINDS[p.kind])} · ${p.name}`;
            const who = tried(p);
            return (
              <article key={key(p)} className="proposal" aria-label={label}>
                <div className="row-buttons">
                  {publishes && <input type="checkbox" aria-label={label} checked={picked.has(key(p))} onChange={(e) => toggle([p], e.target.checked)} />}
                  {at && (!publishes || p.inUse !== null) ? <a href={href(at)}>{label}</a> : <span>{label}</span>}
                  {p.inUse === null && <span className="tag mine">{t('proposals.new')}</span>}
                  {p.outdated && <span className="tag warn">{t('proposals.outdated')}</span>}
                  <time className="muted small" dateTime={p.at}>
                    {new Date(p.at).toLocaleString(getLang() === 'fr' ? 'fr-FR' : 'en-GB')}
                  </time>
                  <div className="grow" />
                  {who && (
                    <button type="button" className="small" aria-expanded={trying === key(p)} onClick={() => setTrying((x) => (x === key(p) ? null : key(p)))}>
                      {trying === key(p) ? t('proposals.stopTrying') : t('proposals.try')}
                    </button>
                  )}
                  {publishes && p.author !== name && (
                    <button type="button" className="small" onClick={() => void sendBack(p)}>
                      {t('proposals.return')}
                    </button>
                  )}
                  <button type="button" className="danger small" onClick={() => void withdraw(p)}>
                    {t('proposals.withdraw')}
                  </button>
                </div>
                {p.note && <p className="small">{p.note}</p>}
                {p.comment && <p className="warn small">{t('proposals.toChange', { comment: p.comment })}</p>}
                {who && trying === key(p) && <Talk d={who} proposalsOf={p.author} />}
                <details>
                  <summary>{t('proposals.whatChanges')}</summary>
                  <figure className="diff">
                    <Diff lines={around(diffLines(p.inUse ?? '', p.yaml))} />
                  </figure>
                </details>
              </article>
            );
          })}
        </section>
      ))}
    </section>
  );
}
