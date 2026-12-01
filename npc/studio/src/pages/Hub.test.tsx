// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import App from '../App';
import { answers } from '../test/fixtures';
import { resetRouter } from '../router';
import { browserStubs, mockApi } from '../test/api';

beforeAll(() => {
  browserStubs();
});
beforeEach(() => resetRouter());
afterEach(cleanup);

describe('my NPCs', () => {
  it('deletes an NPC for good only once its name is typed back', async () => {
    const api = mockApi({ ...answers, 'DELETE /api/npcs/a': null });
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Supprimer Zoé Vernier' }));
    const ask = screen.getByRole('alertdialog', { name: 'Supprimer Zoé Vernier pour de bon ?' });
    expect(ask.textContent).toContain('sa mémoire');
    const confirm = within(ask).getByRole('button', { name: 'Supprimer pour de bon' }) as HTMLButtonElement;
    // The name to type has the focus; the button stays off until it matches.
    expect(document.activeElement).toBe(within(ask).getByRole('textbox'));
    expect(confirm.disabled).toBe(true);
    fireEvent.change(within(ask).getByLabelText(/tapez « Zoé Vernier »/), { target: { value: 'Zoé' } });
    expect(confirm.disabled).toBe(true);
    fireEvent.change(within(ask).getByLabelText(/tapez « Zoé Vernier »/), { target: { value: 'Zoé Vernier' } });
    fireEvent.click(confirm);
    await waitFor(() => expect(api.writes()).toEqual([{ call: 'DELETE /api/npcs/a', body: undefined }]));
    expect(await screen.findByText('Zoé Vernier a été supprimé.')).toBeTruthy();
  });

  it('closes the question on Escape without deleting', async () => {
    const api = mockApi(answers);
    render(<App />);
    const asker = await screen.findByRole('button', { name: 'Supprimer Paul Roc' });
    asker.focus();
    fireEvent.click(asker);
    fireEvent.keyDown(screen.getByRole('alertdialog'), { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(api.writes()).toEqual([]);
    // The focus is back on the button that asked.
    expect(document.activeElement).toBe(asker);
  });

  it('shows each character as its NPC, and opens it', async () => {
    mockApi(answers);
    render(<App />);
    // Paul Roc is a character and its NPC: one card, its name leads to the character.
    const link = await screen.findByRole('link', { name: 'Paul Roc' });
    expect(link.getAttribute('href')).toBe('#/characters/garde');
    const card = link.closest('li') as HTMLElement;
    expect(within(card).getByText('désactivé')).toBeTruthy();
    fireEvent.click(within(card).getByRole('button', { name: 'Modifier Paul Roc' }));
    await waitFor(() => expect(location.hash).toBe('#/characters/garde'));
  });

  it('deletes a character and its NPC together', async () => {
    const api = mockApi({ ...answers, 'DELETE /api/content/definitions/garde': null, 'DELETE /api/npcs/b': null });
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Supprimer Paul Roc' }));
    const ask = screen.getByRole('alertdialog', { name: 'Supprimer Paul Roc pour de bon ?' });
    fireEvent.change(within(ask).getByLabelText(/tapez « Paul Roc »/), { target: { value: 'Paul Roc' } });
    fireEvent.click(within(ask).getByRole('button', { name: 'Supprimer pour de bon' }));
    // The character first, or the client would make its NPC again.
    await waitFor(() =>
      expect(api.writes().map((w) => w.call)).toEqual(['DELETE /api/content/definitions/garde', 'DELETE /api/npcs/b']),
    );
  });

  it('makes a new NPC from a template and its name, nothing else to fill', async () => {
    mockApi(answers);
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Nouveau PNJ' }));
    const form = await screen.findByRole('form', { name: 'Nouveau PNJ' });
    expect(within(form).queryByLabelText('Prénom')).toBeNull();
    expect(within(form).getByLabelText('Son nom en jeu')).toBeTruthy();
  });

  it('opens an NPC from its name', async () => {
    mockApi(answers);
    render(<App />);
    fireEvent.click(await screen.findByRole('link', { name: 'Zoé Vernier' }));
    await waitFor(() => expect(location.hash).toBe('#/npcs/a'));
  });

  it("refuses a name another NPC of the game has, as the gateway says", async () => {
    const api = mockApi({ ...answers, 'GET /api/names/check': { free: false, reason: 'taken' } });
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Nouveau PNJ' }));
    const form = await screen.findByRole('form', { name: 'Nouveau PNJ' });
    fireEvent.change(within(form).getByLabelText('Son nom en jeu'), { target: { value: 'Omer Boutin' } });
    fireEvent.click(within(form).getByRole('button', { name: 'Suivant' }));
    expect((await within(form).findByRole('alert')).textContent).toMatch(/Un PNJ du jeu s’appelle déjà « Omer Boutin »/);
    expect(api.writes()).toEqual([]);
  });

  it('asks for a first and a last name', async () => {
    mockApi({ ...answers, 'GET /api/names/check': { free: false, reason: 'invalid' } });
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Nouveau PNJ' }));
    const form = await screen.findByRole('form', { name: 'Nouveau PNJ' });
    fireEvent.change(within(form).getByLabelText('Son nom en jeu'), { target: { value: 'Hugo' } });
    fireEvent.click(within(form).getByRole('button', { name: 'Suivant' }));
    expect((await within(form).findByRole('alert')).textContent).toMatch(/un prénom et un nom/);
  });

  it('finds an NPC among many by a word, and by what it does now', async () => {
    mockApi(answers);
    render(<App />);
    await screen.findByText('Zoé Vernier');
    const box = screen.getByRole('searchbox', { name: 'Chercher un PNJ' });
    // A word, with or without its accents.
    fireEvent.change(box, { target: { value: 'zoe' } });
    expect(screen.queryByText('Paul Roc')).toBeNull();
    expect(screen.getByText('Zoé Vernier')).toBeTruthy();
    expect(screen.getByText('1 sur 2')).toBeTruthy();
    fireEvent.change(box, { target: { value: 'personne' } });
    expect(screen.getByText('Aucun PNJ ne correspond.')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'Tout afficher' }));
    // What it does now: Paul Roc is off.
    fireEvent.change(screen.getByRole('combobox', { name: 'Filtrer : actifs ou désactivés' }), { target: { value: 'off' } });
    expect(screen.getByText('Paul Roc')).toBeTruthy();
    expect(screen.queryByText('Zoé Vernier')).toBeNull();
  });
});
