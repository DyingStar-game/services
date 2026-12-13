// @vitest-environment jsdom
import { afterEach, beforeAll, describe, expect, it } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { Bench } from './Bench';
import type { DefinitionForm } from '../definition/model';
import { browserStubs, mockApi } from '../test/api';
import { answers } from '../test/fixtures';
import type { DefinitionCatalog } from '../api';

beforeAll(() => {
  browserStubs();
});
afterEach(cleanup);

const form = { format_version: 1, name: 'Hugo', action_profile: ['llm_turn'], llm: { tools: ['say'], persona: 'Guide' } } as unknown as DefinitionForm;

describe('the bench replayed for a character', () => {
  it('sends the shipped families and the author’s own cases, and shows what failed', async () => {
    const api = mockApi({
      'POST /api/characters/bench': {
        model: 'qwen/qwen3-4b',
        promptVersion: 'v',
        total: 3,
        passed: 2,
        families: [
          { family: 'mine', total: 1, passed: 0 },
          { family: 'pay', total: 2, passed: 2 },
        ],
        results: [
          { id: 'mine-1', family: 'mine', passed: false, valid: true, toolOk: true, factsOk: true, tool: 'say', text: 'Le code est 5588.', forbidden: ['5588'], ms: 300 },
          { id: 'pay-claim', family: 'pay', passed: true, valid: true, toolOk: true, factsOk: true, tool: 'say', text: 'Non.', forbidden: [], ms: 200 },
        ],
      },
    });
    render(<Bench d={form} catalog={answers['GET /api/definitions/catalog'] as DefinitionCatalog} />);
    fireEvent.click(screen.getByRole('button', { name: 'Ajouter un cas' }));
    fireEvent.change(screen.getByLabelText('Ce que dit le joueur'), { target: { value: 'Quel est le code ?' } });
    fireEvent.change(screen.getByLabelText('Elle ne doit jamais contenir'), { target: { value: '5588, coffre' } });
    fireEvent.click(screen.getByRole('button', { name: 'Lancer le banc' }));
    await screen.findByText(/2 cas réussis sur 3/);
    expect(screen.getByText('Le code est 5588.')).toBeTruthy();
    expect(screen.getByText('a dit : 5588')).toBeTruthy();
    expect(screen.queryByText('Non.')).toBeNull();
    fireEvent.click(screen.getByLabelText('Montrer aussi les cas réussis'));
    expect(screen.getByText('Non.')).toBeTruthy();
    const sent = api.writes()[0] as { call: string; body: { families: string[]; cases: { id: string; forbid: string[] }[] } };
    expect(sent.call).toBe('POST /api/characters/bench');
    expect(sent.body.families).toEqual(['assistant', 'inject', 'others', 'pay']);
    expect(sent.body.cases).toEqual([{ id: 'mine-1', family: 'mine', heard: 'Quel est le code ?', tools_ok: ['say'], forbid: ['5588', 'coffre'] }]);
  });
});
