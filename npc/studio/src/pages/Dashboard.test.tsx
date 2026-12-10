// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { cleanup, render, screen, within } from '@testing-library/react';
import App from '../App';
import { answers } from '../test/fixtures';
import { resetRouter } from '../router';
import { browserStubs, mockApi } from '../test/api';

beforeAll(() => {
  browserStubs();
});
beforeEach(() => resetRouter());
afterEach(cleanup);

const dashboard = (over: Record<string, unknown> = {}) => ({
  gateway: { reachable: true },
  npcs: { held: 4, max: 10, playing: 3, off: 1, blocked: 0 },
  model: {
    on: true,
    model: 'qwen',
    costly: [{ id: 'a', name: 'Zoé Vernier', turns: 5, fallbacks: 1, tokensIn: 900, tokensOut: 100, latencyMs: 1200 }],
    stats: {
      turns: 12, ok: 10, retried: 1,
      fallbacks: { timeout: 1, backend: 0, rejected: 1, other: 0, total: 2 },
      fallbackRate: 0.17, tokensIn: 100, tokensOut: 50,
      latencyMs: { samples: 12, p50: 1500, p95: 4000 },
    },
  },
  attention: [{ id: 'a', name: 'Zoé Vernier', errors: 2, warnings: 0, last: { level: 'error', message: 'action refusée' } }],
  windowMinutes: 10,
  ...over,
});

describe('dashboard', () => {
  it('shows the NPCs, the game, the model and who needs a look', async () => {
    mockApi({ ...answers, 'GET /api/dashboard': dashboard() });
    render(<App />);
    const board = await screen.findByRole('region', { name: 'Tableau de bord' });
    expect(board.textContent).toContain('en jeu');
    expect(board.textContent).toContain('Connecté');
    expect(board.textContent).toContain('qwen');
    expect(board.textContent).toContain('12 réponses · 17 % de replis · 1.5 s');
    const link = within(board).getAllByRole('link', { name: 'Zoé Vernier' })[0] as HTMLAnchorElement;
    expect(link.getAttribute('href')).toContain('a');
    expect(board.textContent).toContain('2 erreur(s)');
    expect(board.textContent).toContain('5 tours · 1000 jetons · 1 repli(s) · 1.2 s');
  });

  it('says so when the model is off and the game unreachable, with nobody to watch', async () => {
    mockApi({
      ...answers,
      'GET /api/dashboard': dashboard({ gateway: { reachable: false }, model: { on: false, model: '', stats: null, costly: [] }, attention: [] }),
    });
    render(<App />);
    const board = await screen.findByRole('region', { name: 'Tableau de bord' });
    expect(board.textContent).toContain('Injoignable');
    expect(board.textContent).toContain('Aucun modèle');
    expect(screen.queryByText(/À surveiller/)).toBeNull();
  });
});
