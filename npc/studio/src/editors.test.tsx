// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import App from './App';
import { resetRouter } from './router';
import { browserStubs, mockApi } from './test/api';
import { answers } from './test/fixtures';

beforeAll(() => {
  browserStubs();
});
afterEach(cleanup);

const saved = { name: 'x', version: 5 };

describe('the editors', () => {
  beforeEach(() => resetRouter());

  it("saves a role's mind with its note, as a new version", async () => {
    resetRouter('#/roles/villager');
    const api = mockApi({ ...answers, 'PUT /api/content/minds/villager': saved });
    render(<App />);
    const about = (await screen.findAllByPlaceholderText('flâner'))[0];
    fireEvent.change(about, { target: { value: 'se nourrir' } });
    fireEvent.change(screen.getByRole('textbox', { name: 'Note pour cette version (facultatif)' }), { target: { value: 'plus gourmand' } });
    fireEvent.click(screen.getByRole('button', { name: 'Enregistrer' }));
    await screen.findByText(/Enregistré \(version 5\)/);
    const [put] = api.writes().filter((w) => w.call.startsWith('PUT'));
    expect(put.call).toBe('PUT /api/content/minds/villager');
    expect((put.body as { note: string }).note).toBe('plus gourmand');
    // Saved: leaving asks nothing.
    fireEvent.click(screen.getByRole('link', { name: 'Mes PNJ' }));
    await waitFor(() => expect(location.hash).toBe('#/npcs'));
    expect(screen.queryByRole('alertdialog')).toBeNull();
  });

  it("says why a dialogue's first line cannot be deleted, in a dialog", async () => {
    resetRouter('#/characters/canteen_keeper/dialogues/accueil');
    mockApi(answers);
    render(<App />);
    fireEvent.change(await screen.findByLabelText('Réplique'), { target: { value: 'accueil' } });
    fireEvent.click(await screen.findByRole('button', { name: 'Supprimer cette réplique' }));
    const told = screen.getByRole('alertdialog', { name: 'Impossible de supprimer cette réplique' });
    fireEvent.click(within(told).getByRole('button', { name: 'OK' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
  });

  it('adds a line after another, linked by a player answer', async () => {
    resetRouter('#/characters/canteen_keeper/dialogues/accueil');
    mockApi(answers);
    render(<App />);
    fireEvent.change(await screen.findByLabelText('Réplique'), { target: { value: 'boulot' } });
    fireEvent.click(await screen.findByRole('button', { name: '+ Réponse vers une nouvelle réplique' }));
    // The new line is selected, empty; the line before now answers towards it.
    expect(await screen.findByText('Le PNJ dit')).toBeTruthy();
    expect(screen.getAllByText('non enregistré').length).toBeGreaterThan(0); // the dialogue's, and its character's
    const picker = screen.getByLabelText('Réplique') as HTMLSelectElement;
    expect(picker.value).not.toBe('boulot');
    fireEvent.change(picker, { target: { value: 'boulot' } });
    expect(await screen.findAllByRole('button', { name: /Retirer cette réponse/ })).toHaveLength(1);
  });

  it("shows a character's versions on demand", async () => {
    resetRouter('#/characters/canteen_keeper');
    mockApi({ ...answers, 'GET /api/content/definitions/canteen_keeper/history': { items: [] } });
    render(<App />);
    const toggle = await screen.findByRole('button', { name: 'Versions' });
    expect(toggle.getAttribute('aria-expanded')).toBe('false');
    fireEvent.click(toggle);
    expect(await screen.findByText('Pas encore de version enregistrée.')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Masquer les versions' }).getAttribute('aria-expanded')).toBe('true');
  });

  it('undoes and redoes a change on the canvas, with the buttons and the keyboard', async () => {
    resetRouter('#/characters/canteen_keeper');
    mockApi(answers);
    render(<App />);
    fireEvent.click(await screen.findByRole('tab', { name: 'Dialogues' }));
    const canvas = await screen.findByRole('region', { name: 'accueil' });
    const inCanvas = within(canvas);
    await inCanvas.findByText('« Bonjour voyageur »');
    const undo = inCanvas.getByRole('button', { name: 'Annuler la dernière modification' }) as HTMLButtonElement;
    const redo = inCanvas.getByRole('button', { name: 'Rétablir la modification annulée' }) as HTMLButtonElement;
    expect(undo.disabled).toBe(true);
    // A new line: its panel opens.
    fireEvent.click(inCanvas.getAllByRole('button', { name: '+ Réplique' })[0]);
    await inCanvas.findByText('Le PNJ dit');
    expect(undo.disabled).toBe(false);
    expect(screen.getAllByText('non enregistré').length).toBeGreaterThan(0);
    // Taken back: the line is gone, and can be put back.
    fireEvent.click(undo);
    await waitFor(() => expect(inCanvas.queryByText('Le PNJ dit')).toBeNull());
    expect(redo.disabled).toBe(false);
    fireEvent.click(redo);
    await inCanvas.findByText('Le PNJ dit');
    // The keyboard does the same, outside the text fields.
    fireEvent.keyDown(document.body, { key: 'z', ctrlKey: true });
    await waitFor(() => expect(inCanvas.queryByText('Le PNJ dit')).toBeNull());
    fireEvent.keyDown(document.body, { key: 'y', ctrlKey: true });
    await inCanvas.findByText('Le PNJ dit');
  });
});
