import { useState } from 'react';
import DefinitionEditor from '../definition/Editor';
import { blankDefinition, type DefinitionForm } from '../definition/model';
import Library from './Library';
import { t } from '../i18n';

/** The definitions: NPCs described one by one (their name, voice, mind, places, days). */
export default function Definitions() {
  const [open, setOpen] = useState<{ name: string; fresh: DefinitionForm | null } | null>(null);
  if (open) return <DefinitionEditor name={open.name} fresh={open.fresh} onClose={() => setOpen(null)} />;
  return (
    <Library
      kind="definitions"
      title={t('Définitions')}
      intro={t('Une définition décrit un PNJ en particulier (ou plusieurs semblables) : son nom, sa façon de parler, son esprit, ses lieux et ses horaires. Enregistrée, le client crée ses PNJ et les fait jouer.')}
      blank={() => blankDefinition()}
      onOpen={(name, fresh) => setOpen({ name, fresh: fresh as DefinitionForm | null })}
    />
  );
}
