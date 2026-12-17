import { useState } from 'react';
import { api } from '../api';
import { explain } from '../labels';
import { getLang, t } from '../i18n';

/**
 * A persona proposed by the language model from a few words (its character, its trade, its
 * manner): put in the field to read and correct, and taken back with one click. Nothing is
 * kept until the character is saved.
 */
export function SuggestPersona({ name, current, onPick }: { name: string; current: string; onPick: (persona: string) => void }) {
  const [hint, setHint] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /** What the field held before the proposal. */
  const [before, setBefore] = useState<string | null>(null);

  const propose = async () => {
    setBusy(true);
    setError(null);
    try {
      const r = await api.suggestPersona({ name, hint: hint.trim(), current: current.trim(), lang: getLang() });
      setBefore(current);
      onPick(r.persona);
    } catch (e) {
      setError(explain(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="suggest-persona">
      <div className="row">
        <input
          value={hint}
          maxLength={300}
          aria-label={t('persona.hint')}
          placeholder={t('persona.hintPlaceholder')}
          onChange={(e) => setHint(e.target.value)}
        />
        <button type="button" disabled={busy || (!hint.trim() && !current.trim())} onClick={() => void propose()}>
          {busy ? t('persona.writing') : current.trim() ? t('persona.improve') : t('persona.propose')}
        </button>
        {before !== null && (
          <button
            type="button"
            className="small"
            onClick={() => {
              onPick(before);
              setBefore(null);
            }}
          >
            {t('persona.undo')}
          </button>
        )}
      </div>
      {error && (
        <p className="notice bad" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
