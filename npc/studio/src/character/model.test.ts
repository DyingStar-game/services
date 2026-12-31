import { describe, expect, it } from 'vitest';
import { blank } from '../dialogue/model';
import { blankMind } from '../mind/model';
import { fileName, free, makeCharacter, readFile, toFile, toTemplate, type TemplateForm } from './model';

const canteen: TemplateForm = {
  format_version: 1,
  title: 'Maija Walter',
  definition: {
    format_version: 1,
    npc: 'Maija Walter',
    name: 'Maija Walter',
    action_profile: ['llm_turn'],
    mind: 'villager',
    dialogues: ['canteen_menu'],
  },
  mind: { ...blankMind(), dialogues: ['canteen_menu'] },
  dialogues: [blank('canteen_menu')],
};

describe('a character', () => {
  it('is named from its name in game', () => {
    expect(fileName('Éloïse Dû-Pré')).toBe('eloise_du_pre');
    expect(fileName('  ')).toBe('character');
    expect(free('zoe', ['zoe', 'zoe_2'])).toBe('zoe_3');
  });

  it('gets its own copies of the mind and dialogues of its template', () => {
    const made = makeCharacter(canteen, 'Léa Morel', { definitions: [], minds: ['villager', 'lea_morel'], dialogues: [] });
    expect(made.name).toBe('lea_morel');
    expect(made.mind?.name).toBe('lea_morel_2');
    expect(made.dialogues.map((d) => d.id)).toEqual(['lea_morel_canteen_menu']);
    expect(made.mind?.form.dialogues).toEqual(['lea_morel_canteen_menu']);
    expect(made.definition).toMatchObject({ name: 'Léa Morel', count: 1, mind: 'lea_morel_2', dialogues: ['lea_morel_canteen_menu'] });
    expect(made.definition.npc).toBeUndefined();
    // The template is left as it was.
    expect(canteen.definition.mind).toBe('villager');
  });

  it('keeps its story in its file, not in a template, and names its secrets after who gets them', () => {
    const lea = structuredClone(canteen);
    lea.definition.backstage = { secrets: 'Elle a saboté le puits.' };
    lea.definition.dodges = [{ about: ['puits 7'], say: 'Non.', reveal: { id: 'puits_7', when: ['trust >= 40'], say: 'Moi.' } }];
    lea.definition.arc = [{ title: 'Se confie', when: ['knows.puits_7', '!knows.ailleurs'] }];
    lea.dialogues![0].start.when = ['knows.puits_7'];
    const file = readFile(JSON.stringify(toFile(lea.definition, lea.mind!, lea.dialogues!)));
    expect(file.definition).toMatchObject({ backstage: { secrets: 'Elle a saboté le puits.' }, arc: lea.definition.arc });
    const bare = toTemplate('Maija', lea.definition, null, []).definition;
    expect([bare.backstage, bare.arc, bare.dodges]).toEqual([undefined, undefined, [{ about: ['puits 7'], say: 'Non.' }]]);
    const made = makeCharacter(file, 'Zoé Roc', { definitions: [], minds: [], dialogues: [] });
    expect(made.definition.dodges![0].reveal!.id).toBe('zoe_roc_puits_7');
    expect(made.definition.arc![0].when).toEqual(['knows.zoe_roc_puits_7', '!knows.ailleurs']);
    expect(made.dialogues[0].start.when).toEqual(['knows.zoe_roc_puits_7']);
    expect(() => readFile('{"a":1}')).toThrow(/fiche de personnage/);
  });

  it('starts blank without a template, and becomes one', () => {
    const made = makeCharacter(null, 'Paul', { definitions: ['paul'], minds: [], dialogues: [] });
    expect(made.name).toBe('paul_2');
    expect(made.mind).toBeNull();
    expect(made.definition.mind).toBeUndefined();
    const t = toTemplate('Garde', { ...made.definition, npc: 'x' }, blankMind(), []);
    expect(t.definition.npc).toBeUndefined();
    expect(t.definition.count).toBeUndefined();
    expect(t.mind).toBeTruthy();
  });
});
