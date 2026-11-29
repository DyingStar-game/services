import { useEffect, useState } from 'react';
import { ApiError, api, setToken, type Status } from './api';
import Hub from './pages/Hub';
import Dialogues from './pages/Dialogues';
import Minds from './pages/Minds';
import Definitions from './pages/Definitions';

type Page = 'hub' | 'definitions' | 'minds' | 'dialogues';

export default function App() {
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
        <div className="brand">Studio PNJ</div>
        <button className={page === 'hub' ? 'on' : ''} onClick={() => setPage('hub')}>
          Mes PNJ
        </button>
        <button className={page === 'definitions' ? 'on' : ''} onClick={() => setPage('definitions')}>
          Définitions
        </button>
        <button className={page === 'minds' ? 'on' : ''} onClick={() => setPage('minds')}>
          Esprits
        </button>
        <button className={page === 'dialogues' ? 'on' : ''} onClick={() => setPage('dialogues')}>
          Dialogues
        </button>
        <div className="grow" />
        {status && (
          <div className="state">
            <div className={status.gateway.reachable ? 'ok' : 'ko'}>{status.gateway.reachable ? 'Connecté au jeu' : 'Jeu injoignable'}</div>
            <div>
              {status.npcs.playing} en jeu · {status.npcs.held}/{status.npcs.max} PNJ
            </div>
            <div className="muted">{status.model ? `Modèle : ${status.model}` : 'Sans modèle de langage'}</div>
          </div>
        )}
        {down && <div className="state ko">Le client ne répond pas.</div>}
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
  const [t, setT] = useState('');
  return (
    <div className="unlock">
      <h1>Studio PNJ</h1>
      <p>Ce client demande un jeton d’accès (NPC_CLIENT_API_TOKEN).</p>
      <input type="password" value={t} onChange={(e) => setT(e.target.value)} placeholder="Jeton" autoFocus />
      <button
        className="primary"
        onClick={() => {
          setToken(t);
          onDone();
        }}
      >
        Ouvrir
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
      setState({ ok: `Connecté : votre clé permet ${r.max} PNJ (${r.npcs} déjà créés). Le client démarre…` });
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
          ? 'Le jeu ne reconnaît pas cette clé. Vérifiez-la, ou demandez-en une nouvelle.'
          : /gateway unreachable|no answer|WebSocket|WebTransport|error sending/i.test(m)
            ? 'Impossible de joindre le jeu à cette adresse. Vérifiez-la, et votre connexion.'
            : `Erreur : ${m}`,
      });
    }
  };
  return (
    <div className="unlock first-run">
      <h1>Bienvenue dans le Studio PNJ</h1>
      <p>
        Ce programme fait vivre vos PNJ dans DyingStar, depuis votre ordinateur. Pour commencer, il lui faut l’adresse du jeu et votre clé
        de PNJ (elle commence par <code>npcgw_</code>), que vous donne le jeu.
      </p>
      <label>
        Adresse du jeu
        <input value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://…/gateway/control" autoFocus />
      </label>
      <label>
        Votre clé
        <input type="password" value={key} onChange={(e) => setKey(e.target.value)} placeholder="npcgw_…" />
      </label>
      <details>
        <summary>Avancé</summary>
        <label className="check">
          <input type="checkbox" checked={insecure} onChange={(e) => setInsecure(e.target.checked)} /> Accepter un certificat non vérifié (serveur
          de développement)
        </label>
      </details>
      {state.bad && <div className="notice bad">{state.bad}</div>}
      {state.ok && <div className="notice">{state.ok}</div>}
      <button className="primary" disabled={state.busy || !url.trim() || !key.trim() || !!state.ok} onClick={submit}>
        {state.busy ? 'Connexion…' : 'Se connecter'}
      </button>
      <p className="muted small">Votre clé reste sur cet ordinateur, dans le fichier npc-client.env à côté du programme.</p>
    </div>
  );
}
