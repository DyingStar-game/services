import { useEffect, useRef, useState } from 'react';
import { ApiError, api, setToken, type Status } from './api';
import Hub from './pages/Hub';
import NpcPage from './pages/NpcPage';
import Roles from './pages/Roles';
import Characters from './pages/Characters';
import Templates from './pages/Templates';
import Settings from './pages/Settings';
import Portraits from './pages/Portraits';
import Proposals from './pages/Proposals';
import Story from './pages/Story';
import Lore from './pages/Lore';
import { setRights, useRights } from './rights';
import { LANGS, setLang, t, useLang, type Key } from './i18n';
import { setMode, useMode, type Mode } from './mode';
import { href, useRoute, type Route } from './router';
import { newer } from './lib/version';
import { DialogProvider, useDialogs } from './ui/dialogs';
import { mayTrySilently, resume, signIn, signOut, type Oidc } from './oidc';
import { adminLink, setAdminUrl } from './admin';

const NAV: [Route['page'], Key][] = [
  ['npcs', 'common.myNpcs'],
  ['templates', 'templates.title'],
  ['settings', 'settings.title'],
];


export default function App() {
  return (
    <DialogProvider>
      <Studio />
    </DialogProvider>
  );
}

function Studio() {
  // Every text is read again when the language changes.
  useLang();
  const route = useRoute();
  const rights = useRights();
  const [status, setStatus] = useState<Status | null>(null);
  const [locked, setLocked] = useState(false);
  const [down, setDown] = useState(false);
  /** The game's Keycloak, when this client asks staff to sign in with it (the cluster's). */
  const [oidc, setOidc] = useState<Oidc | null>(null);
  const main = useRef<HTMLElement>(null);

  useEffect(() => {
    let stop = false;
    let t: ReturnType<typeof setInterval> | undefined;
    const tick = async () => {
      try {
        const s = await api.status();
        if (!stop) {
          setStatus(s);
          setRights(s.rights);
          setLocked(false);
          setDown(false);
        }
      } catch (e) {
        if (stop) return;
        if (e instanceof ApiError && e.status === 401) setLocked(true);
        else setDown(true);
      }
    };
    // How to sign in first; back from Keycloak, its code for a token (or a reload, its
    // refresh token).
    const boot = async () => {
      const a = await api.auth().catch(() => null);
      setAdminUrl(a?.adminUrl);
      if (a?.oidc) {
        setOidc(a.oidc);
        await resume(a.oidc);
      }
      if (stop) return;
      void tick();
      t = setInterval(tick, 5000);
    };
    void boot();
    return () => {
      stop = true;
      clearInterval(t);
    };
  }, []);

  // A new page: its content gets the focus (a screen reader reads where it is).
  const where =
    route.page === 'npc' ? `npc/${route.id}` : `${route.page}/${'name' in route ? (route.name ?? '') : ''}/${'dialogue' in route ? (route.dialogue ?? '') : ''}`;
  const first = useRef(true);
  useEffect(() => {
    if (first.current) {
      first.current = false;
      return;
    }
    main.current?.focus();
  }, [where]);

  // Not signed in yet: first ask Keycloak silently (signed in to the admin panel, the person
  // comes back at once); the button only if it has no session for them.
  const silent = locked && oidc !== null && mayTrySilently();
  useEffect(() => {
    if (silent && oidc) void signIn(oidc, { silent: true });
  }, [silent, oidc]);

  if (silent)
    return (
      <main className="unlock" role="status">
        <h1>{t('app.npcStudio')}</h1>
        <p className="muted">{t('app.signingIn')}</p>
      </main>
    );
  if (locked) return oidc ? <SignIn oidc={oidc} /> : <Unlock onDone={() => location.reload()} />;
  if (status?.setup) return <FirstRun />;
  // Nothing shown before the client says what it is: on a first run, the pages would ask an
  // API it does not have yet.
  if (!status)
    return (
      <main className="unlock" role="status">
        <h1>{t('app.npcStudio')}</h1>
        <p className={down ? 'ko' : 'muted'}>{down ? t('app.clientDoesNotAnswer') : t('common.loading')}</p>
      </main>
    );
  const section = route.page === 'npc' || route.page === 'characters' ? 'npcs' : route.page;

  return (
    <div className="app">
      <a className="skip" href="#main" onClick={(e) => (e.preventDefault(), main.current?.focus())}>
        {t('app.skipToContent')}
      </a>
      <nav className="side" aria-label={t('app.npcStudio')}>
        <div className="brand">{t('app.npcStudio')}</div>
        {NAV.filter(([page]) => page !== 'settings' || rights.manages).map(([page, label]) => (
          <a key={page} href={href({ page } as Route)} className={section === page ? 'on' : ''} aria-current={section === page ? 'page' : undefined}>
            {t(label)}
          </a>
        ))}
        {/* A client that plays roles (the cluster's): their minds. */}
        {status?.roles && (
          <a href={href({ page: 'roles' })} className={section === 'roles' ? 'on' : ''} aria-current={section === 'roles' ? 'page' : undefined}>
            {t('roles.title')}
          </a>
        )}
        {/* The notables are the cluster's; what waits for a lead, where people sign in. */}
        {status.roles && (
          <a href={href({ page: 'portraits' })} className={section === 'portraits' ? 'on' : ''} aria-current={section === 'portraits' ? 'page' : undefined}>
            {t('portraits.title')}
          </a>
        )}
        {status.roles && rights.narrates && (
          <a href={href({ page: 'story' })} className={section === 'story' ? 'on' : ''} aria-current={section === 'story' ? 'page' : undefined}>
            {t('story.title')}
          </a>
        )}
        {status.roles && (
          <a href={href({ page: 'lore' })} className={section === 'lore' ? 'on' : ''} aria-current={section === 'lore' ? 'page' : undefined}>
            {t('lore.title')}
          </a>
        )}
        {oidc && rights.narrates && (
          <a href={href({ page: 'proposals' })} className={section === 'proposals' ? 'on' : ''} aria-current={section === 'proposals' ? 'page' : undefined}>
            {t('proposals.title')}
          </a>
        )}
        <div className="grow" />
        <div className="state" role="status">
          {status && (
            <>
              <div className={status.gateway.reachable ? 'ok' : 'ko'}>
                {status.gateway.reachable ? t('app.connectedGame') : t('app.gameUnreachable')}
              </div>
              <div>
                {t('app.gameNpcs', { playing: status.npcs.playing, held: status.npcs.held, max: status.npcs.max })}
              </div>
              <div className="muted">
                {status.model ? t('app.model', { model: status.model }) : t('app.noLanguageModel')}
              </div>
              {status.latestClient && status.version && newer(status.latestClient, status.version) && (
                <div className="warn">{t('app.updateAvailable', { latest: status.latestClient, version: status.version })}</div>
              )}
            </>
          )}
          {down && <div className="ko">{t('app.clientDoesNotAnswer')}</div>}
        </div>
        {adminLink() && (
          <a href={adminLink() ?? undefined} target="_blank" rel="noopener" title={t('common.newTab')}>
            {t('app.adminPanel')} ↗
          </a>
        )}
        {status && !oidc && <ChangeKey remembered={status.remembered} />}
        {oidc && (
          <button type="button" className="small" onClick={() => signOut(oidc)}>
            {t('app.signOut')}
          </button>
        )}
        <ModeSwitch />
        <LangSwitch />
      </nav>
      <main id="main" ref={main} tabIndex={-1}>
        {route.page === 'npcs' && <Hub status={status} />}
        {route.page === 'npc' && <NpcPage id={route.id} />}
        {route.page === 'characters' && <Characters name={route.name} dialogue={route.dialogue} />}
        {route.page === 'templates' && <Templates name={route.name} />}
        {route.page === 'settings' && <Settings />}
        {route.page === 'portraits' && <Portraits name={route.name} />}
        {route.page === 'proposals' && <Proposals />}
        {route.page === 'story' && <Story />}
        {route.page === 'lore' && <Lore />}
        {route.page === 'roles' && <Roles name={route.name} />}
      </main>
    </div>
  );
}

/** The cluster client's studio: staff sign in with their game account (Keycloak). */
function SignIn({ oidc }: { oidc: Oidc }) {
  return (
    <main className="unlock">
      <LangSwitch />
      <h1>{t('app.npcStudio')}</h1>
      <p>{t('app.signInWhy')}</p>
      <button type="button" className="primary" autoFocus onClick={() => void signIn(oidc)}>
        {t('app.signIn')}
      </button>
    </main>
  );
}

function Unlock({ onDone }: { onDone: () => void }) {
  const [tok, setTok] = useState('');
  return (
    <main className="unlock">
      <LangSwitch />
      <h1>{t('app.npcStudio')}</h1>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          setToken(tok.trim());
          onDone();
        }}
      >
        <p id="unlock-why">{t('app.clientAsksAccessToken')}</p>
        <label>
          {t('app.token')}
          <input type="password" value={tok} onChange={(e) => setTok(e.target.value)} aria-describedby="unlock-why" autoFocus />
        </label>
        <p className="muted small">{t('app.tokenKeptForTab')}</p>
        <button type="submit" className="primary" disabled={!tok.trim()}>
          {t('app.open')}
        </button>
      </form>
    </main>
  );
}

/** The first run: where the game is, and the player's key. */
function FirstRun() {
  const [url, setUrl] = useState('');
  const [key, setKey] = useState('');
  const [insecure, setInsecure] = useState(false);
  const [remember, setRemember] = useState(true);
  const [state, setState] = useState<{ busy?: boolean; ok?: string; bad?: string }>({});
  const submit = async () => {
    setState({ busy: true });
    try {
      const r = await api.setup({ gatewayUrl: url.trim(), key: key.trim(), insecure, remember });
      setState({ ok: t('app.connectedKeyAllowsNpcs', { max: r.max, npcs: r.npcs }) });
      // The client starts on the same address: wait for it, then open the studio.
      const wait = async () => {
        try {
          const s = await api.status();
          if (!s.setup) return location.reload();
        } catch {
          /* restarting */
        }
        setTimeout(wait, 1000);
      };
      setTimeout(wait, 1500);
    } catch (e) {
      const m = e instanceof Error ? e.message : String(e);
      setState({
        bad: /unknown key|Forbidden|refused/i.test(m)
          ? t('app.gameDoesNotRecognise')
          : /gateway unreachable|no answer|WebSocket|WebTransport|error sending/i.test(m)
            ? t('app.cannotReachGameAddress')
            : t('common.error', { m }),
      });
    }
  };
  return (
    <main className="unlock first-run">
      <LangSwitch />
      <h1>{t('app.welcomeNpcStudio')}</h1>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (!state.busy && url.trim() && key.trim() && !state.ok) void submit();
        }}
      >
      <p>
        {t('app.programBringsNpcsLife')} <code>npcgw_</code>{t('app.whichGameGives')}
      </p>
      <label>
        {t('app.gameAddress')}
        <input value={url} onChange={(e) => setUrl(e.target.value)} placeholder={t('app.httpsGatewayControl')} autoFocus />
      </label>
      <p className="muted small">{t('app.addressHint')}</p>
      <label>
        {t('app.key')}
        <input type="password" value={key} onChange={(e) => setKey(e.target.value)} placeholder={t('app.npcgw')} />
      </label>
      <p className="muted small">{t('app.keyHint')}</p>
      <label className="check">
        <input type="checkbox" checked={remember} onChange={(e) => setRemember(e.target.checked)} /> {t('app.remember')}
      </label>
      <details>
        <summary>{t('common.advanced')}</summary>
        <label className="check">
          <input type="checkbox" checked={insecure} onChange={(e) => setInsecure(e.target.checked)} /> {t('app.acceptUnverifiedCertificateDevelopment')}
        </label>
      </details>
      {state.bad && (
        <div className="notice bad" role="alert">
          {state.bad}
        </div>
      )}
      {state.ok && (
        <div className="notice" role="status">
          {state.ok}
        </div>
      )}
      <button type="submit" className="primary" disabled={state.busy || !url.trim() || !key.trim() || !!state.ok}>
        {state.busy ? t('app.connecting') : t('app.connect')}
      </button>
      <p className="muted small">{remember ? t('app.keyStaysComputerNpc') : t('app.keyThisRunOnly')}</p>
      </form>
    </main>
  );
}

/** Another game or another key: what is kept is forgotten, and the client stops. */
function ChangeKey({ remembered }: { remembered: boolean }) {
  const dialogs = useDialogs();
  const [stopped, setStopped] = useState(false);
  if (stopped)
    return (
      <p className="notice small" role="status">
        {t('app.stoppedRelaunch')}
      </p>
    );
  return (
    <button
      type="button"
      className="small"
      onClick={async () => {
        const ok = await dialogs.confirm({
          title: t('app.changeKeyTitle'),
          body: remembered ? t('app.changeKeyBody') : t('app.changeKeyBodyNotKept'),
          confirm: t('app.changeKeyConfirm'),
          danger: true,
        });
        if (!ok) return;
        try {
          await api.forgetSettings();
        } finally {
          setStopped(true);
        }
      }}
    >
      {t('app.changeKey')}
    </button>
  );
}

const LANG_NAMES = { fr: 'Français', en: 'English' } as const;

/** The interface language, kept in this browser. */
function ModeSwitch() {
  const mode = useMode();
  return (
    <label className="lang">
      <span className="muted small">{t('app.mode')}</span>
      <select value={mode} onChange={(e) => setMode(e.target.value as Mode)}>
        <option value="simple">{t('app.modeSimple')}</option>
        <option value="advanced">{t('app.modeAdvanced')}</option>
      </select>
    </label>
  );
}

function LangSwitch() {
  const lang = useLang();
  return (
    <label className="lang">
      <span className="muted small">{t('app.language')}</span>
      <select value={lang} onChange={(e) => setLang(e.target.value as (typeof LANGS)[number])}>
        {LANGS.map((l) => (
          <option key={l} value={l}>
            {LANG_NAMES[l]}
          </option>
        ))}
      </select>
    </label>
  );
}
