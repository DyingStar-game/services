// A behaviour's versions, newest first: compare one with the version in use (what it would
// change back), restore it (asked first), export the text.
import { useEffect, useState } from 'react';
import { api, download, type Version } from '../api';
import { explain } from '../labels';
import { getLang, t } from '../i18n';
import { around, diffLines, type DiffLine } from '../lib/diff';
import type { Kind } from '../router';
import { useDialogs } from './dialogs';

export function History(props: {
  kind: Kind;
  name: string;
  /** The version in use (`null`: the template, or nothing saved). */
  current: number | null;
  /** Its text has unsaved changes: restoring drops them. */
  dirty: boolean;
  /** A version came back as `version`. */
  onRestored: (version: number) => void;
}) {
  const { kind, name, current } = props;
  const [items, setItems] = useState<Version[] | null>(null);
  const [comparing, setComparing] = useState<{ version: number; against: number | null; lines: (DiffLine | null)[] } | null>(null);
  /** What the versions are compared with: the one in use, or another version. */
  const [against, setAgainst] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const dialogs = useDialogs();

  useEffect(() => {
    api.history(kind, name).then(
      (r) => setItems(r.items),
      (e) => (setItems([]), setError(explain(e))),
    );
  }, [kind, name, current]);

  const compare = async (version: number, base: number | null = against) => {
    try {
      const [old, now] = await Promise.all([api.get(kind, name, version), api.get(kind, name, base ?? undefined)]);
      setComparing({ version, against: base, lines: around(diffLines(now.yaml, old.yaml)) });
      setError(null);
    } catch (e) {
      setError(explain(e));
    }
  };

  const restore = async (version: number) => {
    const ok = await dialogs.confirm({
      title: t('history.restoreTitle', { version }),
      body: props.dirty ? t('history.restoreDropsChanges') : t('history.restoreBody'),
      confirm: t('history.restore'),
    });
    if (!ok) return;
    try {
      const r = await api.restore(kind, name, version);
      setComparing(null);
      props.onRestored(r.version);
    } catch (e) {
      setError(explain(e));
    }
  };

  const when = (at: string) => new Date(at).toLocaleString(getLang() === 'fr' ? 'fr-FR' : 'en-GB');

  return (
    <section className="history" aria-labelledby="history-title">
      <h2 id="history-title">{t('history.title')}</h2>
      {error && (
        <p className="notice bad" role="alert">
          {error}
        </p>
      )}
      {items?.length === 0 && <p className="muted">{t('history.none')}</p>}
      {(items?.filter((v) => !v.deleted).length ?? 0) > 1 && (
        <label className="inline against">
          {t('history.compareWith')}
          <select
            value={against ?? ''}
            onChange={(e) => {
              const base = e.target.value ? Number(e.target.value) : null;
              setAgainst(base);
              if (comparing) void compare(comparing.version, base);
            }}
          >
            <option value="">{t('history.theOneInUse')}</option>
            {items
              ?.filter((v) => !v.deleted)
              .map((v) => (
                <option key={v.version} value={v.version}>
                  {t('history.version', { version: v.version })}
                </option>
              ))}
          </select>
        </label>
      )}
      <ol className="versions">
        {items?.map((v) => (
          <li key={v.version} className="version">
            <div>
              <strong>{t('history.version', { version: v.version })}</strong>{' '}
              <time className="muted small" dateTime={v.at}>
                {when(v.at)}
                {v.author && ` · ${t('history.by', { author: v.author })}`}
              </time>
              {v.note && <div className="small">{v.note}</div>}
              {v.deleted && <div className="small warn">{t('history.deleted')}</div>}
            </div>
            {v.version === current && against === null ? (
              <span className="tag mine">{t('history.inUse')}</span>
            ) : (
              !v.deleted && v.version !== against && (
                <span className="actions">
                  <button type="button" aria-pressed={comparing?.version === v.version} onClick={() => void compare(v.version)}>
                    {t('history.compare')}
                  </button>
                  <button type="button" onClick={() => void restore(v.version)}>
                    {t('history.restore')}
                  </button>
                </span>
              )
            )}
          </li>
        ))}
      </ol>
      {comparing && (
        <figure className="diff">
          <figcaption>
            {comparing.against === null
              ? t('history.comparing', { version: comparing.version })
              : t('history.comparingTwo', { a: comparing.version, b: comparing.against })}{' '}
            <button type="button" className="link" onClick={() => setComparing(null)}>
              {t('history.closeCompare')}
            </button>
          </figcaption>
          {comparing.lines.length === 0 ? (
            <p className="muted">{t('history.same')}</p>
          ) : (
            <pre>
              {comparing.lines.map((l, k) =>
                l === null ? (
                  <div key={k} className="gap" aria-hidden="true">
                    ⋯
                  </div>
                ) : (
                  <div key={k} className={l.kind}>
                    <span className="sr-only">{l.kind === 'added' ? t('history.srAdded') : l.kind === 'removed' ? t('history.srRemoved') : ''}</span>
                    <span aria-hidden="true">{l.kind === 'added' ? '+ ' : l.kind === 'removed' ? '− ' : '  '}</span>
                    {l.text}
                  </div>
                ),
              )}
            </pre>
          )}
        </figure>
      )}
      <button
        type="button"
        onClick={async () => {
          try {
            download(`${name}.yaml`, await api.exportYaml(kind, name), 'application/yaml');
          } catch (e) {
            setError(explain(e));
          }
        }}
      >
        {t('history.export')}
      </button>
    </section>
  );
}
