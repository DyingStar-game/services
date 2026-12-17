// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import App from './App';
import { answers } from './test/fixtures';
import { resetRouter } from './router';
import { browserStubs, mockApi } from './test/api';
import { getMode, setMode } from './mode';

beforeAll(() => {
  browserStubs();
});
beforeEach(() => resetRouter());
afterEach(() => {
  cleanup();
  setMode('advanced');
});

describe('simple and advanced studio', () => {
  it('switches from the side bar and remembers it', async () => {
    mockApi(answers);
    render(<App />);
    const pick = (await screen.findByLabelText('Mode')) as HTMLSelectElement;
    fireEvent.change(pick, { target: { value: 'simple' } });
    expect(getMode()).toBe('simple');
    expect(localStorage.getItem('studio.mode')).toBe('simple');
  });
});
