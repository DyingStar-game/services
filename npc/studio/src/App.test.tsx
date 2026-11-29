// @vitest-environment jsdom
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import App from './App';
import { blank } from './dialogue/model';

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
      { id: 'a', name: 'Zoé Vernier', mayPlay: true, playing: true, paused: false, definition: null, role: { role: 'villager', village: 'M1', slot: null }, status: 'walking', goal: 'flaner', doing: null },
      { id: 'b', name: 'Paul Roc', mayPlay: true, playing: false, paused: true, definition: 'garde', role: null, status: null, goal: null, doing: null },
    ],
  },
  'GET /api/definitions': { items: [{ name: 'garde', npc: null, count: 1 }] },
  'GET /api/content/dialogues': { items: [{ name: 'accueil', template: true, own: { version: 2, at: '2026-11-29T08:00:00Z' }, usedBy: ['mind villager'] }] },
  'GET /api/content/dialogues/accueil': { name: 'accueil', from: 'own', version: 2, template: true, yaml: '', form: dialogue },
  'GET /api/content/dialogues/accueil/history': { items: [] },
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
});
