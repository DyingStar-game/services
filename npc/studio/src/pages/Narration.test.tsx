// @vitest-environment jsdom
// The narration's pages: what a narrator may do, what a lead publishes, and the portraits of the notables.
import { afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import App from '../App';
import { resetRouter } from '../router';
import { browserStubs, json, mockApi } from '../test/api';
import { answers } from '../test/fixtures';
import { heldBy } from './Portraits';
import type { Npc } from '../api';

beforeAll(() => {
  browserStubs();
});
beforeEach(() => resetRouter());
afterEach(() => {
  cleanup();
  sessionStorage.clear();
});

const rights = (over: object) => ({ name: 'nadia', narrates: true, publishes: false, oversees: false, manages: false, ...over });
const signedIn = (r: object) => ({
  ...answers,
  'GET /api/auth': { oidc: { url: 'http://kc', realm: 'r', clientId: 'c' } },
  'GET /api/status': { ...(answers['GET /api/status'] as object), rights: r },
});
const lars = { id: 'n', name: 'Lars Ahmadi', post: { title: 'Greffier', at: 'M0001' } } as Npc;
const lea = {
  format_version: 1,
  name: 'Léa Morel',
  action_profile: ['llm_turn'],
  llm: { persona: 'Docker', tools: ['say'] },
  backstage: { secrets: 'Elle a saboté le puits.' },
};
const waiting = (over: object = {}) => ({
  kind: 'definition', name: 'lea', author: 'nadia', note: null, at: '2026-12-27T10:00:00Z', comment: null, yaml: 'name: Léa\n', inUse: null, outdated: false, ...over,
});

describe('a narrator', () => {
  const as = (more: object = {}) =>
    mockApi({
      ...signedIn(rights({})),
      'GET /api/content/definitions': { items: [{ name: 'lea', template: false, own: { version: 0, at: '2026-12-27T10:00:00Z' }, usedBy: [], proposed: true }] },
      'GET /api/content/definitions/lea': { kind: 'definition', name: 'lea', from: 'own', version: null, template: false, yaml: '', form: lea, proposal: { comment: 'Trop long' } },
      ...more,
    });

  it('finds what they propose among the NPCs, and none of the buttons they are refused', async () => {
    as();
    render(<App />);
    await screen.findByRole('link', { name: 'Léa Morel' });
    expect(screen.getByText('proposé')).toBeTruthy();
    expect(screen.queryByRole('link', { name: 'Réglages' })).toBeNull();
    expect(screen.queryByRole('button', { name: /Supprimer|Désactiver|Activer/ })).toBeNull();
  });

  it('writes a dodge and a secret, and proposes', async () => {
    resetRouter('#/characters/lea');
    const { writes } = as({ 'PUT /api/content/definitions/lea': { name: 'lea', version: 0, proposed: true } });
    render(<App />);
    await screen.findByText('À revoir : Trop long');
    const propose = () => screen.getByRole('button', { name: 'Proposer' }) as HTMLButtonElement;
    fireEvent.click(screen.getByRole('button', { name: "+ Un sujet qu'il esquive" }));
    expect(propose().disabled).toBe(true); // no words, no answer
    fireEvent.change(screen.getByLabelText('Quand on lui parle de'), { target: { value: 'puits 7, sabotage' } });
    fireEvent.change(screen.getByLabelText('Il répond'), { target: { value: 'Connais pas.' } });
    expect((screen.getByLabelText('Ses secrets') as HTMLTextAreaElement).value).toContain('saboté');
    fireEvent.click(propose());
    await screen.findByText(/un responsable de la narration le relira/);
    const sent = writes().find((w) => w.call.startsWith('PUT'))!.body as { form: typeof lea & { dodges: unknown } };
    expect(sent.form.dodges).toEqual([{ about: ['puits 7', 'sabotage'], say: 'Connais pas.' }]);
    expect(sent.form.backstage.secrets).toContain('saboté');
  });
});

describe('a narration lead', () => {
  it('publishes a character with its dialogue, told when one is refused', async () => {
    resetRouter('#/proposals');
    const { writes } = mockApi({
      ...signedIn(rights({ name: 'line', publishes: true })),
      'GET /api/proposals': { items: [waiting(), waiting({ kind: 'dialogue', name: 'puits' })] },
      'POST /api/proposals/publish': { published: [{ kind: 'dialogue', name: 'puits', version: 1 }], refused: [{ kind: 'definition', name: 'lea', why: 'boom' }] },
    });
    render(<App />);
    fireEvent.click(await screen.findByRole('checkbox', { name: 'nadia' }));
    fireEvent.click(screen.getByRole('button', { name: 'Publier (2)' }));
    await screen.findByText(/Publié : 1. Refusé : lea : .*boom/);
    expect(writes().at(-1)!.body).toEqual({
      items: [{ kind: 'definition', name: 'lea', author: 'nadia' }, { kind: 'dialogue', name: 'puits', author: 'nadia' }],
      over: false,
    });
  });

  it('is asked before publishing over a newer version', async () => {
    resetRouter('#/proposals');
    const { writes } = mockApi({ ...signedIn(rights({ publishes: true })), 'GET /api/proposals': { items: [waiting({ outdated: true, inUse: 'name: Zoé\n' })] } });
    render(<App />);
    fireEvent.click(await screen.findByRole('checkbox', { name: 'Personnage · lea' }));
    fireEvent.click(screen.getByRole('button', { name: 'Publier (1)' }));
    await screen.findByText(/Publier par-dessus une version plus récente/);
    expect(writes().filter((w) => w.call.includes('publish'))).toEqual([]);
  });
});

describe('the portraits', () => {
  it('says who holds the office now, whatever the accents and the case', () => {
    expect(heldBy({ title: 'greffier' }, [lars])).toEqual([lars]);
    expect(heldBy({ title: 'Greffier', at: 'M0002' }, [lars])).toEqual([]);
    expect(heldBy({ person: 'lars ahmadi' }, [{ ...lars, post: null }])).toHaveLength(1);
  });

  it('are written for an office of the game', async () => {
    resetRouter('#/portraits');
    let kept: unknown = null;
    const { writes } = mockApi({
      ...answers,
      'GET /api/npcs': { max: 5, items: [lars] },
      'GET /api/content/portraits': { items: [] },
      'PUT /api/content/portraits/greffier_m0001': (b: unknown) => ((kept = (b as { form: unknown }).form), { name: 'greffier_m0001', version: 1 }),
      'GET /api/content/portraits/greffier_m0001': () =>
        kept ? { kind: 'portrait', name: 'greffier_m0001', from: 'own', version: 1, template: false, yaml: '', form: kept } : json({ error: 'NOT_FOUND', message: 'none' }, 404),
    });
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: '+ Nouveau portrait' }));
    fireEvent.change(screen.getByLabelText('Fonction'), { target: { value: 'Greffier' } });
    fireEvent.change(screen.getByLabelText('Entreprise ou village'), { target: { value: 'M0001' } });
    fireEvent.click(screen.getByRole('button', { name: 'Créer' }));
    await screen.findByText('En ce moment : Lars Ahmadi');
    fireEvent.change(screen.getByRole('textbox', { name: 'Qui il est' }), { target: { value: 'Tu ne souris jamais.' } });
    fireEvent.click(screen.getByRole('button', { name: 'Enregistrer' }));
    await screen.findByText(/pris à la prochaine rencontre/);
    await waitFor(() => expect(writes().at(-1)!.body).toMatchObject({ base: 1, form: { of: { title: 'Greffier', at: 'M0001' }, told: 'Tu ne souris jamais.' } }));
  });
});
