import { useEffect, useRef, useState } from 'react';
import { api, download, type ContentItem } from '../api';
import { explain } from '../labels';
import Editor from '../dialogue/Editor';
import { blank } from '../dialogue/model';

/** The dialogues: shipped templates and the owner's own; open one on the canvas. */
export default function Dialogues() {
  const [items, setItems] = useState<ContentItem[]>([]);
  const [open, setOpen] = useState<{ name: string; fresh: boolean } | null>(null);
  const [message, setMessage] = useState<{ text: string; bad?: boolean } | null>(null);
  const importInput = useRef<HTMLInputElement>(null);

  const load = () => api.content('dialogues').then((r) => setItems(r.items), (e) => setMessage({ text: explain(e), bad: true }));
  useEffect(() => {
    load();
  }, []);

  if (open)
    return (
      <Editor
        name={open.name}
        fresh={open.fresh ? blank(open.name) : null}
        onClose={() => {
          setOpen(null);
          load();
        }}
      />
    );

  const create = () => {
    const name = prompt('Nom du nouveau dialogue (lettres, chiffres, « _ » ou « - ») :', 'mon_dialogue');
    if (!name) return;
    if (!/^[A-Za-z0-9_-]{1,64}$/.test(name)) return setMessage({ text: 'Ce nom contient des caractères non permis (espaces, accents…).', bad: true });
    if (items.some((i) => i.name === name)) return setMessage({ text: 'Un dialogue porte déjà ce nom.', bad: true });
    setOpen({ name, fresh: true });
  };

  const importFile = async (file: File) => {
    try {
      const r = await api.importYaml('dialogues', await file.text());
      setMessage({ text: `Dialogue « ${r.name} » importé.` });
      load();
    } catch (e) {
      setMessage({ text: explain(e), bad: true });
    }
  };

  return (
    <section>
      <header className="bar">
        <h1>Dialogues</h1>
        <div className="grow" />
        <button onClick={() => importInput.current?.click()}>Importer…</button>
        <input ref={importInput} type="file" accept=".yaml,.yml" hidden onChange={(e) => e.target.files?.[0] && importFile(e.target.files[0])} />
        <button className="primary" onClick={create}>
          Nouveau dialogue
        </button>
      </header>
      {message && (
        <div className={`notice ${message.bad ? 'bad' : ''}`} onClick={() => setMessage(null)}>
          {message.text}
        </div>
      )}
      <p className="muted">
        Un dialogue est une conversation que vos PNJ savent mener : ce qu’ils disent, et où mène chaque réponse du joueur. Les modèles
        fournis avec le client se modifient librement : votre version remplace le modèle, et la supprimer le rétablit.
      </p>
      <table className="list">
        <tbody>
          {items.map((i) => (
            <tr key={i.name}>
              <td>
                <button className="link" onClick={() => setOpen({ name: i.name, fresh: false })}>
                  {i.name}
                </button>
              </td>
              <td>
                {i.template && <span className="tag">modèle</span>}
                {i.own && <span className="tag mine">votre version {i.own.version}</span>}
              </td>
              <td className="muted">{i.usedBy.length ? `utilisé par ${i.usedBy.join(', ')}` : 'utilisé par aucun PNJ'}</td>
              <td className="actions">
                <button
                  onClick={async () => download(`${i.name}.yaml`, await api.exportYaml('dialogues', i.name), 'application/yaml')}
                >
                  Exporter
                </button>
                {i.own && (
                  <button
                    className="danger"
                    onClick={async () => {
                      if (!confirm(i.template ? `Supprimer votre version de « ${i.name} » et revenir au modèle ?` : `Supprimer « ${i.name} » ?`)) return;
                      try {
                        await api.remove('dialogues', i.name);
                        load();
                      } catch (e) {
                        setMessage({ text: explain(e), bad: true });
                      }
                    }}
                  >
                    {i.template ? 'Revenir au modèle' : 'Supprimer'}
                  </button>
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}
