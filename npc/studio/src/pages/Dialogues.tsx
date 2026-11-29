import Editor from '../dialogue/Editor';
import { blank, type DialogueFile } from '../dialogue/model';
import Library from './Library';
import { t } from '../i18n';
import { navigate, takeDraft } from '../router';

/** The dialogues: shipped templates and the owner's own; one opens on its canvas (`#/dialogues/<name>`). */
export default function Dialogues({ name }: { name?: string }) {
  if (name)
    return (
      <Editor key={name} name={name} fresh={takeDraft<DialogueFile>('dialogues', name)} onClose={() => navigate({ page: 'dialogues' })} />
    );
  return (
    <Library
      kind="dialogues"
      title={t('common.dialogues')}
      intro={t('pages.dialogueConversationNpcsCan')}
      blank={(name) => blank(name)}
      rename={(form, name) => ({ ...(form as DialogueFile), id: name })}
    />
  );
}
