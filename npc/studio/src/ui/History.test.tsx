// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { mockApi } from '../test/api';
import { DialogProvider } from './dialogs';
import { History } from './History';

afterEach(cleanup);

const versions = {
  'GET /api/content/minds/villager/history': {
    items: [
      { version: 3, at: '2026-11-29T10:00:00Z', note: 'plus sociable', deleted: false },
      { version: 2, at: '2026-11-28T10:00:00Z', note: null, deleted: false },
    ],
  },
  'GET /api/content/minds/villager': (_: unknown, path: string) => ({
    kind: 'mind',
    name: 'villager',
    from: 'own',
    version: path.includes('version=2') ? 2 : 3,
    template: true,
    yaml: path.includes('version=2') ? 'needs:\n  hunger: 10\ntraits: {}\n' : 'needs:\n  hunger: 40\ntraits: {}\n',
    form: {},
  }),
  'POST /api/content/minds/villager/restore': { name: 'villager', version: 4 },
};

describe('the versions of a behaviour', () => {
  it('compares an old version with the one in use, then restores it after asking', async () => {
    const api = mockApi(versions);
    const onRestored = vi.fn();
    render(
      <DialogProvider>
        <History kind="minds" name="villager" current={3} dirty onRestored={onRestored} />
      </DialogProvider>,
    );
    const v2 = (await screen.findAllByText('Version 2')).find((e) => e.closest('li'))!.closest('li') as HTMLElement;
    expect(within((await screen.findAllByText('Version 3')).find((e) => e.closest('li'))!.closest('li') as HTMLElement).getByText('en service')).toBeTruthy();
    fireEvent.click(within(v2).getByRole('button', { name: 'Comparer' }));
    const diff = await screen.findByRole('figure');
    expect(diff.textContent).toContain('retiré : −   hunger: 40');
    expect(diff.textContent).toContain('ajouté : +   hunger: 10');
    fireEvent.click(within(v2).getByRole('button', { name: 'Rétablir' }));
    const ask = screen.getByRole('alertdialog', { name: 'Rétablir la version 2 ?' });
    // Unsaved changes would be lost: it says so.
    expect(ask.textContent).toContain('non enregistrées seront perdues');
    fireEvent.click(within(ask).getByRole('button', { name: 'Rétablir' }));
    await waitFor(() => expect(onRestored).toHaveBeenCalledWith(4));
    expect(api.writes()).toEqual([{ call: 'POST /api/content/minds/villager/restore', body: { version: 2 } }]);
  });

  it('compares two versions with each other, not only with the one in use', async () => {
    mockApi({
      'GET /api/content/minds/villager/history': {
        items: [3, 2, 1].map((v) => ({ version: v, at: `2026-11-2${v}T10:00:00Z`, note: null, deleted: false })),
      },
      'GET /api/content/minds/villager': (_: unknown, path: string) => {
        const v = Number(/version=(\d+)/.exec(path)?.[1] ?? 3);
        return { kind: 'mind', name: 'villager', from: 'own', version: v, template: true, yaml: `needs:\n  social: ${v * 10}\n`, form: {} };
      },
    });
    render(
      <DialogProvider>
        <History kind="minds" name="villager" current={3} dirty={false} onRestored={() => {}} />
      </DialogProvider>,
    );
    fireEvent.change(await screen.findByLabelText('Comparer avec :'), { target: { value: '2' } });
    // Version 3 against version 2: the line of 2 goes (−), the line of 3 comes (+).
    const v3 = (await screen.findAllByText('Version 3')).find((e) => e.closest('li'))!.closest('li') as HTMLElement;
    fireEvent.click(within(v3).getByRole('button', { name: 'Comparer' }));
    await screen.findByText(/Version 3 comparée à la version 2/);
    const diff = (await screen.findByRole('figure')).textContent ?? '';
    expect(diff).toContain('retiré : −   social: 20');
    expect(diff).toContain('ajouté : +   social: 30');
  });
});
