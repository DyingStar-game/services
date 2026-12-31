// @vitest-environment jsdom
import { useState } from 'react';
import { afterEach, beforeAll, describe, expect, it } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { browserStubs, json, mockApi } from '../test/api';
import { DialogProvider, useDialogs } from './dialogs';
import { saveOver } from './saveOver';
import { WordsInput } from './WordsInput';

beforeAll(() => void browserStubs());
afterEach(cleanup);

describe('a text a colleague changed meanwhile', () => {
  let done: { version: number } | null | undefined;
  function Save() {
    const dialogs = useDialogs();
    return <button onClick={async () => (done = await saveOver(dialogs, 'definitions', 'lea', { form: {} }, 3))}>go</button>;
  }
  const world = () =>
    mockApi({
      'PUT /api/content/definitions/lea': (b: unknown) =>
        (b as { base: number }).base === 4
          ? { name: 'lea', version: 5 }
          : json({ error: 'CONFLICT', message: 'changed meanwhile: version 4 is in use, not 3' }, 409),
      'GET /api/content/definitions/lea/history': { items: [{ version: 4, at: '2026-12-27T10:00:00Z', note: null, author: 'nadia', deleted: false }] },
    });
  const open = async () => {
    done = undefined;
    const api = world();
    render(<DialogProvider><Save /></DialogProvider>);
    fireEvent.click(screen.getByText('go'));
    await screen.findByText(/nadia a enregistré la version 4/);
    return api;
  };

  it('is not erased without a word: the author is told whose it is, and may keep it', async () => {
    const api = await open();
    fireEvent.click(screen.getByRole('button', { name: 'Annuler' }));
    await waitFor(() => expect(done).toBeNull());
    expect(api.writes()).toHaveLength(1);
  });

  it('is replaced when they say so, over the version they were told of', async () => {
    const api = await open();
    fireEvent.click(screen.getByRole('button', { name: 'Enregistrer la mienne' }));
    await waitFor(() => expect(done).toEqual({ name: 'lea', version: 5 }));
    expect(api.writes().map((w) => (w.body as { base: number }).base)).toEqual([3, 4]);
  });
});

describe('words separated by commas', () => {
  function Field() {
    const [words, setWords] = useState<string[]>(['salut']);
    return (
      <>
        <WordsInput value={words} onChange={setWords} />
        <output>{JSON.stringify(words)}</output>
        <button onClick={() => setWords(['autre'])}>undo</button>
      </>
    );
  }

  it('are typed key by key, commas and spaces kept, and follow a change from elsewhere', () => {
    render(<Field />);
    const input = screen.getByRole('textbox') as HTMLInputElement;
    fireEvent.change(input, { target: { value: '' } });
    for (const key of 'bonjour, le puits 7') fireEvent.change(input, { target: { value: input.value + key } });
    expect(input.value).toBe('bonjour, le puits 7');
    expect(screen.getByText('["bonjour","le puits 7"]')).toBeTruthy();
    fireEvent.click(screen.getByText('undo'));
    expect(input.value).toBe('autre');
  });
});
