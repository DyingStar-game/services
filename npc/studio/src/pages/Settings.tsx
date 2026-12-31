import { useEffect, useState } from 'react';
import { api, download, type LlmSettings, type LlmSettingsChange, type Status } from '../api';
import { explain } from '../labels';
import { t, tx, type Key } from '../i18n';
import { Notice, type Message } from '../ui/Notice';

/** Local servers most players run, one click away. */
const PRESETS: [string, string][] = [
  ['LM Studio', 'http://localhost:1234/v1'],
  ['Ollama', 'http://localhost:11434/v1'],
];

type ProviderRow = { name: string; baseUrl: string; apiKey: string; keySet: boolean; timeoutS: string };

/** The form as edited: empty fields keep the environment's. */
type Form = {
  enabled: boolean;
  baseUrl: string;
  apiKey: string;
  dropKey: boolean;
  model: string;
  timeoutS: string;
  concurrency: string;
  maxFree: string;
  providers: ProviderRow[];
  /** The size declared for each model. */
  tiers: { model: string; tier: Tier }[];
};

type Tier = 'small' | 'medium' | 'large';
const TIERS: [Tier, Key][] = [
  ['small', tx('settings.tier.small')],
  ['medium', tx('settings.tier.medium')],
  ['large', tx('settings.tier.large')],
];

function formOf(s: LlmSettings): Form {
  return {
    enabled: s.set.enabled ?? s.environment.enabled,
    baseUrl: s.set.baseUrl ?? '',
    apiKey: '',
    dropKey: false,
    model: s.set.model ?? '',
    timeoutS: s.set.timeoutMs ? String(s.set.timeoutMs / 1000) : '',
    concurrency: s.set.maxConcurrency ? String(s.set.maxConcurrency) : '',
    maxFree: s.set.maxFree != null ? String(s.set.maxFree) : '',
    tiers: Object.entries(s.set.modelTiers).map(([model, tier]) => ({ model, tier: tier as Tier })),
    providers: Object.entries(s.set.providers).map(([name, p]) => ({
      name,
      baseUrl: p.baseUrl,
      apiKey: '',
      keySet: p.apiKeySet,
      timeoutS: p.timeoutMs ? String(p.timeoutMs / 1000) : '',
    })),
  };
}

const num = (v: string, scale = 1) => (v.trim() ? Math.round(Number(v) * scale) : null);

function changeOf(f: Form): LlmSettingsChange {
  const providers: NonNullable<LlmSettingsChange['providers']> = {};
  for (const p of f.providers.filter((p) => p.name.trim())) {
    providers[p.name.trim()] = { baseUrl: p.baseUrl.trim(), timeoutMs: num(p.timeoutS, 1000), ...(p.apiKey ? { apiKey: p.apiKey } : {}) };
  }
  return {
    enabled: f.enabled,
    baseUrl: f.baseUrl.trim() || null,
    model: f.model.trim() || null,
    timeoutMs: num(f.timeoutS, 1000),
    maxConcurrency: num(f.concurrency),
    maxFree: num(f.maxFree),
    providers,
    modelTiers: Object.fromEntries(f.tiers.filter((r) => r.model.trim()).map((r) => [r.model.trim(), r.tier])),
    ...(f.dropKey ? { apiKey: '' } : f.apiKey ? { apiKey: f.apiKey } : {}),
  };
}

/**
 * The client's settings (`#/settings`): the language model its NPCs speak with — on or off,
 * the server (its address, its key), the model — over what the environment gives. Kept on
 * this computer; the keys are never shown again.
 */
export default function Settings() {
  return (
    <>
      <LanguageModel />
      <Connection />
    </>
  );
}

/** The game this client plays in: kept for its next starts, or not. */
function Connection() {
  const [status, setStatus] = useState<Status | null>(null);
  const [message, setMessage] = useState<Message>(null);
  useEffect(() => {
    api.status().then(setStatus, () => {});
  }, []);
  if (!status || status.setup) return null;
  const remember = async () => {
    try {
      await api.rememberConnection();
      setStatus({ ...status, remembered: true });
      setMessage({ text: t('settings.connectionKept') });
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };
  return (
    <section className="panel wide" aria-labelledby="connection-title">
      <h2 id="connection-title">{t('settings.connectionTitle')}</h2>
      <Notice message={message} onClose={() => setMessage(null)} />
      <p>
        {t('settings.connectionAddress')} <code>{status.gateway.urls.join(', ')}</code>
      </p>
      {status.remembered ? (
        <p className="muted small">{t('settings.connectionRemembered')}</p>
      ) : (
        <>
          <p className="muted small">{t('settings.connectionNotRemembered')}</p>
          <div className="row-buttons">
            <button type="button" className="primary" onClick={() => void remember()}>
              {t('settings.connectionRemember')}
            </button>
          </div>
        </>
      )}
    </section>
  );
}

function LanguageModel() {
  const [s, setS] = useState<LlmSettings | null>(null);
  const [f, setF] = useState<Form | null>(null);
  const [models, setModels] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<Message>(null);

  useEffect(() => {
    api.llmSettings().then(
      (r) => {
        setS(r);
        setF(formOf(r));
      },
      (e) => setMessage({ text: explain(e), bad: true }),
    );
  }, []);

  if (!s || !f) return <section className="muted">{message ? message.text : t('common.loading')}</section>;
  const set = (patch: Partial<Form>) => setF({ ...f, ...patch });
  const env = s.environment;
  const keyState = f.dropKey ? t('settings.keyDropped') : s.set.apiKeySet ? t('settings.keySet') : env.apiKeySet ? t('settings.keyFromEnvironment') : t('settings.keyNone');

  const test = async () => {
    setBusy(true);
    try {
      const r = await api.testLlm({ ...(f.baseUrl.trim() ? { baseUrl: f.baseUrl.trim() } : {}), ...(f.apiKey ? { apiKey: f.apiKey } : {}) });
      if (r.ok) {
        setModels(r.models ?? []);
        setMessage({ text: t('settings.testOk', { n: (r.models ?? []).length }) });
      } else setMessage({ text: t('settings.testFailed', { m: r.error ?? '' }), bad: true });
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    } finally {
      setBusy(false);
    }
  };

  const speed = async () => {
    setBusy(true);
    setMessage({ text: t('settings.speedRunning') });
    try {
      const r = await api.speedLlm();
      const a = { model: r.model, ms: r.latencyMs, perMinute: r.repliesPerMinute, tps: r.tokensPerSecond ?? '?' };
      setMessage({
        text:
          (r.verdict === 'fast' ? t('settings.speed.fast', a) : r.verdict === 'ok' ? t('settings.speed.ok', a) : t('settings.speed.slow', a)) +
          ' ' +
          t('settings.speedFree', { n: r.suggestedFree }),
        bad: r.verdict === 'slow',
      });
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    } finally {
      setBusy(false);
    }
  };

  const save = async () => {
    setBusy(true);
    try {
      const r = await api.setLlmSettings(changeOf(f));
      setS(r);
      setF(formOf(r));
      setMessage({ text: r.inForce.enabled ? t('settings.savedOn', { model: r.inForce.model || '—' }) : t('settings.savedOff') });
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    } finally {
      setBusy(false);
    }
  };

  return (
    <section aria-labelledby="settings-title">
      <header className="bar">
        <h1 id="settings-title">{t('settings.title')}</h1>
        <div className="grow" />
        <button type="button" className="primary" disabled={busy} onClick={() => void save()}>
          {t('common.save')}
        </button>
      </header>
      <Notice message={message} onClose={() => setMessage(null)} />
      <section className="panel wide" aria-labelledby="llm-title">
        <h2 id="llm-title">{t('settings.llmTitle')}</h2>
        <p className="muted small">{t('settings.llmIntro')}</p>
        <p role="status">{s.inForce.enabled ? t('settings.inForceOn', { model: s.inForce.model || '—' }) : t('settings.inForceOff')}</p>
        <label className="check">
          <input type="checkbox" checked={f.enabled} onChange={(e) => set({ enabled: e.target.checked })} /> {t('settings.enabled')}
        </label>
        <label>
          {t('settings.baseUrl')}
          <input value={f.baseUrl} placeholder={env.baseUrl} onChange={(e) => set({ baseUrl: e.target.value })} />
        </label>
        <div className="row-buttons">
          {PRESETS.map(([name, url]) => (
            <button key={name} type="button" className="small" onClick={() => set({ baseUrl: url })}>
              {name}
            </button>
          ))}
        </div>
        <label>
          {t('settings.apiKey')} <span className="tag">{keyState}</span>
          <input type="password" autoComplete="off" value={f.apiKey} placeholder={t('settings.apiKeyPlaceholder')} onChange={(e) => set({ apiKey: e.target.value, dropKey: false })} />
        </label>
        {s.set.apiKeySet && !f.dropKey && (
          <button type="button" className="small danger" onClick={() => set({ apiKey: '', dropKey: true })}>
            {t('settings.dropKey')}
          </button>
        )}
        <label>
          {t('settings.model')}
          <input value={f.model} list="llm-models" placeholder={env.model ?? ''} onChange={(e) => set({ model: e.target.value })} />
          <datalist id="llm-models">
            {models.map((m) => (
              <option key={m} value={m} />
            ))}
          </datalist>
        </label>
        <h3>{t('settings.tiers')}</h3>
        <p className="muted small">{t('settings.tiersHint')}</p>
        {f.tiers.map((r, i) => {
          const put = (patch: Partial<(typeof f.tiers)[number]>) => set({ tiers: f.tiers.map((x, j) => (j === i ? { ...x, ...patch } : x)) });
          return (
            <div key={i} className="row">
              <input aria-label={t('settings.tierModel')} list="llm-models" placeholder={t('settings.tierModel')} value={r.model} onChange={(e) => put({ model: e.target.value })} />
              <select aria-label={t('settings.tierSize')} value={r.tier} onChange={(e) => put({ tier: e.target.value as Tier })}>
                {TIERS.map(([k, name]) => (
                  <option key={k} value={k}>
                    {t(name)}
                  </option>
                ))}
              </select>
              <button type="button" className="small danger" onClick={() => set({ tiers: f.tiers.filter((_, j) => j !== i) })}>
                {t('common.remove')}
              </button>
            </div>
          );
        })}
        <button type="button" className="small" onClick={() => set({ tiers: [...f.tiers, { model: (f.model || env.model) ?? '', tier: 'small' }] })}>
          {t('settings.addTier')}
        </button>
        <div className="row-buttons">
          <button type="button" disabled={busy} onClick={() => void test()}>
            {t('settings.test')}
          </button>
          <button type="button" disabled={busy} onClick={() => void speed()}>
            {t('settings.measureSpeed')}
          </button>
        </div>
        <details>
          <summary>{t('common.advanced')}</summary>
          <label>
            {t('settings.timeout')}
            <input type="number" min={0.5} max={120} step={0.5} value={f.timeoutS} placeholder={String(env.timeoutMs / 1000)} onChange={(e) => set({ timeoutS: e.target.value })} />
          </label>
          <label>
            {t('settings.concurrency')}
            <input type="number" min={1} max={32} value={f.concurrency} placeholder={String(env.maxConcurrency)} onChange={(e) => set({ concurrency: e.target.value })} />
          </label>
          <label>
            {t('settings.maxFree')}
            <input type="number" min={0} max={128} value={f.maxFree} placeholder={String(env.maxFree)} onChange={(e) => set({ maxFree: e.target.value })} />
          </label>
          <p className="muted small">{t('settings.maxFreeHint')}</p>
          <h3>{t('settings.providers')}</h3>
          <p className="muted small">{t('settings.providersHint')}</p>
          {Object.keys(env.providers).length > 0 && (
            <p className="muted small">{t('settings.providersFromEnvironment', { names: Object.keys(env.providers).join(', ') })}</p>
          )}
          {f.providers.map((p, i) => {
            const put = (patch: Partial<ProviderRow>) => set({ providers: f.providers.map((x, j) => (j === i ? { ...x, ...patch } : x)) });
            return (
              <div key={i} className="row provider">
                <input aria-label={t('settings.providerName')} placeholder={t('settings.providerName')} value={p.name} onChange={(e) => put({ name: e.target.value })} />
                <input aria-label={t('settings.baseUrl')} placeholder="https://…/v1" value={p.baseUrl} onChange={(e) => put({ baseUrl: e.target.value })} />
                <input
                  aria-label={t('settings.apiKey')}
                  type="password"
                  autoComplete="off"
                  placeholder={p.keySet ? t('settings.keySet') : t('settings.apiKey')}
                  value={p.apiKey}
                  onChange={(e) => put({ apiKey: e.target.value })}
                />
                <button type="button" className="small danger" onClick={() => set({ providers: f.providers.filter((_, j) => j !== i) })}>
                  {t('common.remove')}
                </button>
              </div>
            );
          })}
          <button type="button" className="small" onClick={() => set({ providers: [...f.providers, { name: '', baseUrl: '', apiKey: '', keySet: false, timeoutS: '' }] })}>
            {t('settings.addProvider')}
          </button>
        </details>
      </section>
      <BackupPanel />
    </section>
  );
}

/** Put everything this client keeps in one file, and back. */
function BackupPanel() {
  const [message, setMessage] = useState<Message | null>(null);
  const take = async () => {
    try {
      download('npc-client-backup.json', JSON.stringify(await api.backup(), null, 2));
      setMessage({ text: t('backup.done'), bad: false });
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };
  const put = async (file: File | undefined) => {
    if (!file) return;
    try {
      const r = await api.restoreBackup(JSON.parse(await file.text()));
      setMessage({ text: t('backup.restored', { n: r.restored, skipped: r.skipped.length, npcs: r.npcsRemembered }), bad: r.skipped.length > 0 });
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };
  return (
    <section className="panel wide" aria-labelledby="backup-title">
      <h2 id="backup-title">{t('backup.title')}</h2>
      <p className="muted small">{t('backup.intro')}</p>
      <Notice message={message} onClose={() => setMessage(null)} />
      <div className="row">
        <button type="button" onClick={() => void take()}>
          {t('backup.take')}
        </button>
        <label className="file">
          {t('backup.restore')}
          <input type="file" accept="application/json,.json" onChange={(e) => void put(e.target.files?.[0])} />
        </label>
      </div>
    </section>
  );
}
