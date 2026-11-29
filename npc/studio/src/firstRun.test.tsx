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
beforeEach(() => resetRouter());
afterEach(cleanup);

describe('starting the client', () => {
  it('asks the first time for the address and the key, remembered unless told not to', async () => {
    const api = mockApi({ 'GET /api/status': { setup: true }, 'POST /api/setup': { npcs: 0, max: 5 } });
    render(<App />);
    fireEvent.change(await screen.findByLabelText('Adresse du jeu'), { target: { value: ' ws://npc.dyingstar.local/gateway/control ' } });
    fireEvent.change(screen.getByLabelText('Votre clé'), { target: { value: 'npcgw_abc' } });
    const remember = screen.getByRole('checkbox', { name: /Se souvenir/ }) as HTMLInputElement;
    expect(remember.checked).toBe(true);
    fireEvent.click(remember);
    expect(screen.getByText(/à chaque lancement/)).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'Se connecter' }));
    await screen.findByText(/votre clé permet 5 PNJ/);
    expect(api.writes()).toEqual([
      { call: 'POST /api/setup', body: { gatewayUrl: 'ws://npc.dyingstar.local/gateway/control', key: 'npcgw_abc', insecure: false, remember: false } },
    ]);
  });

  it('forgets the address and the key after asking, and says to start it again', async () => {
    const api = mockApi({ ...answers, 'POST /api/settings/forget': { forgotten: true, stopping: true } });
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Changer de jeu ou de clé…' }));
    const ask = screen.getByRole('alertdialog', { name: 'Changer de jeu ou de clé ?' });
    expect(ask.textContent).toMatch(/gardées sur cet ordinateur sont oubliées/);
    fireEvent.click(within(ask).getByRole('button', { name: 'Oublier et arrêter le client' }));
    expect(await screen.findByText(/relancez-le pour saisir/)).toBeTruthy();
    await waitFor(() => expect(api.writes()).toEqual([{ call: 'POST /api/settings/forget', body: undefined }]));
  });
});
