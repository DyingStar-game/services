// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import App from '../App';
import { answers } from '../test/fixtures';
import { resetRouter } from '../router';
import { browserStubs, mockApi } from '../test/api';

const zoe = (answers['GET /api/npcs'] as { items: unknown[] }).items[0];
const task = {
  id: 7,
  npcId: 'a',
  kind: 'wait',
  params: { seconds: 30 },
  forceOnline: false,
  status: 'pending',
  error: null,
  createdBy: null,
  createdAt: '2026-11-29T10:00:00Z',
  startedAt: null,
  finishedAt: null,
};
const page = {
  ...answers,
  'GET /api/npcs/a': { ...(zoe as object), needs: { hunger: 40 }, mind: null, knowledge: { friends: [{ id: 'p1', name: 'Alice' }] }, affinity: { p1: { score: 42, gains: [[Math.floor(Date.now() / 1000) - 3600, 6], [Math.floor(Date.now() / 1000) - 90_000, 9]], talks: 8, tier_at: 0, primed: true }, p2zzzzzzzz: { score: -30, gains: [], talks: 1, tier_at: 0, primed: true } }, promises: [{ goal: 'meet', to: 'p1', to_name: 'Alice', place: { id: 'garage' }, until: 9999999999, not_before: Math.floor(Date.now() / 1000) + 3 * 86_400 }] },
  'GET /api/npcs/a/logs': (_: unknown, path: string) =>
    path.includes('since=3')
      ? { items: [], lastSeq: 3 }
      : {
          items: [
            { seq: 2, ts: '2026-11-29T10:00:00Z', level: 'INFO', target: 'npc', message: 'arrive au dépôt', fields: {} },
            { seq: 3, ts: '2026-11-29T10:00:01Z', level: 'WARN', target: 'npc', message: 'chemin bloqué', fields: { at: 'M1' } },
          ],
          lastSeq: 3,
        },
  'GET /api/npcs/a/tasks': { items: [task] },
  'GET /api/npcs/a/measures': { conversations: 3, players: 2, returning: 1, turns: 9, fallbacks: 1, averageSeconds: 40, days: 90, byVersion: [{ version: '2026-12-13.1/qwen/qwen3-4b', conversations: 3, turns: 9, fallbacks: 1 }] },
  'GET /api/task-kinds': { kinds: [], actions: ['take_a_walk'], actionConfigs: {} },
  'POST /api/npcs/a/tasks': { task: { ...task, id: 8, kind: 'run_action', params: { action: 'take_a_walk', duration_s: 300 } } },
  'DELETE /api/npcs/a/tasks/7': { task: { ...task, status: 'cancelled' } },
};

beforeAll(() => {
  browserStubs();
});
beforeEach(() => resetRouter('#/npcs/a'));
afterEach(cleanup);

describe("an NPC's page", () => {
  it('links to its moderation in the admin panel, when the client names one', async () => {
    mockApi({ ...page, 'GET /api/auth': { token: false, oidc: null, adminUrl: 'https://admin.example/' } });
    render(<App />);
    const link = await screen.findByRole('link', { name: /Modérer dans le panneau d’administration/ });
    expect(link.getAttribute('href')).toBe('https://admin.example/npcs/a?tab=moderation');
    expect(link.getAttribute('target')).toBe('_blank');
    expect(screen.getByRole('link', { name: /Panneau d’administration/ }).getAttribute('href')).toBe('https://admin.example/');
  });

  it('has no such link without a panel', async () => {
    mockApi({ ...page, 'GET /api/auth': { token: false, oidc: null, adminUrl: null } });
    render(<App />);
    await screen.findByRole('heading', { name: 'Zoé Vernier' });
    expect(screen.queryByRole('link', { name: /panneau d’administration/i })).toBeNull();
  });

  it('shows what it does and follows its log lines', async () => {
    mockApi(page);
    render(<App />);
    expect(await screen.findByRole('heading', { name: 'Zoé Vernier' })).toBeTruthy();
    expect(screen.getByText('se promène')).toBeTruthy();
    const lines = await screen.findByRole('list', { name: 'Journaux' });
    expect(within(lines).getByText(/chemin bloqué/)).toBeTruthy();
    expect(within(lines).getByText(/"at":"M1"/)).toBeTruthy();
  });

  it('shows what it feels for each player, by name when it knows them', async () => {
    mockApi(page);
    render(<App />);
    fireEvent.click(await screen.findByRole('tab', { name: 'Relations' }));
    await screen.findByText(/L'apprécie beaucoup/);
    const alice = screen.getAllByText('Alice')[0].closest('tr') as HTMLElement;
    expect(within(alice).getByText(/42/)).toBeTruthy();
    expect(within(alice).getByText(/L'apprécie beaucoup/)).toBeTruthy();
    expect(within(alice).getByText('6 / 10')).toBeTruthy();
    const other = screen.getByText('p2zzzzzz').closest('tr') as HTMLElement;
    expect(within(other).getByText(/Méfiant/)).toBeTruthy();
    expect(within(other).getByText('0 / 10')).toBeTruthy();
  });

  it('shows what it promised and when it will keep it', async () => {
    mockApi(page);
    render(<App />);
    fireEvent.click(await screen.findByRole('tab', { name: 'Relations' }));
    const row = (await screen.findByText('meet (garage)')).closest('tr') as HTMLElement;
    expect(within(row).getByText('Alice')).toBeTruthy();
    expect(within(row).getByText('dans 3 j')).toBeTruthy();
  });

  it('shows what its conversations show, by version', async () => {
    mockApi(page);
    render(<App />);
    fireEvent.click(await screen.findByRole('tab', { name: 'Mesures' }));
    await screen.findByText('2026-12-13.1/qwen/qwen3-4b');
    expect(screen.getByText('2 (1 revenus un autre jour)')).toBeTruthy();
    expect(screen.getByText('9 (1 sans réponse du modèle)')).toBeTruthy();
    expect(screen.getByText('40 s')).toBeTruthy();
  });

  it('gives a task, and cancels one after asking', async () => {
    const api = mockApi(page);
    render(<App />);
    fireEvent.click(await screen.findByRole('tab', { name: 'Tâches' }));
    expect(await screen.findByRole('cell', { name: 'Attendre 30 s' })).toBeTruthy();
    const form = screen.getByRole('form', { name: 'Nouvelle tâche' });
    fireEvent.change(within(form).getByLabelText('Tâche'), { target: { value: 'run_action' } });
    const give = within(form).getByRole('button', { name: 'Mettre la tâche en file' }) as HTMLButtonElement;
    expect(give.disabled).toBe(true);
    fireEvent.change(within(form).getByLabelText('Action'), { target: { value: 'take_a_walk' } });
    fireEvent.click(give);
    await screen.findByText('Tâche mise en file.');
    fireEvent.click(screen.getByRole('button', { name: 'Annuler la tâche' }));
    fireEvent.click(within(screen.getByRole('alertdialog', { name: 'Annuler cette tâche ?' })).getByRole('button', { name: 'Annuler la tâche' }));
    await waitFor(() =>
      expect(api.writes()).toEqual([
        { call: 'POST /api/npcs/a/tasks', body: { kind: 'run_action', params: { action: 'take_a_walk', duration_s: 300 }, forceOnline: false } },
        { call: 'DELETE /api/npcs/a/tasks/7', body: undefined },
      ]),
    );
  });

  it('moves between its tabs with the arrow keys', async () => {
    mockApi(page);
    render(<App />);
    const logs = await screen.findByRole('tab', { name: 'Journaux' });
    expect(logs.getAttribute('aria-selected')).toBe('true');
    fireEvent.keyDown(logs, { key: 'ArrowRight' });
    expect(screen.getByRole('tab', { name: 'Tâches' }).getAttribute('aria-selected')).toBe('true');
    expect(document.activeElement).toBe(screen.getByRole('tab', { name: 'Tâches' }));
  });

  it('says plainly when the NPC is not there', async () => {
    resetRouter('#/npcs/zzz');
    mockApi(answers);
    render(<App />);
    expect(await screen.findByRole('alert')).toHaveProperty('textContent', 'Introuvable : il a peut-être été supprimé entre-temps.');
  });
});
