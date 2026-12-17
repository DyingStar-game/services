// @vitest-environment jsdom
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { Unheard } from './Unheard';
import { blank } from '../dialogue/model';
import { browserStubs, mockApi } from '../test/api';

beforeAll(() => browserStubs());
afterEach(cleanup);

const npc = { id: 'n1', definition: 'forgeron', name: 'Maija' };
const answers = () => ({
  'GET /api/npcs': { items: [npc] },
  'GET /api/npcs/n1/unheard': {
    items: [
      { text: 'Vous vendez des épées ?', key: 'vous vendez des epees', times: 3, lastAt: '2026-12-05T10:00:00Z' },
      { text: 'Il fait beau', key: 'il fait beau', times: 1, lastAt: '2026-12-05T09:00:00Z' },
    ],
  },
  'GET /api/content/dialogues/forge': { kind: 'dialogue', name: 'forge', from: 'own', version: 1, template: false, yaml: '', form: blank('forge') },
  'PUT /api/content/dialogues/forge': { name: 'forge', version: 2 },
  'DELETE /api/npcs/n1/unheard/vous%20vendez%20des%20epees': null,
});

describe('Unheard', () => {
  it('shows what players said, and makes a keyword of it for a dialogue', async () => {
    const onChanged = vi.fn();
    const api = mockApi(answers());
    render(<Unheard name="forgeron" dialogues={['forge']} dirty={false} onChanged={onChanged} />);
    expect(await screen.findByText(/Vous vendez des épées/)).toBeTruthy();
    fireEvent.change(screen.getByLabelText('Mot-clé pour « Vous vendez des épées ? »'), { target: { value: 'épées' } });
    fireEvent.click(screen.getAllByText('Ajouter')[0]);
    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    const put = api.writes().find((w) => w.call === 'PUT /api/content/dialogues/forge');
    expect((put?.body as { form: { start: { match: string[] } } }).form.start.match).toContain('épées');
    expect(api.writes().map((w) => w.call)).toContain('DELETE /api/npcs/n1/unheard/vous%20vendez%20des%20epees');
  });

  it('waits for the open dialogue to be saved', async () => {
    mockApi(answers());
    render(<Unheard name="forgeron" dialogues={['forge']} dirty onChanged={() => undefined} />);
    await screen.findByText(/Il fait beau/);
    expect((screen.getAllByText('Ajouter')[0] as HTMLButtonElement).disabled).toBe(true);
  });

  it('says nothing when nothing was missed', async () => {
    mockApi({ ...answers(), 'GET /api/npcs/n1/unheard': { items: [] } });
    const { container } = render(<Unheard name="forgeron" dialogues={['forge']} dirty={false} onChanged={() => undefined} />);
    await waitFor(() => expect(container.textContent).toBe(''));
  });
});
