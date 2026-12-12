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
