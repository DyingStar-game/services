// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import App from '../App';
import { resetRouter } from '../router';
import { browserStubs, mockApi } from '../test/api';
import { answers } from '../test/fixtures';

beforeAll(() => {
  browserStubs();
});
beforeEach(() => resetRouter('#/minds'));
afterEach(cleanup);

describe('a library of behaviours', () => {
  it('names a new one in a dialog that says what a name may be, then opens it', async () => {
    mockApi(answers);
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Nouveau' }));
    const ask = screen.getByRole('dialog', { name: 'Nouveau : quel nom ?' });
    const field = within(ask).getByRole('textbox');
    const ok = within(ask).getByRole('button', { name: 'Continuer' }) as HTMLButtonElement;
    fireEvent.change(field, { target: { value: 'mon esprit' } });
    expect(within(ask).getByRole('alert').textContent).toMatch(/non permis/);
    expect(ok.disabled).toBe(true);
    fireEvent.change(field, { target: { value: 'villager' } });
    expect(within(ask).getByRole('alert').textContent).toBe('Ce nom est déjà pris.');
    fireEvent.change(field, { target: { value: 'garde_nuit' } });
    fireEvent.click(ok);
    await waitFor(() => expect(location.hash).toBe('#/minds/garde_nuit'));
    // Not saved yet: it opens on its blank form.
    expect(await screen.findByText('non enregistré')).toBeTruthy();
  });

  it('takes a template back after asking', async () => {
    const api = mockApi({
      ...answers,
      'GET /api/content/minds': { items: [{ name: 'villager', template: true, own: { version: 3, at: '2026-11-29T08:00:00Z' }, usedBy: [] }] },
      'DELETE /api/content/minds/villager': null,
    });
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Revenir au modèle : villager' }));
    const ask = screen.getByRole('alertdialog', { name: 'Revenir au modèle « villager » ?' });
    fireEvent.click(within(ask).getByRole('button', { name: 'Revenir au modèle' }));
    await waitFor(() => expect(api.writes()).toEqual([{ call: 'DELETE /api/content/minds/villager', body: undefined }]));
    expect(await screen.findByText('« villager » est revenu au modèle.')).toBeTruthy();
  });
});
