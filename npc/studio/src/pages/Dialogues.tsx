import { useState } from 'react';
import Editor from '../dialogue/Editor';
import { blank, type DialogueFile } from '../dialogue/model';
import Library from './Library';
import { t } from '../i18n';

/** The dialogues: shipped templates and the owner's own; open one on the canvas. */
export default function Dialogues() {
  const [open, setOpen] = useState<{ name: string; fresh: DialogueFile | null } | null>(null);
  if (open) return <Editor name={open.name} fresh={open.fresh} onClose={() => setOpen(null)} />;
  return (
    <Library
      kind="dialogues"
      title={t('Dialogues')}
      intro={t('Un dialogue est une conversation que vos PNJ savent mener : ce qu’ils disent, et où mène chaque réponse du joueur. Les modèles fournis avec le client se modifient librement : votre version remplace le modèle, et la supprimer le rétablit.')}
      blank={(name) => blank(name)}
      rename={(form, name) => ({ ...(form as DialogueFile), id: name })}
      onOpen={(name, fresh) => setOpen({ name, fresh: fresh as DialogueFile | null })}
    />
  );
}
