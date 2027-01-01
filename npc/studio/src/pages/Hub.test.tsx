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

  it('deletes a character and its NPCs in one call', async () => {
    const api = mockApi({ ...answers, 'POST /api/characters/delete': { characters: 1, npcs: 1, failed: [] } });
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Supprimer Paul Roc' }));
    const ask = screen.getByRole('alertdialog', { name: 'Supprimer Paul Roc pour de bon ?' });
    fireEvent.change(within(ask).getByLabelText(/tapez « Paul Roc »/), { target: { value: 'Paul Roc' } });
    fireEvent.click(within(ask).getByRole('button', { name: 'Supprimer pour de bon' }));
    await waitFor(() => expect(api.writes()).toEqual([{ call: 'POST /api/characters/delete', body: { keys: ['garde'] } }]));
  });

  it('keeps the parleurs apart, all of a definition on one card', async () => {
    const parleur = (id: string, name: string, playing: boolean) => ({ id, name, profile: 'parleur', mayPlay: true, playing, paused: false, definition: 'parleur', definitionName: 'Parleur', citizen: false, post: null, role: null, status: null, goal: null, doing: null });
    const npcs = answers['GET /api/npcs'] as { items: unknown[] };
    mockApi({
      ...answers,
      'GET /api/npcs': { max: 10, items: [...npcs.items, parleur('c', 'Parleur A', true), parleur('d', 'Parleur B', false)] },
      'GET /api/definitions': { items: [{ key: 'garde', name: 'Paul Roc' }, { key: 'parleur', name: 'Parleur' }] },
      'GET /api/content/definitions': { items: [{ name: 'garde', own: { version: 1 } }, { name: 'parleur', own: { version: 1 } }] },
    });
    render(<App />);
    const list = await screen.findByRole('list', { name: 'Parleurs' });
    const card = within(list).getByRole('link', { name: 'Parleur' }).closest('li') as HTMLElement;
    expect(card.textContent).toContain('2 PNJ');
    expect(card.textContent).toContain('1 sur 2 en jeu');
    expect(within(card).getByRole('link', { name: 'Parleur B' })).toBeTruthy();
    fireEvent.change(screen.getByRole('combobox', { name: 'Filtrer : profil' }), { target: { value: 'character' } });
    expect(screen.queryByRole('list', { name: 'Parleurs' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Exporter les affichés (1)' })).toBeTruthy();
  });

  it('deletes all only once the words are typed, after a copy is taken', async () => {
    const api = mockApi({
      ...answers,
      'GET /api/backup': { formatVersion: 1, content: { definition: [{ name: 'garde', yaml: '' }] }, npcs: [] },
      'POST /api/characters/delete': { characters: 1, npcs: 2, failed: [] },
    });
    URL.createObjectURL = () => 'blob:x';
    URL.revokeObjectURL = () => {};
    render(<App />);
    await screen.findByRole('link', { name: 'Paul Roc' });
    fireEvent.click(screen.getByRole('button', { name: 'Tout supprimer…' }));
    const ask = screen.getByRole('alertdialog', { name: 'Supprimer tous les PNJ pour de bon ?' });
    fireEvent.change(within(ask).getByRole('textbox'), { target: { value: 'TOUT SUPPRIMER' } });
    fireEvent.click(within(ask).getByRole('button', { name: 'Supprimer pour de bon' }));
    await waitFor(() => expect(api.writes()).toEqual([{ call: 'POST /api/characters/delete', body: { everything: true } }]));
    expect(api.calls.some((c) => c.path === '/api/backup?memories=false')).toBe(true);
  });

  it('imports a file of NPCs after asking, without anyone’s memories', async () => {
    const api = mockApi({ ...answers, 'POST /api/backup/restore': { restored: 2, npcsRemembered: 0, skipped: [] } });
    render(<App />);
    const input = await screen.findByLabelText('Importer des PNJ…', { selector: 'input' });
    const file = new File([''], 'pnj.json');
    file.text = async () => JSON.stringify({ formatVersion: 1, content: { definition: [] }, npcs: [{ npc: 'x' }] });
    fireEvent.change(input, { target: { files: [file] } });
    fireEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Importer des PNJ…' }));
    await waitFor(() => expect(api.writes()).toEqual([{ call: 'POST /api/backup/restore', body: { formatVersion: 1, content: { definition: [] }, npcs: [] } }]));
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

  it('deletes the old paused NPCs batch after batch, even with no character', async () => {
    const npcs = answers['GET /api/npcs'] as { items: Record<string, unknown>[] };
    let left = 2;
    const api = mockApi({
      ...answers,
      'GET /api/npcs': { max: 10, items: [{ ...npcs.items[0], paused: true }] },
      'POST /api/npcs/clear-old': () => ({ released: 1, remaining: --left, failed: [] }),
    });
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Supprimer les anciens PNJ désactivés (1)…' }));
    const ask = screen.getByRole('alertdialog');
    fireEvent.change(within(ask).getByRole('textbox'), { target: { value: 'TOUT SUPPRIMER' } });
    fireEvent.click(within(ask).getByRole('button', { name: 'Supprimer pour de bon' }));
    expect(await screen.findByText('2 anciens PNJ supprimés.')).toBeTruthy();
    expect(api.writes()).toHaveLength(2);
  });
});
