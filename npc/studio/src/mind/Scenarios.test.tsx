// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { Scenarios } from './Scenarios';
import { blankMind } from './model';
import { browserStubs, mockApi } from '../test/api';

beforeAll(() => browserStubs());
beforeEach(() => localStorage.clear());
afterEach(cleanup);

describe('kept situations', () => {
  it('keeps a situation under a name and replays it against an earlier version', async () => {
    // The earlier version chooses to wander, the mind now chooses to chat.
    mockApi({
      'GET /api/content/minds/villager/history': { items: [{ version: 2, at: '2026-12-01T08:00:00Z', note: null, deleted: false }] },
      'GET /api/content/minds/villager?version=2': { kind: 'mind', name: 'villager', from: 'own', version: 2, template: false, yaml: '', form: { ...blankMind(), old: true } },
      'POST /api/minds/try': (body: unknown) => ({ rules: [], goals: [], winner: (body as { form: { old?: boolean } }).form.old ? 'wander' : 'chat', plan: null, inputs: {} }),
    });
    const loaded: unknown[] = [];
    render(<Scenarios mind="villager" m={blankMind()} current={{ set: { 'need.social': 10 } }} onLoad={(s) => loaded.push(s)} />);
    fireEvent.click(screen.getByText(/Situations gardées \(0\)/));
    fireEvent.change(screen.getByLabelText('Nom de la situation'), { target: { value: 'seul et triste' } });
    fireEvent.click(screen.getByRole('button', { name: 'Garder celle-ci' }));
    expect(JSON.parse(localStorage.getItem('studio.scenarios.villager')!)).toEqual([{ name: 'seul et triste', situation: { set: { 'need.social': 10 } } }]);
    fireEvent.click(screen.getByRole('button', { name: 'seul et triste' }));
    expect(loaded).toEqual([{ set: { 'need.social': 10 } }]);
    fireEvent.click(screen.getByRole('button', { name: 'Comparer à une version…' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Rejouer' }));
    const table = await screen.findByRole('table', { name: 'Résultat de la comparaison' });
    await waitFor(() => expect(table.textContent).toContain('seul et triste'));
    expect(table.textContent).toContain('≠');
  });
});
