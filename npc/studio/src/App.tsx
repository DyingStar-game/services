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
