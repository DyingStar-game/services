import { describe, expect, it } from 'vitest';
import { blank } from '../dialogue/model';
import { blankMind } from '../mind/model';
import { fileName, free, makeCharacter, toTemplate, type TemplateForm } from './model';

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
