// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import App from './App';
import { resetRouter } from './router';
import { browserStubs, mockApi } from './test/api';
import { answers } from './test/fixtures';

beforeAll(() => {
  browserStubs();
});
beforeEach(() => {
  resetRouter();
  mockApi(answers);
});
afterEach(cleanup);

const go = (name: string) => fireEvent.click(screen.getByRole('link', { name }));

describe('the studio', () => {
  it('shows its NPCs in plain words', async () => {
    render(<App />);
    await screen.findByText('Zoé Vernier');
    expect(screen.getAllByText('villageois').length).toBeGreaterThan(0); // its tag, and the role filter
    expect(screen.getByText(/se promène/)).toBeTruthy();
    expect(screen.getByText(/envie : flâner/)).toBeTruthy();
    expect(screen.getByText('désactivé')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Activer Paul Roc' })).toBeTruthy();
    await waitFor(() => expect(screen.getByText('Connecté au jeu')).toBeTruthy());
    // The section shown is marked as such.
    expect(screen.getByRole('link', { name: 'Mes PNJ' }).getAttribute('aria-current')).toBe('page');
  });

  it("shows a character's dialogue on its canvas, in its Dialogues tab", async () => {
    resetRouter('#/characters/canteen_keeper');
    render(<App />);
    fireEvent.click(await screen.findByRole('tab', { name: 'Dialogues' }));
    // No link to follow: its first dialogue is on the canvas, in the tab.
    const canvas = await screen.findByRole('region', { name: 'accueil' });
    expect(location.hash).toBe('#/characters/canteen_keeper');
    expect(screen.getByRole('button', { name: 'accueil' }).getAttribute('aria-pressed')).toBe('true');
    const inCanvas = within(canvas);
    await inCanvas.findByText('« Bonjour voyageur »');
    expect(inCanvas.getByText('« Va voir le chef. »')).toBeTruthy();
    expect(inCanvas.getByText('Le dialogue s’ouvre quand le joueur dit')).toBeTruthy();
    // One Save for the character and its dialogue: none of the dialogue's own.
    expect(inCanvas.queryByRole('button', { name: 'Enregistrer' })).toBeNull();
    const save = () => screen.getByRole('button', { name: 'Enregistrer' }) as HTMLButtonElement;
    expect(save().disabled).toBe(true);
    fireEvent.click(inCanvas.getAllByRole('button', { name: '+ Réplique' })[0]);
    await inCanvas.findByText('Le PNJ dit');
    // Its tab says it is not saved, the one Save is on; an empty line keeps it from saving.
    expect(screen.getByRole('tab', { name: 'Dialogues ●' })).toBeTruthy();
    expect(save().disabled).toBe(false);
    fireEvent.click(save());
    await screen.findByText(/Le dialogue ouvert n’est pas valide/);
    expect(inCanvas.getAllByText(/Cette réplique est vide/).length).toBeGreaterThan(0);
    // Leaving the tab with that line unsaved asks first.
    fireEvent.click(screen.getByRole('tab', { name: 'Qui et sa personnalité' }));
    await screen.findByText('Quitter sans enregistrer ?');
  });

  it("a dialogue's address opens its character on that dialogue's canvas", async () => {
    resetRouter('#/characters/canteen_keeper/dialogues/accueil');
    render(<App />);
    const canvas = await screen.findByRole('region', { name: 'accueil' });
    await within(canvas).findByText('« Bonjour voyageur »');
    expect(screen.getByRole('tab', { name: 'Dialogues' }).getAttribute('aria-selected')).toBe('true');
  });

  it("edits a role's mind and its bench tells which goal wins and the plan", async () => {
    resetRouter('#/roles/villager');
    render(<App />);
    await screen.findByText('Il choisit : bavarder');
    expect(screen.getByText('marcher jusqu’à depot')).toBeTruthy();
    expect(screen.getByText(/Cet esprit est un modèle/)).toBeTruthy();
    // A goal's motivation, with its curve.
    expect(screen.getAllByRole('img', { name: 'courbe' }).length).toBeGreaterThan(0);
    const about = screen.getAllByPlaceholderText('flâner')[0] as HTMLInputElement;
    fireEvent.change(about, { target: { value: 'causer' } });
    expect((screen.getByRole('button', { name: 'Enregistrer' }) as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(screen.getByRole('tab', { name: 'Tâches' }));
    expect(await screen.findAllByText(/Une tâche dit comment atteindre un but/)).toBeTruthy();
    // A rule: when → if → then.
    expect(screen.getByText(/Règle « saluer les joueurs »/)).toBeTruthy();
    fireEvent.click(screen.getByRole('tab', { name: 'Règles' }));
    fireEvent.click(screen.getByRole('button', { name: '+ Règle' }));
    expect(await screen.findByText('Quand')).toBeTruthy();
    expect(screen.getByText('Alors')).toBeTruthy();
    expect((screen.getByDisplayValue('Bonjour !') as HTMLInputElement).value).toBe('Bonjour !');
  });

  it('describes a character: its personality, then its places and days', async () => {
    resetRouter('#/characters/canteen_keeper');
    render(<App />);
    expect(await screen.findByDisplayValue('Cantinière du village')).toBeTruthy();
    // Its name in game is its NPC's, fixed.
    expect(screen.getByText(/unique dans tout le jeu/)).toBeTruthy();
    fireEvent.click(screen.getByRole('tab', { name: 'Sa journée' }));
    expect(screen.getByText('aller au travail')).toBeTruthy();
    // Its day: 25 hours, a click changes one.
    const work = screen.getAllByTitle(/^6 h : travail$/)[0];
    fireEvent.click(work);
    expect(screen.getAllByTitle(/^6 h : /)[0].getAttribute('title')).not.toBe('6 h : travail');
    expect((screen.getByRole('button', { name: 'Enregistrer' }) as HTMLButtonElement).disabled).toBe(false);
  });

  it('asks before leaving an editor with unsaved changes, and stays when told so', async () => {
    resetRouter('#/characters/canteen_keeper');
    render(<App />);
    fireEvent.click(await screen.findByRole('tab', { name: 'Sa journée' }));
    fireEvent.click(await screen.findAllByTitle(/^6 h : travail$/).then((c) => c[0]));
    go('Mes PNJ');
    const ask = await screen.findByRole('alertdialog', { name: 'Quitter sans enregistrer ?' });
    fireEvent.click(within(ask).getByRole('button', { name: 'Annuler' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(location.hash).toBe('#/characters/canteen_keeper');
    expect(screen.getByText('non enregistré')).toBeTruthy();
    go('Mes PNJ');
    fireEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Quitter' }));
    expect(await screen.findByRole('heading', { name: 'Mes PNJ' })).toBeTruthy();
    expect(location.hash).toBe('#/npcs');
  });

  it('asks for its token when the client wants one, and keeps it for the tab only', async () => {
    mockApi({ 'GET /api/status': new Response(null, { status: 401 }) });
    render(<App />);
    const field = await screen.findByLabelText('Jeton');
    fireEvent.change(field, { target: { value: 'un-jeton-assez-long' } });
    const reload = vi.fn();
    vi.stubGlobal('location', { ...location, reload });
    fireEvent.click(screen.getByRole('button', { name: 'Ouvrir' }));
    expect(sessionStorage.getItem('npc-studio-token')).toBe('un-jeton-assez-long');
    expect(localStorage.getItem('npc-studio-token')).toBeNull();
    vi.unstubAllGlobals();
    sessionStorage.clear();
  });
});
