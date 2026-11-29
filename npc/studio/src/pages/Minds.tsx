import { useState } from 'react';
import MindEditor from '../mind/Editor';
import { blankMind, type MindForm } from '../mind/model';
import Library from './Library';
import { t } from '../i18n';

/** The minds: what makes NPCs want, choose and act. */
export default function Minds() {
  const [open, setOpen] = useState<{ name: string; fresh: MindForm | null } | null>(null);
  if (open) return <MindEditor name={open.name} fresh={open.fresh} onClose={() => setOpen(null)} />;
  return (
    <Library
      kind="minds"
      title={t('Esprits')}
      intro={t('Un esprit fait vivre un PNJ : ses besoins (faim, fatigue, envie de compagnie), son caractère, ce qu’il veut et comment il s’y prend. Les rôles du client (villageois, magasinier) ont le leur : modifiez-le, ou dupliquez-le pour en faire un nouveau.')}
      blank={() => blankMind()}
      onOpen={(name, fresh) => setOpen({ name, fresh: fresh as MindForm | null })}
    />
  );
}
