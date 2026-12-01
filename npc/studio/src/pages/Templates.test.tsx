// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import App from '../App';
import { blank } from '../dialogue/model';
import { blankMind } from '../mind/model';
import { resetRouter } from '../router';
import { browserStubs, mockApi } from '../test/api';
import { answers } from '../test/fixtures';

const template = {
  format_version: 1,
  title: 'Maija Walter',
  description: 'Cantinière du village',
  definition: { format_version: 1, name: 'Maija Walter', action_profile: ['llm_turn'], llm: { tools: ['say'] }, dialogues: ['canteen_menu'] },
  mind: blankMind(),
  dialogues: [blank('canteen_menu')],
};
const world = {
  ...answers,
  'GET /api/content/templates': { items: [{ name: 'canteen_keeper', template: true, own: null, usedBy: [] }] },
  'GET /api/content/templates/canteen_keeper': { kind: 'template', name: 'canteen_keeper', from: 'template', version: null, template: true, yaml: '', form: template },
  'PUT /api/content/templates/canteen_keeper': { name: 'canteen_keeper', version: 1 },
};

beforeAll(() => browserStubs());
beforeEach(() => resetRouter('#/templates'));
afterEach(cleanup);

describe('templates', () => {
  it('edits a template in place, its dialogue on its canvas, and saves it as one', async () => {
    const api = mockApi(world);
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Modifier le modèle Maija Walter' }));
    await waitFor(() => expect(location.hash).toBe('#/templates/canteen_keeper'));
    await screen.findByText(/Modèle livré avec le client/);
    fireEvent.change(screen.getByLabelText('Titre'), { target: { value: 'Cantinière' } });
    fireEvent.click(screen.getByRole('tab', { name: 'Dialogues' }));
    // Its dialogue on the canvas, in the template: no save nor versions of its own.
    const canvas = await screen.findByRole('region', { name: 'canteen_menu' });
    expect(within(canvas).queryByRole('button', { name: 'Enregistrer' })).toBeNull();
    fireEvent.click(within(canvas).getAllByRole('button', { name: '+ Réplique' })[0]);
    await within(canvas).findByText('Le PNJ dit');
    fireEvent.change(within(canvas).getByLabelText('Le PNJ dit'), { target: { value: 'Au menu : soupe.' } });
    fireEvent.click(screen.getByRole('button', { name: 'Enregistrer' }));
    await screen.findByText(/Modèle enregistré \(version 1\)/);
    const [w] = api.writes();
    expect(w.call).toBe('PUT /api/content/templates/canteen_keeper');
    const form = (w.body as { form: typeof template }).form;
    expect(form.title).toBe('Cantinière');
    expect(Object.values(form.dialogues[0].nodes).some((n) => (n as { say?: string }).say === 'Au menu : soupe.')).toBe(true);
  });
});
