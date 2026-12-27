// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { setMode } from '../mode';
import App from '../App';
import { blank } from '../dialogue/model';
import { blankMind } from '../mind/model';
import { resetRouter } from '../router';
import { browserStubs, json, mockApi } from '../test/api';
import { answers } from '../test/fixtures';

const menu = blank('canteen_menu');
const canteenTemplate = {
  format_version: 1,
  title: 'Maija Walter',
  description: 'Cantinière du village',
  definition: { format_version: 1, npc: 'Maija Walter', name: 'Maija Walter', action_profile: ['llm_turn'], mind: 'villager', dialogues: ['canteen_menu'] },
  mind: blankMind(),
  dialogues: [menu],
};
const saved = (name: string) => ({ name, version: 1 });
const lea = { format_version: 1, name: 'Léa Morel', action_profile: ['llm_turn'], llm: { tools: ['say'] }, mind: 'villager', dialogues: [] };

const world = {
  ...answers,
  'GET /api/content/templates': { items: [{ name: 'canteen_keeper', template: true, own: null, usedBy: [] }] },
  'GET /api/content/templates/canteen_keeper': { kind: 'template', name: 'canteen_keeper', from: 'template', version: null, template: true, yaml: '', form: canteenTemplate },
  'GET /api/content/definitions': {
    items: [
      { name: 'canteen_keeper', template: true, own: null, usedBy: [] },
      { name: 'lea_morel', template: false, own: { version: 1, at: '2026-11-29T08:00:00Z' }, usedBy: [] },
    ],
  },
  'GET /api/content/minds': { items: [{ name: 'villager', template: true, own: null, usedBy: ['role villager', 'definition Léa Morel'] }] },
  'GET /api/content/dialogues': { items: [] },
  'GET /api/content/definitions/lea_morel': { kind: 'definition', name: 'lea_morel', from: 'own', version: 1, template: false, yaml: '', form: lea },
  'GET /api/content/definitions/lea_morel/history': { items: [] },
  'PUT /api/content/dialogues/maija_walter_canteen_menu': saved('maija_walter_canteen_menu'),
  'PUT /api/content/minds/maija_walter': saved('maija_walter'),
  'PUT /api/content/definitions/maija_walter': saved('maija_walter'),
  'PUT /api/content/minds/lea_morel': saved('lea_morel'),
  'PUT /api/content/definitions/lea_morel': saved('lea_morel'),
  'PUT /api/content/templates/lea_morel': saved('lea_morel'),
};

beforeAll(() => {
  browserStubs();
});
beforeEach(() => resetRouter('#/characters'));
afterEach(() => {
  cleanup();
  setMode('advanced');
});

describe('characters', () => {
  it('makes a character from a template, with its own copies of its mind and dialogues', async () => {
    const api = mockApi(world);
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Nouveau PNJ' }));
    const form = await screen.findByRole('form', { name: 'Nouveau PNJ' });
    // Who, then what, then how.
    fireEvent.change(within(form).getByLabelText('Son nom en jeu'), { target: { value: 'Maija Walter' } });
    fireEvent.click(within(form).getByRole('button', { name: 'Suivant' }));
    fireEvent.click(await within(form).findByRole('radio', { name: /Maija Walter/ }));
    fireEvent.click(within(form).getByRole('button', { name: 'Suivant' }));
    fireEvent.click(await within(form).findByRole('button', { name: 'Créer' }));
    await waitFor(() => expect(location.hash).toBe('#/characters/maija_walter'));
    const writes = api.writes();
    expect(writes.map((w) => w.call)).toEqual([
      'PUT /api/content/dialogues/maija_walter_canteen_menu',
      'PUT /api/content/minds/maija_walter',
      'PUT /api/content/definitions/maija_walter',
    ]);
    expect((writes[2].body as { form: Record<string, unknown> }).form).toMatchObject({
      name: 'Maija Walter',
      count: 1,
      mind: 'maija_walter',
      dialogues: ['maija_walter_canteen_menu'],
    });
    expect((writes[2].body as { form: Record<string, unknown> }).form.npc).toBeUndefined();
  });

  it('keeps what it wants and who it is in the simple studio, the mechanics in the advanced one', async () => {
    resetRouter('#/characters/lea_morel');
    mockApi(world);
    setMode('simple');
    render(<App />);
    fireEvent.click(await screen.findByRole('tab', { name: 'Comportement' }));
    await screen.findByText(/partagé avec role villager/);
    expect(screen.getByRole('tab', { name: 'Buts' })).toBeTruthy();
    expect(screen.queryByRole('tab', { name: 'Tâches' })).toBeNull();
    expect(screen.queryByRole('tab', { name: 'Règles' })).toBeNull();
    expect(screen.queryByRole('tab', { name: 'Besoins' })).toBeNull();
    cleanup();
    setMode('advanced');
    render(<App />);
    fireEvent.click(await screen.findByRole('tab', { name: 'Comportement' }));
    expect(await screen.findByRole('tab', { name: 'Tâches' })).toBeTruthy();
  });

  it("edits a shared behaviour in place: saving gives the character its own copy", async () => {
    resetRouter('#/characters/lea_morel');
    const api = mockApi(world);
    render(<App />);
    fireEvent.click(await screen.findByRole('tab', { name: 'Comportement' }));
    expect(await screen.findByText(/partagé avec role villager/)).toBeTruthy();
    fireEvent.change(screen.getAllByPlaceholderText('flâner')[0], { target: { value: 'se nourrir' } });
    fireEvent.click(screen.getByRole('button', { name: 'Enregistrer' }));
    await waitFor(() => expect(api.writes().length).toBe(2));
    const [mind, def] = api.writes();
    expect(mind.call).toBe('PUT /api/content/minds/lea_morel');
    expect(def.call).toBe('PUT /api/content/definitions/lea_morel');
    expect((def.body as { form: { mind: string } }).form.mind).toBe('lea_morel');
  });

  it('saves a character as a template', async () => {
    resetRouter('#/characters/lea_morel');
    const api = mockApi({ ...world, 'GET /api/content/templates': { items: [] } });
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Enregistrer comme modèle' }));
    const ask = await screen.findByRole('dialog', { name: 'Enregistrer comme modèle : quel nom ?' });
    fireEvent.click(within(ask).getByRole('button', { name: 'Enregistrer comme modèle' }));
    await screen.findByText('Modèle « lea_morel » enregistré.');
    const [put] = api.writes();
    expect(put.call).toBe('PUT /api/content/templates/lea_morel');
    expect((put.body as { form: Record<string, unknown> }).form).toMatchObject({ format_version: 1, title: 'Léa Morel', definition: { name: 'Léa Morel' } });
    expect((put.body as { form: { mind: unknown } }).form.mind).toBeTruthy();
  });

  it('has a short menu: roles only on a client that plays them', async () => {
    const status = answers['GET /api/status'] as Record<string, unknown>;
    mockApi({ ...world, 'GET /api/status': { ...status, roles: false } });
    render(<App />);
    const nav = await screen.findByRole('navigation');
    await within(nav).findByText('Connecté au jeu');
    expect(within(nav).getAllByRole('link').map((a) => a.textContent)).toEqual(['Mes PNJ', 'Modèles', 'Réglages']);
  });

  it('gives a character a basic behaviour, and deletes its dialogue once saved', async () => {
    resetRouter('#/characters/lea_morel');
    const api = mockApi({
      ...world,
      'GET /api/content/definitions/lea_morel': {
        kind: 'definition', name: 'lea_morel', from: 'own', version: 1, template: false, yaml: '',
        form: { ...lea, mind: undefined, dialogues: ['lea_morel_bonjour'] },
      },
      'DELETE /api/content/dialogues/lea_morel_bonjour': null,
    });
    render(<App />);
    fireEvent.click(await screen.findByRole('tab', { name: 'Comportement' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Lui donner un comportement de base' }));
    expect(await screen.findByText(/à l’enregistrement, ce personnage en aura sa propre copie/)).toBeTruthy();
    fireEvent.click(screen.getByRole('tab', { name: 'Dialogues' }));
    fireEvent.click(screen.getByRole('button', { name: 'Supprimer le dialogue lea_morel_bonjour' }));
    fireEvent.click(within(screen.getByRole('alertdialog')).getByRole('button', { name: 'Supprimer' }));
    expect(screen.queryByRole('combobox', { name: /existant/ })).toBeNull();
    await waitFor(() => expect(screen.queryByRole('link', { name: 'lea_morel_bonjour' })).toBeNull());
    fireEvent.click(screen.getByRole('button', { name: 'Enregistrer' }));
    await waitFor(() =>
      expect(api.writes().map((w) => w.call)).toEqual([
        'PUT /api/content/minds/lea_morel',
        'PUT /api/content/definitions/lea_morel',
        'DELETE /api/content/dialogues/lea_morel_bonjour',
      ]),
    );
    const def = api.writes()[1].body as { form: { dialogues: string[]; mind: string } };
    expect(def.form).toMatchObject({ dialogues: [], mind: 'lea_morel' });
  });

  it("lists the owner's characters in My NPCs, not the shipped templates", async () => {
    mockApi({
      ...world,
      'GET /api/definitions': {
        items: [
          { key: 'lea_morel', name: 'Léa Morel', npc: null, count: 1, mind: null, dialogues: [], actionProfile: [] },
          { key: 'canteen_keeper', name: 'Maija Walter', npc: null, count: 1, mind: null, dialogues: [], actionProfile: [] },
        ],
      },
    });
    render(<App />);
    const link = await screen.findByRole('link', { name: 'Léa Morel' });
    expect(link.getAttribute('href')).toBe('#/characters/lea_morel');
    expect(within(link.closest('li') as HTMLElement).getByText('Pas encore en jeu')).toBeTruthy();
    expect(screen.queryByRole('link', { name: 'Maija Walter' })).toBeNull();
  });

  it('refuses a name in game another character or NPC has', async () => {
    const api = mockApi({ ...world, 'GET /api/definitions': { items: [{ key: 'lea_morel', name: 'Léa Morel', npc: null, count: 1, mind: null, dialogues: [], actionProfile: [] }] } });
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Nouveau PNJ' }));
    const form = await screen.findByRole('form', { name: 'Nouveau PNJ' });
    fireEvent.change(within(form).getByLabelText('Son nom en jeu'), { target: { value: 'léa morel' } });
    fireEvent.click(within(form).getByRole('button', { name: 'Suivant' }));
    expect((await within(form).findByRole('alert')).textContent).toMatch(/s’appelle déjà « léa morel »/);
    expect(api.writes()).toEqual([]);
  });

  it('shows the NPCs played as the character', async () => {
    resetRouter('#/characters/lea_morel');
    mockApi({
      ...world,
      'GET /api/npcs': {
        max: 5,
        items: [{ id: 'l1', name: 'Léa Morel', mayPlay: true, playing: true, paused: false, definition: 'lea_morel', definitionName: 'Léa Morel', role: null, status: 'walking', goal: null, doing: null }],
      },
    });
    render(<App />);
    const its = (await screen.findByRole('heading', { name: 'En jeu' })).closest('section') as HTMLElement;
    const link = await within(its).findByRole('link', { name: 'Léa Morel' });
    expect(link.getAttribute('href')).toBe('#/npcs/l1');
    expect(within(its).getByText('se promène')).toBeTruthy();
  });

  it('lists the templates and starts a character from one', async () => {
    resetRouter('#/templates');
    mockApi(world);
    render(<App />);
    const card = (await screen.findByRole('heading', { name: 'Maija Walter' })).closest('li') as HTMLElement;
    expect(within(card).getByText('livré')).toBeTruthy();
    expect(within(card).queryByRole('button', { name: /Supprimer/ })).toBeNull();
    fireEvent.click(within(card).getByRole('button', { name: 'Créer un personnage' }));
    const form = await screen.findByRole('form', { name: 'Nouveau PNJ' });
    // The template chosen on its card stays chosen at the step of the role.
    fireEvent.change(within(form).getByLabelText('Son nom en jeu'), { target: { value: 'Maija Walter' } });
    fireEvent.click(within(form).getByRole('button', { name: 'Suivant' }));
    expect(((await within(form).findByRole('radio', { name: /Maija Walter/ })) as HTMLInputElement).checked).toBe(true);
  });

  it('proposes a name, and gives the character a line of persona and chosen traits', async () => {
    const api = mockApi({
      ...world,
      'GET /api/names/suggest': { name: 'Hugo Marest' },
      'GET /api/content/templates/canteen_keeper': {
        kind: 'template', name: 'canteen_keeper', from: 'template', version: null, template: true, yaml: '',
        form: { ...canteenTemplate, mind: { ...blankMind(), traits: { curious: { min: 0.2, max: 0.9, high: 'curieux de tout', low: 'casanier' } } } },
      },
      'PUT /api/content/definitions/hugo_marest': saved('hugo_marest'),
      'PUT /api/content/minds/hugo_marest': saved('hugo_marest'),
      'PUT /api/content/dialogues/hugo_marest_canteen_menu': saved('hugo_marest_canteen_menu'),
    });
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Nouveau PNJ' }));
    const form = await screen.findByRole('form', { name: 'Nouveau PNJ' });
    fireEvent.click(within(form).getByRole('button', { name: 'Proposer un nom' }));
    await waitFor(() => expect((within(form).getByLabelText('Son nom en jeu') as HTMLInputElement).value).toBe('Hugo Marest'));
    fireEvent.click(within(form).getByRole('button', { name: 'Suivant' }));
    fireEvent.click(await within(form).findByRole('radio', { name: /Maija Walter/ }));
    fireEvent.click(within(form).getByRole('button', { name: 'Suivant' }));
    fireEvent.change(await within(form).findByLabelText(/Son caractère, en une phrase/), { target: { value: 'Un guide bourru, au grand cœur' } });
    fireEvent.change(within(form).getByRole('combobox'), { target: { value: 'high' } });
    fireEvent.click(within(form).getByRole('button', { name: 'Créer' }));
    await waitFor(() => expect(location.hash).toBe('#/characters/hugo_marest'));
    const def = api.writes().find((w) => w.call === 'PUT /api/content/definitions/hugo_marest')!;
    expect((def.body as { form: { llm: { persona: string }; traits: Record<string, number> } }).form).toMatchObject({
      llm: { persona: 'Un guide bourru, au grand cœur' },
      traits: { curious: 0.85 },
    });
  });

  it('renames a character and its NPC in game, and says why not when the gateway refuses', async () => {
    resetRouter('#/characters/lea_morel');
    let n = 0;
    const api = mockApi({
      ...world,
      'POST /api/characters/lea_morel/rename': () =>
        ++n === 1 ? { name: 'Léa Durand', npc: 'l1' } : json({ error: 'CONFLICT', message: 'renamed less than 24 hours ago' }, 409),
    });
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Renommer…' }));
    const ask = screen.getByRole('dialog');
    fireEvent.change(within(ask).getByRole('textbox'), { target: { value: 'Léa Durand' } });
    fireEvent.click(within(ask).getByRole('button', { name: 'Renommer…' }));
    await screen.findByText(/Renommé « Léa Durand » : son PNJ revient en jeu/);
    expect(api.writes()).toEqual([{ call: 'POST /api/characters/lea_morel/rename', body: { name: 'Léa Durand' } }]);
    fireEvent.click(screen.getByRole('button', { name: 'Renommer…' }));
    const again = screen.getByRole('dialog');
    fireEvent.change(within(again).getByRole('textbox'), { target: { value: 'Léa Martin' } });
    fireEvent.click(within(again).getByRole('button', { name: 'Renommer…' }));
    await screen.findByText(/moins de 24 heures/);
  });

  it('duplicates a character under another name, with its own copies', async () => {
    const api = mockApi({
      ...answers,
      'GET /api/content/definitions': { items: [{ name: 'garde', template: false, own: { version: 1, at: '2026-11-29T08:00:00Z' }, usedBy: [] }] },
      'GET /api/content/definitions/garde': { kind: 'definition', name: 'garde', from: 'own', version: 1, template: false, yaml: '', form: { format_version: 1, name: 'Paul Roc', action_profile: ['llm_turn'], dialogues: [] } },
      'PUT /api/content/definitions/hugo_marest': { name: 'hugo_marest', version: 1 },
    });
    resetRouter('#/npcs');
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Dupliquer Paul Roc' }));
    const ask = screen.getByRole('dialog');
    fireEvent.change(within(ask).getByRole('textbox'), { target: { value: 'Hugo Marest' } });
    fireEvent.click(within(ask).getByRole('button', { name: 'Dupliquer…' }));
    await waitFor(() => expect(location.hash).toBe('#/characters/hugo_marest'));
    const put = api.writes().find((w) => w.call === 'PUT /api/content/definitions/hugo_marest')!;
    expect((put.body as { form: { name: string } }).form.name).toBe('Hugo Marest');
  });

  it('duplicates a character in bulk, each copy under a name the game suggests', async () => {
    let n = 0;
    const api = mockApi({
      ...answers,
      'GET /api/names/suggest': () => ({ name: ['Hugo Marest', 'Iris Vaudan'][n++] }),
      'GET /api/content/definitions': { items: [{ name: 'garde', template: false, own: { version: 1, at: '2026-11-29T08:00:00Z' }, usedBy: [] }] },
      'GET /api/content/definitions/garde': { kind: 'definition', name: 'garde', from: 'own', version: 1, template: false, yaml: '', form: { format_version: 1, name: 'Paul Roc', action_profile: ['llm_turn'], dialogues: [] } },
      'PUT /api/content/definitions/hugo_marest': { name: 'hugo_marest', version: 1 },
      'PUT /api/content/definitions/iris_vaudan': { name: 'iris_vaudan', version: 1 },
    });
    resetRouter('#/npcs');
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Dupliquer Paul Roc en série' }));
    const ask = screen.getByRole('dialog');
    fireEvent.change(within(ask).getByRole('textbox'), { target: { value: '0' } });
    expect((within(ask).getByRole('button', { name: 'En série…' }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(within(ask).getByRole('textbox'), { target: { value: '2' } });
    fireEvent.click(within(ask).getByRole('button', { name: 'En série…' }));
    await screen.findByText('2 copie(s) de Paul Roc créée(s).');
    const puts = api.writes().filter((w) => w.call.startsWith('PUT /api/content/definitions/')).map((w) => w.call);
    expect(puts).toEqual(['PUT /api/content/definitions/hugo_marest', 'PUT /api/content/definitions/iris_vaudan']);
  });

  it('talks to a character that is not in game, with the form as on screen', async () => {
    resetRouter('#/characters/lea_morel');
    const api = mockApi({ ...world, 'POST /api/characters/talk': { say: 'Bienvenue au village !', source: 'model', dialogue: null, node: null, ended: false, choice: null, lore: [{ id: 'x', text: 'y' }], model: 'qwen', latencyMs: 420 } });
    render(<App />);
    fireEvent.click(await screen.findByRole('tab', { name: 'Parler à lui' }));
    fireEvent.change(await screen.findByLabelText('Votre réplique'), { target: { value: 'Bonjour' } });
    fireEvent.click(screen.getByRole('button', { name: 'Dire' }));
    await screen.findByText('Bienvenue au village !');
    expect(screen.getByText(/Répondu par « qwen » en 420 ms/)).toBeTruthy();
    expect(screen.getByText(/1 passage\(s\) du lore/)).toBeTruthy();
    const w = api.writes().find((x) => x.call === 'POST /api/characters/talk')!;
    expect(w.body).toMatchObject({ text: 'Bonjour', history: [], form: { name: 'Léa Morel' } });
    // The next line carries what was said.
    fireEvent.change(screen.getByLabelText('Votre réplique'), { target: { value: 'Et ensuite ?' } });
    fireEvent.click(screen.getByRole('button', { name: 'Dire' }));
    await waitFor(() => expect(api.writes().filter((x) => x.call === 'POST /api/characters/talk')).toHaveLength(2));
    const second = api.writes().filter((x) => x.call === 'POST /api/characters/talk')[1];
    expect((second.body as { history: string[][] }).history).toEqual([['player', 'Bonjour'], ['npc', 'Bienvenue au village !']]);
  });

  it('proposes a persona from a few words, to read and take back', async () => {
    resetRouter('#/characters/lea_morel');
    const api = mockApi({
      ...world,
      'POST /api/characters/persona': { persona: 'Tu es une mineuse bourrue au cœur tendre.', model: 'qwen', latencyMs: 800 },
    });
    render(<App />);
    const hint = await screen.findByLabelText('Quelques mots sur son caractère');
    fireEvent.change(hint, { target: { value: 'bourrue, mineuse' } });
    fireEvent.click(screen.getByRole('button', { name: 'Proposer avec le modèle' }));
    const persona = (await screen.findByDisplayValue('Tu es une mineuse bourrue au cœur tendre.')) as HTMLTextAreaElement;
    expect(api.writes().find((w) => w.call === 'POST /api/characters/persona')!.body).toMatchObject({
      name: 'Léa Morel',
      hint: 'bourrue, mineuse',
      lang: 'fr',
    });
    // Nothing saved by itself: the field changed, the character is not saved.
    expect(api.writes().filter((w) => w.call.startsWith('PUT'))).toEqual([]);
    expect((screen.getByRole('button', { name: 'Enregistrer' }) as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(screen.getByRole('button', { name: "Revenir à l'ancienne" }));
    expect(persona.value).toBe('');
  });

  it("shows its NPC live while the character is worked on: its state and its journal", async () => {
    resetRouter('#/characters/lea_morel');
    mockApi({
      ...world,
      'GET /api/npcs': {
        max: 5,
        items: [{ id: 'l1', name: 'Léa Morel', mayPlay: true, playing: true, paused: false, definition: 'lea_morel', definitionName: 'Léa Morel', role: null, status: 'walking', goal: 'wander', doing: 'se promène vers le dépôt' }],
      },
      'GET /api/npcs/l1/logs': {
        items: [{ seq: 1, ts: '2026-12-01T10:00:00Z', level: 'INFO', target: 'npc', message: 'dit : Bienvenue !', fields: {} }],
        lastSeq: 1,
      },
    });
    render(<App />);
    fireEvent.click(await screen.findByRole('tab', { name: 'En direct' }));
    await screen.findByText('Léa Morel en direct');
    expect(screen.getByText('se promène vers le dépôt')).toBeTruthy();
    expect(await screen.findByText('dit : Bienvenue !')).toBeTruthy();
    expect(screen.getByRole('link', { name: 'Sa page' }).getAttribute('href')).toBe('#/npcs/l1');
  });
});
