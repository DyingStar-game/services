// A character: one definition with its own mind and its dialogues, edited as one. Made
// from a template (a shipped one, the owner's, or blank), and saved as one.
import type { DefinitionForm } from '../definition/model';
import { blankDefinition } from '../definition/model';
import type { DialogueFile } from '../dialogue/model';
import type { MindForm } from '../mind/model';

/** A template, as the client keeps it (`templates` content). */
export type TemplateForm = {
  format_version: 1;
  title?: string;
  description?: string;
  definition: DefinitionForm;
  mind?: MindForm | null;
  dialogues?: DialogueFile[];
};

/** What a new character is made of, under its names. */
export type Made = {
  name: string;
  definition: DefinitionForm;
  mind: { name: string; form: MindForm } | null;
  dialogues: DialogueFile[];
};

const NAME = /^[A-Za-z0-9_-]{1,64}$/;

/** A behaviour's name from what is said in game (`Maija Walter` → `maija_walter`). */
export function fileName(display: string): string {
  const base = display
    .normalize('NFD')
    .replace(/[̀-ͯ]/g, '')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '_')
    .replace(/^_+|_+$/g, '')
    .slice(0, 48);
  return base || 'character';
}

/** `wanted`, or `wanted_2`, `wanted_3`… : the first not `taken`. */
export function free(wanted: string, taken: Iterable<string>): string {
  const all = new Set(taken);
  if (!all.has(wanted)) return wanted;
  for (let i = 2; ; i++) if (!all.has(`${wanted}_${i}`)) return `${wanted}_${i}`;
}

export const validName = (n: string) => NAME.test(n);

/**
 * A new character from a template (`null`: blank): its own copy of the template's mind
 * (named after it) and of its dialogues (`<name>_<dialogue>`), its definition naming
 * them; a new NPC the client creates.
 */
export function makeCharacter(
  template: TemplateForm | null,
  display: string,
  taken: { definitions: string[]; minds: string[]; dialogues: string[] },
): Made {
  const name = free(fileName(display), taken.definitions);
  const base: DefinitionForm = template ? structuredClone(template.definition) : blankDefinition();
  const renamed = new Map<string, string>();
  const dialogues = (template?.dialogues ?? []).map((d) => {
    const id = free(`${name}_${d.id}`, [...taken.dialogues, ...renamed.values()]);
    renamed.set(d.id, id);
    return { ...structuredClone(d), id };
  });
  const rename = (list?: string[]) => list?.map((x) => renamed.get(x) ?? x);
  const mindForm = template?.mind ? structuredClone(template.mind) : null;
  const mind = mindForm ? { name: free(name, taken.minds), form: { ...mindForm, dialogues: rename(mindForm.dialogues) } as MindForm } : null;
  const definition: DefinitionForm = {
    ...base,
    name: display.trim(),
    npc: undefined,
    count: 1,
    mind: mind?.name,
    dialogues: rename(base.dialogues),
  };
  if (!definition.mind) delete definition.mind;
  delete definition.npc;
  return { name, definition, mind, dialogues };
}

/** A character as a template: its definition, a copy of its mind and of its dialogues. */
export function toTemplate(
  title: string,
  definition: DefinitionForm,
  mind: MindForm | null,
  dialogues: DialogueFile[],
): TemplateForm {
  const def = structuredClone(definition);
  // A template makes new NPCs: not one already held, one at a time.
  delete def.npc;
  delete def.count;
  // One character's story is not the next one's.
  delete def.backstage;
  const t: TemplateForm = { format_version: 1, title, definition: def, dialogues: dialogues.map((d) => structuredClone(d)) };
  if (definition.llm?.persona) t.description = definition.llm.persona;
  if (mind) t.mind = structuredClone(mind);
  return t;
}
