import DefinitionEditor from '../definition/Editor';
import { blankDefinition, type DefinitionForm } from '../definition/model';
import Library from './Library';
import { t } from '../i18n';
import { navigate, takeDraft } from '../router';

/** The definitions: NPCs described one by one (their name, voice, mind, places, days). */
export default function Definitions({ name }: { name?: string }) {
  if (name)
    return (
      <DefinitionEditor
        key={name}
        name={name}
        fresh={takeDraft<DefinitionForm>('definitions', name)}
        onClose={() => navigate({ page: 'definitions' })}
      />
    );
  return (
    <Library
      kind="definitions"
      title={t('common.definitions')}
      intro={t('pages.definitionDescribesParticularNpc')}
      blank={() => blankDefinition()}
    />
  );
}
