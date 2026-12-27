// @vitest-environment jsdom
import { afterEach, beforeAll, describe, expect, it } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { Talk } from './Talk';
import type { DefinitionForm } from '../definition/model';
import { browserStubs, mockApi } from '../test/api';

beforeAll(() => {
  browserStubs();
});
afterEach(cleanup);

const form = { format_version: 1, name: 'Hugo', action_profile: ['llm_turn'], llm: { tools: ['say'], persona: 'Guide' } } as unknown as DefinitionForm;

describe('the prompt preview of a character', () => {
  it('shows the system and the user message that would be sent, and sends nothing to the model', async () => {
    const api = mockApi({
      'POST /api/characters/prompt': {
        system: 'RÈGLES … Ton personnage : Guide',
        user: 'Situation : … <<JOUEUR>> Bonjour <<FIN>>',
        model: 'qwen/qwen3-4b',
        tier: 'small',
        menu: false,
        promptVersion: '2026-12-12.2',
        lore: 2,
      },
    });
    render(<Talk d={form} />);
    fireEvent.click(screen.getByRole('button', { name: 'Voir le prompt envoyé' }));
    await screen.findByText(/RÈGLES/);
    expect(screen.getByText(/<<JOUEUR>> Bonjour/)).toBeTruthy();
    expect(screen.getByText(/2 passage\(s\) de lore/)).toBeTruthy();
    expect(api.writes().map((w) => w.call)).toEqual(['POST /api/characters/prompt']);
  });
});

describe('the trial talk', () => {
  const answer = { say: null, source: 'model', dialogue: null, node: null, ended: false, choice: null, lore: [], model: 'm', latencyMs: 1 };
  const say = (text: string) => {
    fireEvent.change(screen.getByLabelText('Votre réplique'), { target: { value: text } });
    fireEvent.click(screen.getByRole('button', { name: 'Dire' }));
  };

  it('says where each line comes from, and sends the talk so far with the branch the model picked', async () => {
    const answers = [
      { ...answer, say: 'Tu sais miner ?', source: 'written', dialogue: 'forge', node: 'accueil', choice: 0 },
      { ...answer, source: 'noText', dialogue: 'forge', node: 'proposer', ended: true },
    ];
    const api = mockApi({ 'POST /api/characters/talk': () => answers.shift() });
    render(<Talk d={form} />);
    say('Du travail ?');
    await screen.findByText(/Réplique écrite « accueil »/);
    fireEvent.click(screen.getByLabelText(/Sans modèle de langage/));
    say('Oui');
    await screen.findByText(/il reste muet/);
    expect(api.writes()[1].body).toMatchObject({
      text: 'Oui',
      history: [['player', 'Du travail ?'], ['npc', 'Tu sais miner ?']],
      choices: [0],
      lang: 'fr',
      withoutModel: true,
    });
  });

  it('gives the line back when nobody answered', async () => {
    mockApi({});
    render(<Talk d={form} />);
    say('Bonjour');
    await screen.findByRole('alert');
    expect((screen.getByLabelText('Votre réplique') as HTMLInputElement).value).toBe('Bonjour');
    expect(screen.getByText('Dites-lui quelque chose.')).toBeTruthy();
  });
});
