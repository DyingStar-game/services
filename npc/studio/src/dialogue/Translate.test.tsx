// @vitest-environment jsdom
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { TranslatePanel } from './Translate';
import { blank, type DialogueFile } from './model';
import { browserStubs, mockApi } from '../test/api';

beforeAll(() => {
  browserStubs();
});
afterEach(cleanup);

const row = (key: string, source: unknown, text: string | null, fresh: boolean) => ({
  key,
  source,
  text,
  words: [] as string[],
  fresh,
});

const info = (reviewed: boolean) => ({
  languages: [
    {
      language: 'en',
      reviewed,
      stale: 1,
      total: 2,
      rows: [row('nodes.accueil.say', 'Salut', 'Hello', true), row('nodes.accueil.llm', 'Changé', 'Old', false)],
    },
  ],
});

function dialogue(): DialogueFile {
  return {
    ...blank('d'),
    translations: { en: { reviewed: false, entries: { 'nodes.accueil.say': { src: 'a', text: 'Hello' } } } },
  };
}

describe('the translations of a dialogue', () => {
  it('shows each language with how much is up to date, and asks for what is outdated', async () => {
    const api = mockApi({
      'POST /api/dialogues/translations': info(false),
      'POST /api/dialogues/translate': { language: 'en', translation: { entries: {} }, translated: 1, model: 'm', latencyMs: 1 },
    });
    const onChange = vi.fn();
    render(<TranslatePanel d={dialogue()} onChange={onChange} />);
    await screen.findByText('1 textes sur 2 à jour');
    fireEvent.click(screen.getByRole('button', { name: 'Retraduire 1 textes' }));
    await vi.waitFor(() => expect(onChange).toHaveBeenCalled());
    expect(api.writes().some((w) => w.call === 'POST /api/dialogues/translate')).toBe(true);
    expect(onChange.mock.calls[0][0].translations.en.reviewed).toBeUndefined();
  });

  it('marks a language as read only when the author says so, and lets a text be corrected', async () => {
    mockApi({ 'POST /api/dialogues/translations': info(false) });
    const onChange = vi.fn();
    render(<TranslatePanel d={dialogue()} onChange={onChange} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Relire' }));
    const field = (await screen.findAllByDisplayValue('Hello'))[0];
    fireEvent.change(field, { target: { value: 'Hi' } });
    expect(onChange.mock.calls.at(-1)![0].translations.en.entries['nodes.accueil.say'].text).toBe('Hi');
    fireEvent.click(screen.getByRole('button', { name: 'Marquer comme relue' }));
    expect(onChange.mock.calls.at(-1)![0].translations.en.reviewed).toBe(true);
  });
});
