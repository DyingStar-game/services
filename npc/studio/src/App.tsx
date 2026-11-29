import { useEffect, useState } from 'react';
import { ApiError, api, setToken, type Status } from './api';
import Hub from './pages/Hub';
import Dialogues from './pages/Dialogues';
import Minds from './pages/Minds';
import Definitions from './pages/Definitions';
import { LANGS, setLang, t, useLang } from './i18n';

type Page = 'hub' | 'definitions' | 'minds' | 'dialogues';

export default function App() {
  // Every text is read again when the language changes.
  useLang();
  const [page, setPage] = useState<Page>('hub');
  const [status, setStatus] = useState<Status | null>(null);
  const [locked, setLocked] = useState(false);
  const [down, setDown] = useState(false);

  useEffect(() => {
    let stop = false;
    const tick = async () => {
      try {
        const s = await api.status();
        if (!stop) {
          setStatus(s);
          setLocked(false);
          setDown(false);
        }
      } catch (e) {
        if (stop) return;
        if (e instanceof ApiError && e.status === 401) setLocked(true);
        else setDown(true);
      }
    };
    tick();
    const t = setInterval(tick, 5000);
    return () => {
      stop = true;
      clearInterval(t);
    };
  }, []);

  if (locked) return <Unlock onDone={() => location.reload()} />;
  if (status?.setup) return <FirstRun />;


  return (
    <div className="app">
      <nav className="side">
        <div className="brand">{t('Studio PNJ')}</div>
        <button className={page === 'hub' ? 'on' : ''} onClick={() => setPage('hub')}>
          {t('Mes PNJ')}
        </button>
        <button className={page === 'definitions' ? 'on' : ''} onClick={() => setPage('definitions')}>
          {t('Définitions')}
        </button>
        <button className={page === 'minds' ? 'on' : ''} onClick={() => setPage('minds')}>
          {t('Esprits')}
        </button>
        <button className={page === 'dialogues' ? 'on' : ''} onClick={() => setPage('dialogues')}>
          {t('Dialogues')}
        </button>
        <div className="grow" />
        {status && (
          <div className="state">
            <div className={status.gateway.reachable ? 'ok' : 'ko'}>{status.gateway.reachable ? t('Connecté au jeu') : t('Jeu injoignable')}</div>
            <div>
              {t('{playing} en jeu · {held}/{max} PNJ', { playing: status.npcs.playing, held: status.npcs.held, max: status.npcs.max })}
            </div>
            <div className="muted">{status.model ? t('Modèle : {model}', { model: status.model }) : t('Sans modèle de langage')}</div>
          </div>
        )}
        {down && <div className="state ko">{t('Le client ne répond pas.')}</div>}
        <LangSwitch />
      </nav>
      <main>
        {page === 'hub' && <Hub status={status} />}
        {page === 'definitions' && <Definitions />}
        {page === 'minds' && <Minds />}
        {page === 'dialogues' && <Dialogues />}
      </main>
    </div>
  );
}

function Unlock({ onDone }: { onDone: () => void }) {
  const [tok, setTok] = useState('');
  return (
    <div className="unlock">
      <LangSwitch />
      <h1>{t('Studio PNJ')}</h1>
      <p>{t('Ce client demande un jeton d’accès (NPC_CLIENT_API_TOKEN).')}</p>
      <input type="password" value={tok} onChange={(e) => setTok(e.target.value)} placeholder={t('Jeton')} autoFocus />
      <button
        className="primary"
        onClick={() => {
          setToken(tok);
          onDone();
        }}
      >
        {t('Ouvrir')}
      </button>
    </div>
  );
}

/** The first run: where the game is, and the player's key. */
function FirstRun() {
  const [url, setUrl] = useState('');
  const [key, setKey] = useState('');
  const [insecure, setInsecure] = useState(false);
  const [state, setState] = useState<{ busy?: boolean; ok?: string; bad?: string }>({});
  const submit = async () => {
    setState({ busy: true });
    try {
      const r = await api.setup({ gatewayUrl: url.trim(), key: key.trim(), insecure });
      setState({ ok: t('Connecté : votre clé permet {max} PNJ ({npcs} déjà créés). Le client démarre…', { max: r.max, npcs: r.npcs }) });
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
          ? t('Le jeu ne reconnaît pas cette clé. Vérifiez-la, ou demandez-en une nouvelle.')
          : /gateway unreachable|no answer|WebSocket|WebTransport|error sending/i.test(m)
            ? t('Impossible de joindre le jeu à cette adresse. Vérifiez-la, et votre connexion.')
            : t('Erreur : {m}', { m }),
      });
    }
  };
  return (
    <div className="unlock first-run">
      <LangSwitch />
      <h1>{t('Bienvenue dans le Studio PNJ')}</h1>
      <p>
        {t('Ce programme fait vivre vos PNJ dans DyingStar, depuis votre ordinateur. Pour commencer, il lui faut l’adresse du jeu et votre clé de PNJ (elle commence par')} <code>npcgw_</code>{t('), que vous donne le jeu.')}
      </p>
      <label>
        {t('Adresse du jeu')}
        <input value={url} onChange={(e) => setUrl(e.target.value)} placeholder={t('https://…/gateway/control')} autoFocus />
      </label>
      <label>
        {t('Votre clé')}
        <input type="password" value={key} onChange={(e) => setKey(e.target.value)} placeholder={t('npcgw_…')} />
      </label>
      <details>
        <summary>{t('Avancé')}</summary>
        <label className="check">
          <input type="checkbox" checked={insecure} onChange={(e) => setInsecure(e.target.checked)} /> {t('Accepter un certificat non vérifié (serveur de développement)')}
        </label>
      </details>
      {state.bad && <div className="notice bad">{state.bad}</div>}
      {state.ok && <div className="notice">{state.ok}</div>}
      <button className="primary" disabled={state.busy || !url.trim() || !key.trim() || !!state.ok} onClick={submit}>
        {state.busy ? t('Connexion…') : t('Se connecter')}
      </button>
      <p className="muted small">{t('Votre clé reste sur cet ordinateur, dans le fichier npc-client.env à côté du programme.')}</p>
    </div>
  );
}

const LANG_NAMES = { fr: 'Français', en: 'English' } as const;

/** The interface language, kept in this browser. */
function LangSwitch() {
  const lang = useLang();
  return (
    <label className="lang">
      <span className="muted small">{t('Langue')}</span>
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
