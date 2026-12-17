// The dialogues of a mind, and its advanced settings.
import { useState } from 'react';
import { type MindCatalog } from '../api';
import { t } from '../i18n';
import { type MindForm } from './model';

// ─── Dialogues and the rest ──────────────────────────────────────────────────

export function Dialogues({ m, onChange, catalog }: { m: MindForm; onChange: (m: MindForm) => void; catalog: MindCatalog | null }) {
  const has = new Set(m.dialogues ?? []);
  return (
    <div className="form">
      <p className="muted">{t('mind.dialoguesNpcsMindCan')}</p>
      {(catalog?.dialogues ?? []).map((d) => (
        <label key={d} className="check">
          <input
            type="checkbox"
            checked={has.has(d)}
            onChange={(e) => onChange({ ...m, dialogues: e.target.checked ? [...has, d] : [...has].filter((x) => x !== d) })}
          />{' '}
          {d}
        </label>
      ))}
      {catalog && catalog.dialogues.length === 0 && <p className="muted">{t('mind.noDialogueYet')}</p>}
    </div>
  );
}

export function Advanced({ m, onChange }: { m: MindForm; onChange: (m: MindForm) => void }) {
  const [text, setText] = useState(JSON.stringify(m.operators ?? {}, null, 2));
  const [bad, setBad] = useState(false);
  return (
    <div className="form">
      <p className="muted">
        {t('mind.operationsStepsPlannerCan')}
      </p>
      <textarea
        rows={16}
        className={bad ? 'bad' : ''}
        value={text}
        onChange={(e) => {
          setText(e.target.value);
          try {
            onChange({ ...m, operators: JSON.parse(e.target.value) });
            setBad(false);
          } catch {
            setBad(true);
          }
        }}
      />
      {bad && <div className="issue">{t('mind.textNotValidJson')}</div>}
    </div>
  );
}
