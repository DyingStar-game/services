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

  it('opens the character an NPC is played on', async () => {
    mockApi(answers);
    render(<App />);
    // Paul Roc is its NPC's name and its character's: the tag leads to the character.
    const links = await screen.findAllByRole('link', { name: 'Paul Roc' });
    const tag = links.find((l) => l.getAttribute('href') === '#/characters/garde');
    expect(tag?.getAttribute('title')).toBe('Ouvrir son personnage');
  });

  it('opens an NPC from its name', async () => {
    mockApi(answers);
    render(<App />);
    fireEvent.click(await screen.findByRole('link', { name: 'Zoé Vernier' }));
    await waitFor(() => expect(location.hash).toBe('#/npcs/a'));
  });
});
