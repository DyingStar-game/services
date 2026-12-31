// The lines that differ between two texts, removed and added, read aloud as such.
import { t } from '../i18n';
import type { DiffLine } from '../lib/diff';

export function Diff({ lines }: { lines: (DiffLine | null)[] }) {
  if (lines.length === 0) return <p className="muted">{t('history.same')}</p>;
  return (
    <pre>
      {lines.map((l, k) =>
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
  );
}
