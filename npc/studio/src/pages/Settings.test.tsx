// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import App from '../App';
import { resetRouter } from '../router';
import { browserStubs, json, mockApi } from '../test/api';
import { answers } from '../test/fixtures';

const view = (over: Record<string, unknown> = {}) => ({
  set: { enabled: null, baseUrl: null, apiKeySet: false, model: null, timeoutMs: null, maxConcurrency: null, providers: {}, modelTiers: {}, ...over },
  environment: { enabled: false, baseUrl: 'http://localhost:11434/v1', apiKeySet: false, model: 'qwen', timeoutMs: 6000, maxConcurrency: 1, providers: {}, modelTiers: {} },
  inForce: { enabled: false, model: 'qwen' },
});

beforeAll(() => browserStubs());
beforeEach(() => resetRouter('#/settings'));
afterEach(cleanup);

describe('settings', () => {
  it('measures how fast the model answers and says it in the words of a conversation', async () => {
    mockApi({
      ...answers,
      'GET /api/settings/llm': view(),
      'POST /api/settings/llm/speed': { model: 'qwen/qwen3-4b', latencyMs: 350, firstCallMs: 900, tokens: 20, tokensPerSecond: 57.1, repliesPerMinute: 171, suggestedFree: 8, verdict: 'fast' },
    });
    render(<App />);
    await screen.findByText(/vos PNJ parlent sans modèle/);
    fireEvent.click(screen.getByRole('button', { name: 'Mesurer la vitesse' }));
    await screen.findByText(/une réplique en 350 ms \(57.1 jetons\/s\), environ 171 par minute\. Fluide/);
  });

  it('sets the language model over the environment, tests it, and never shows a key back', async () => {
    const api = mockApi({
      ...answers,
      'GET /api/settings/llm': view(),
      'POST /api/settings/llm/test': { ok: true, models: ['qwen/qwen3-4b', 'llama'] },
      'PUT /api/settings/llm': { ...view({ enabled: true, baseUrl: 'http://localhost:1234/v1', apiKeySet: true, model: 'qwen/qwen3-4b' }), inForce: { enabled: true, model: 'qwen/qwen3-4b' } },
    });
    render(<App />);
    await screen.findByText(/vos PNJ parlent sans modèle/);
    // The environment's values, in grey under empty fields.
    expect((screen.getByLabelText('Adresse du serveur (se termine par /v1)') as HTMLInputElement).placeholder).toBe('http://localhost:11434/v1');
    fireEvent.click(screen.getByLabelText('Mes PNJ parlent avec un modèle de langage'));
    fireEvent.click(screen.getByRole('button', { name: 'LM Studio' }));
    fireEvent.change(screen.getByLabelText(/Clé d’API/), { target: { value: 'sk-secret' } });
    fireEvent.click(screen.getByRole('button', { name: 'Tester la connexion' }));
    await screen.findByText(/2 modèle\(s\) disponible\(s\)/);
    fireEvent.change(screen.getByLabelText('Modèle'), { target: { value: 'qwen/qwen3-4b' } });
    fireEvent.click(screen.getByRole('button', { name: 'Enregistrer' }));
    await screen.findByText(/vos PNJ reprennent avec « qwen\/qwen3-4b »/);
    const put = api.writes().find((w) => w.call === 'PUT /api/settings/llm')!;
    expect(put.body).toMatchObject({ enabled: true, baseUrl: 'http://localhost:1234/v1', apiKey: 'sk-secret', model: 'qwen/qwen3-4b' });
    // Kept: the field is empty again, the key only said kept.
    await waitFor(() => expect((screen.getByLabelText(/Clé d’API/) as HTMLInputElement).value).toBe(''));
    expect(screen.getByText('clé enregistrée')).toBeTruthy();
  });
});

describe('signing in and the connection', () => {
  const issuer = 'http://auth.example/realms/dyingstar';
  /** A client asking staff to sign in with Keycloak; `signedIn`: whether its API takes the call. */
  const withKeycloak = (extra: Record<string, unknown> = {}) =>
    mockApi({
      ...answers,
      'GET /api/auth': { token: true, oidc: { issuer, clientId: 'npc-studio' } },
      'GET /api/status': (_: unknown) => json({ error: 'UNAUTHORIZED', message: 'no' }, 401),
      ...extra,
    });
  /** The page's address, and where it sends the browser. */
  const at = (search = '') => {
    const assign = vi.fn();
    vi.stubGlobal('location', { ...location, assign, search, origin: 'http://localhost:9500', pathname: '/', hash: '#/npcs' });
    return assign;
  };
  const leave = () => {
    vi.unstubAllGlobals();
    browserStubs();
    sessionStorage.clear();
  };

  it('signs in without a word when Keycloak already knows the person (from the admin panel)', async () => {
    sessionStorage.clear();
    withKeycloak();
    const assign = at();
    render(<App />);
    // No button: off to Keycloak at once, asking it to show nothing.
    await waitFor(() => expect(assign).toHaveBeenCalled());
    expect(screen.getByText('Connexion avec votre compte DyingStar…')).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Se connecter avec mon compte DyingStar' })).toBeNull();
    const url = new URL(assign.mock.calls[0][0]);
    expect(url.origin + url.pathname).toBe(`${issuer}/protocol/openid-connect/auth`);
    expect(url.searchParams.get('prompt')).toBe('none');
    expect(url.searchParams.get('client_id')).toBe('npc-studio');
    expect(url.searchParams.get('code_challenge_method')).toBe('S256');
    leave();
  });

  it('back with a code: signed in, the API called with its token', async () => {
    sessionStorage.clear();
    sessionStorage.setItem('studio.oidc.flow', JSON.stringify({ verifier: 'v', state: 's1', hash: '#/npcs' }));
    sessionStorage.setItem('studio.oidc.silent', '1');
    const api = withKeycloak({
      [`POST ${issuer}/protocol/openid-connect/token`]: { access_token: 'staff-token', refresh_token: 'r', expires_in: 300 },
      'GET /api/status': answers['GET /api/status'],
    });
    at('?code=abc&state=s1');
    render(<App />);
    await screen.findByRole('button', { name: 'Se déconnecter' });
    expect(api.calls.find((c) => c.path === '/api/status')?.auth).toBe('Bearer staff-token');
    // Signed in: a later expiry may try silently again.
    expect(sessionStorage.getItem('studio.oidc.silent')).toBeNull();
    leave();
  });

  it('back from a silent attempt without a session: the button, never a loop', async () => {
    sessionStorage.clear();
    sessionStorage.setItem('studio.oidc.flow', JSON.stringify({ verifier: 'v', state: 's1', hash: '#/npcs' }));
    sessionStorage.setItem('studio.oidc.silent', '1');
    withKeycloak();
    const assign = at('?error=login_required&state=s1');
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Se connecter avec mon compte DyingStar' }));
    await waitFor(() => expect(assign).toHaveBeenCalledTimes(1));
    // Keycloak's sign-in page this time.
    expect(new URL(assign.mock.calls[0][0]).searchParams.get('prompt')).toBeNull();
    leave();
  });

  it('signs in from an http page too, where the browser has no crypto.subtle', async () => {
    mockApi({
      ...answers,
      'GET /api/auth': { token: true, oidc: { issuer: 'http://auth.example/realms/dyingstar', clientId: 'npc-studio' } },
      'GET /api/status': () => json({ error: 'UNAUTHORIZED', message: 'no' }, 401),
    });
    const real = globalThis.crypto;
    vi.stubGlobal('crypto', { getRandomValues: (a: Uint8Array) => real.getRandomValues(a) });
    sessionStorage.setItem('studio.oidc.silent', '1');
    const assign = vi.fn();
    vi.stubGlobal('location', { ...location, assign, search: '', origin: 'http://npc-studio.dyingstar.local', pathname: '/', hash: '#/npcs' });
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Se connecter avec mon compte DyingStar' }));
    await waitFor(() => expect(assign).toHaveBeenCalled());
    const url = new URL(assign.mock.calls[0][0]);
    expect(url.searchParams.get('code_challenge')).toMatch(/^[A-Za-z0-9_-]{43}$/);
    vi.unstubAllGlobals();
    sessionStorage.clear();
    browserStubs();
  });

  it('keeps the connection for the next starts when it was not', async () => {
    const status = answers['GET /api/status'] as Record<string, unknown>;
    const api = mockApi({
      ...answers,
      'GET /api/status': { ...status, remembered: false },
      'GET /api/settings/llm': view(),
      'POST /api/settings/connection': { remembered: true },
    });
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Se souvenir de cette connexion' }));
    await screen.findByText(/le client se reconnectera seul/);
    expect(api.writes().map((w) => w.call)).toContain('POST /api/settings/connection');
  });

  it('puts a backup back and says what came back', async () => {
    const api = mockApi({
      ...answers,
      'GET /api/settings/llm': view(),
      'POST /api/backup/restore': { restored: 3, skipped: [{ kind: 'definition', name: 'x', why: 'taken' }], npcsRemembered: 2 },
    });
    render(<App />);
    await screen.findByText(/vos PNJ parlent sans modèle/);
    const file = new File([JSON.stringify({ formatVersion: 1, content: {}, npcs: [] })], 'b.json', { type: 'application/json' });
    Object.defineProperty(file, 'text', { value: async () => JSON.stringify({ formatVersion: 1, content: {}, npcs: [] }) });
    fireEvent.change(screen.getByLabelText('Restaurer un fichier…'), { target: { files: [file] } });
    await screen.findByText('3 élément(s) restauré(s), 1 ignoré(s), mémoire rendue à 2 PNJ.');
    expect(api.writes()).toEqual([{ call: 'POST /api/backup/restore', body: { formatVersion: 1, content: {}, npcs: [] } }]);
  });

  it('declares the size of a model and sends it with the rest', async () => {
    const api = mockApi({ ...answers, 'GET /api/settings/llm': view({ modelTiers: { 'qwen/qwen3-4b': 'small' } }), 'PUT /api/settings/llm': view({ modelTiers: { 'qwen/qwen3-4b': 'large' } }) });
    render(<App />);
    await screen.findByText(/vos PNJ parlent sans modèle/);
    const size = screen.getByLabelText('Taille') as HTMLSelectElement;
    expect(size.value).toBe('small');
    fireEvent.change(size, { target: { value: 'large' } });
    fireEvent.click(screen.getAllByRole('button', { name: 'Enregistrer' })[0]);
    await waitFor(() => expect(api.writes().length).toBe(1));
    expect((api.writes()[0].body as { modelTiers: unknown }).modelTiers).toEqual({ 'qwen/qwen3-4b': 'large' });
  });
});
