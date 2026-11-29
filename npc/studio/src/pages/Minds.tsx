import MindEditor from '../mind/Editor';
import { blankMind, type MindForm } from '../mind/model';
import Library from './Library';
import { t } from '../i18n';
import { navigate, takeDraft } from '../router';

/** The minds: what makes NPCs want, choose and act. */
export default function Minds({ name }: { name?: string }) {
  if (name)
    return <MindEditor key={name} name={name} fresh={takeDraft<MindForm>('minds', name)} onClose={() => navigate({ page: 'minds' })} />;
  return (
    <Library
      kind="minds"
      title={t('common.minds')}
      intro={t('pages.mindBringsNpcLife')}
      blank={() => blankMind()}
    />
  );
}
