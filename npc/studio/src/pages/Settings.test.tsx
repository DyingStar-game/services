// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import App from '../App';
import { resetRouter } from '../router';
import { browserStubs, mockApi } from '../test/api';
import { answers } from '../test/fixtures';

const view = (over: Record<string, unknown> = {}) => ({
  set: { enabled: null, baseUrl: null, apiKeySet: false, model: null, timeoutMs: null, maxConcurrency: null, providers: {}, ...over },
  environment: { enabled: false, baseUrl: 'http://localhost:11434/v1', apiKeySet: false, model: 'qwen', timeoutMs: 6000, maxConcurrency: 1, providers: {} },
  inForce: { enabled: false, model: 'qwen' },
});

beforeAll(() => browserStubs());
beforeEach(() => resetRouter('#/settings'));
afterEach(cleanup);

describe('settings', () => {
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
