// A character: one definition with its own mind and its dialogues, edited as one. Made
// from a template (a shipped one, the owner's, or blank), and saved as one.
import type { DefinitionForm } from '../definition/model';
import { blankDefinition } from '../definition/model';
import type { DialogueFile } from '../dialogue/model';
import type { MindForm } from '../mind/model';
import { secretName } from '../lib/story';
import { t } from '../i18n';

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
  // Its secrets are its own: two characters of one template do not share them.
  const told = ownSecrets({ definition: base, dialogues }, name);
  const mindForm = template?.mind ? structuredClone(template.mind) : null;
  const mind = mindForm ? { name: free(name, taken.minds), form: { ...mindForm, dialogues: rename(mindForm.dialogues) } as MindForm } : null;
  const definition: DefinitionForm = {
    ...told.definition,
    name: display.trim(),
    npc: undefined,
    count: 1,
    mind: mind?.name,
    dialogues: rename(base.dialogues),
  };
  if (!definition.mind) delete definition.mind;
  delete definition.npc;
  return { name, definition, mind, dialogues: told.dialogues };
}

/** The same with its secrets named after it (`knows.puits_7` → `knows.lea_puits_7`), wherever it speaks of them. */
function ownSecrets<T extends { definition: DefinitionForm }>(of: T, name: string): T {
  const ids = (of.definition.dodges ?? []).flatMap((d) => (d.reveal ? [d.reveal.id] : []));
  if (!ids.length) return of;
  const own = (id: string) => (id.startsWith(`${secretName(name)}_`) ? id : `${secretName(name)}_${id}`.slice(0, 64));
  const text = JSON.stringify(of).replace(/\b(knows|world)\.([a-z0-9_]+)/g, (all, kind: string, id: string) => (ids.includes(id) ? `${kind}.${own(id)}` : all));
  const out = JSON.parse(text) as T;
  for (const d of out.definition.dodges ?? []) if (d.reveal) d.reveal.id = own(d.reveal.id);
  return out;
}

/** A character whole, to keep or to give: as a template, with its story, its secrets and its backstage. */
export function toFile(definition: DefinitionForm, mind: MindForm | null, dialogues: DialogueFile[]): TemplateForm {
  const out = toTemplate(definition.name, definition, mind, dialogues);
  out.definition = structuredClone(definition);
  delete out.definition.npc;
  delete out.definition.count;
  return out;
}

/** What a character's file holds; an error says it is not one. */
export function readFile(text: string): TemplateForm {
  let f: Partial<TemplateForm> | null = null;
  try {
    f = JSON.parse(text) as Partial<TemplateForm> | null;
  } catch {
    /* said below */
  }
  if (f?.format_version !== 1 || !f.definition?.name) throw new Error(t('character.notAFile'));
  return f as TemplateForm;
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
  delete def.arc;
  delete def.ties;
  for (const d of def.dodges ?? []) delete d.reveal;
  const out: TemplateForm = { format_version: 1, title, definition: def, dialogues: dialogues.map((d) => structuredClone(d)) };
  if (definition.llm?.persona) out.description = definition.llm.persona;
  if (mind) out.mind = structuredClone(mind);
  return out;
}
