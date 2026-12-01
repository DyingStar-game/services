import CharacterEditor from '../character/Editor';
import { navigate } from '../router';

/**
 * A character (`#/characters/<key>`): one NPC, described in full, in its editor; its
 * dialogues on their canvas in it (`…/dialogues/<id>`: that one). They are listed in My NPCs.
 */
export default function Characters({ name, dialogue }: { name: string; dialogue?: string }) {
  return <CharacterEditor key={name} name={name} dialogue={dialogue} onClose={() => navigate({ page: 'npcs' })} />;
}
