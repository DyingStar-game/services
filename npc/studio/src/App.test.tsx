// @vitest-environment jsdom
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import App from './App';
import { blank } from './dialogue/model';
import { blankMind } from './mind/model';

const dialogue = (() => {
  const d = blank('accueil');
  d.nodes.accueil = { say: 'Bonjour voyageur', choices: [{ match: ['travail'], to: 'boulot' }] };
  d.nodes.boulot = { say: 'Va voir le chef.', end: true };
  return d;
})();

const answers: Record<string, unknown> = {
  'GET /api/status': {
    gateway: { urls: ['ws://x'], reachable: true },
    npcs: { held: 2, max: 5, playing: 1 },
    paused: 0,
    definitions: 1,
    roles: true,
    population: 2,
    model: 'qwen',
  },
  'GET /api/npcs': {
    max: 5,
    items: [
      { id: 'a', name: 'Zoé Vernier', mayPlay: true, playing: true, paused: false, definition: null, role: { role: 'villager', village: 'M1', slot: null }, status: 'walking', goal: 'wander', doing: null },
      { id: 'b', name: 'Paul Roc', mayPlay: true, playing: false, paused: true, definition: 'garde', role: null, status: null, goal: null, doing: null },
    ],
  },
  'GET /api/definitions': { items: [{ name: 'garde', npc: null, count: 1 }] },
  'GET /api/content/dialogues': { items: [{ name: 'accueil', template: true, own: { version: 2, at: '2026-11-29T08:00:00Z' }, usedBy: ['mind villager'] }] },
  'GET /api/content/dialogues/accueil': { name: 'accueil', from: 'own', version: 2, template: true, yaml: '', form: dialogue },
  'GET /api/content/dialogues/accueil/history': { items: [] },
  'GET /api/content/minds': { items: [{ name: 'villager', template: true, own: null, usedBy: ['role villager'] }] },
  'GET /api/content/minds/villager': { name: 'villager', from: 'template', version: null, template: true, yaml: '', form: blankMind() },
  'GET /api/content/definitions': { items: [{ name: 'canteen_keeper', template: true, own: null, usedBy: [] }] },
  'GET /api/content/definitions/canteen_keeper': {
    name: 'canteen_keeper',
    from: 'template',
    version: null,
    template: true,
    yaml: '',
    form: {
      format_version: 1,
      npc: 'Maija Walter',
      name: 'Maija Walter',
      action_profile: ['llm_turn', 'going_to_work'],
      work_place: 'canteen',
      schedule: { days: ['......TTTTTTrTTTTTT......'] },
      dialogues: ['accueil'],
      llm: { tools: ['say'], persona: 'Cantinière du village' },
    },
  },
  'GET /api/definitions/catalog': {
    actions: ['llm_turn', 'going_to_work', 'take_a_walk'],
    tools: ['say', 'remember'],
    places: ['canteen', 'depot'],
    minds: ['villager'],
    dialogues: ['accueil'],
    model: { enabled: true, default: 'qwen', providers: ['default', 'groq'] },
    scheduleLetters: { T: 'travail', r: 'repas', '.': 'repos' },
  },
  'GET /api/minds/catalog': { inputs: [], curves: [], primitives: [], actions: ['take_a_walk'], dialogues: ['accueil'] },
  'POST /api/minds/try': {
    rules: [{ rule: 'accueillir', about: 'saluer les joueurs', effects: ['dit « Bienvenue ! »'] }],
    goals: [
      { goal: 'eat', about: 'aller manger', weight: 1, urgent: false, score: 0.82, considered: [{ input: 'need.hunger', value: 75, score: 0.82 }] },
      { goal: 'wander', about: 'flâner', weight: 0.2, urgent: false, score: 0.11, considered: [] },
    ],
    winner: 'eat',
    plan: [{ text: 'marcher jusqu’à canteen', label: 'walk_to' }, { text: 'attendre 15 min', label: 'wait' }],
    inputs: { 'need.hunger': 75, 'trait.curious': 0.55 },
  },
};

beforeAll(() => {
  // What jsdom lacks and the canvas needs.
  globalThis.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
  globalThis.EventSource = class {
    addEventListener() {}
    close() {}
    onerror = null;
  } as unknown as typeof EventSource;
  vi.stubGlobal(
    'fetch',
    vi.fn(async (path: string, init?: RequestInit) => {
      const key = `${init?.method ?? 'GET'} ${path}`;
      const body = answers[key];
      return new Response(JSON.stringify(body ?? { message: `pas de réponse pour ${key}` }), {
        status: body ? 200 : 404,
        headers: { 'Content-Type': 'application/json' },
      });
    }),
  );
});
afterEach(cleanup);

describe('the studio', () => {
  it('shows its NPCs in plain words', async () => {
    render(<App />);
    await screen.findByText('Zoé Vernier');
    expect(screen.getByText('villageois')).toBeTruthy();
    expect(screen.getByText(/se promène/)).toBeTruthy();
    expect(screen.getByText(/envie : flâner/)).toBeTruthy();
    expect(screen.getByText('en pause')).toBeTruthy();
    expect(screen.getByText('Reprendre')).toBeTruthy();
    await waitFor(() => expect(screen.getByText('Connecté au jeu')).toBeTruthy());
  });

  it('opens a dialogue on its canvas and its lines in the inspector', async () => {
    render(<App />);
    fireEvent.click(screen.getByRole('button', { name: 'Dialogues' }));
    fireEvent.click(await screen.findByRole('button', { name: 'accueil' }));
    await screen.findByText('« Bonjour voyageur »');
    expect(screen.getByText('« Va voir le chef. »')).toBeTruthy();
    expect(screen.getByText('Le dialogue s’ouvre quand le joueur dit')).toBeTruthy();
    expect((screen.getByRole('button', { name: 'Enregistrer' }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole('button', { name: '+ Réplique' }));
    await screen.findByText('Le PNJ dit');
    expect((screen.getByRole('button', { name: 'Enregistrer' }) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getAllByText(/Cette réplique est vide/).length).toBeGreaterThan(0);
  });

  it('edits a mind and its bench tells which goal wins and the plan', async () => {
    render(<App />);
    fireEvent.click(screen.getByRole('button', { name: 'Esprits' }));
    fireEvent.click(await screen.findByRole('button', { name: 'villager' }));
    await screen.findByText('Il choisit : aller manger');
    expect(screen.getByText('marcher jusqu’à canteen')).toBeTruthy();
    expect(screen.getByText(/Cet esprit est un modèle/)).toBeTruthy();
    // A goal's motivation, with its curve.
    expect(screen.getAllByRole('img', { name: 'courbe' }).length).toBeGreaterThan(0);
    const about = screen.getAllByPlaceholderText('aller manger')[0] as HTMLInputElement;
    fireEvent.change(about, { target: { value: 'se nourrir' } });
    expect((screen.getByRole('button', { name: 'Enregistrer' }) as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(screen.getByRole('button', { name: 'Tâches' }));
    expect(await screen.findAllByText(/Une tâche dit comment atteindre un but/)).toBeTruthy();
    // A rule: when → if → then.
    expect(screen.getByText(/Règle « saluer les joueurs »/)).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'Règles' }));
    fireEvent.click(screen.getByRole('button', { name: '+ Règle' }));
    expect(await screen.findByText('Quand')).toBeTruthy();
    expect(screen.getByText('Alors')).toBeTruthy();
    expect((screen.getByDisplayValue('Bonjour !') as HTMLInputElement).value).toBe('Bonjour !');
  });

  it('describes an NPC: its voice, its places, its days', async () => {
    render(<App />);
    fireEvent.click(screen.getByRole('button', { name: 'Définitions' }));
    fireEvent.click(await screen.findByRole('button', { name: 'canteen_keeper' }));
    expect(await screen.findByDisplayValue('Cantinière du village')).toBeTruthy();
    expect(screen.getAllByDisplayValue('Maija Walter')).toHaveLength(2); // its name, and the NPC it is
    expect(screen.getByText('aller au travail')).toBeTruthy();
    // Its day: 25 hours, a click changes one.
    const work = screen.getAllByTitle(/^6 h : travail$/)[0];
    fireEvent.click(work);
    expect(screen.getAllByTitle(/^6 h : /)[0].getAttribute('title')).not.toBe('6 h : travail');
    expect((screen.getByRole('button', { name: 'Enregistrer' }) as HTMLButtonElement).disabled).toBe(false);
  });
});
