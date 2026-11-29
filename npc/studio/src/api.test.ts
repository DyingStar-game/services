// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { live, setToken } from './api';
import { browserStubs, mockApi } from './test/api';

afterEach(() => setToken(null));

describe("the client's API", () => {
  it('never puts its token in an address: the live view asks for a one-time ticket', async () => {
    const { opened } = browserStubs();
    const api = mockApi({ 'POST /api/live/ticket': { ticket: 'abc123', expiresIn: 30 } });
    setToken('un-jeton-assez-long');
    const stop = live(() => {}, () => {});
    await new Promise((r) => setTimeout(r, 0));
    expect(opened).toEqual(['/api/live?ticket=abc123']);
    expect(api.calls[0].auth).toBe('Bearer un-jeton-assez-long');
    expect(opened.join()).not.toContain('jeton');
    stop();
  });

  it('opens the live view as is without a token', async () => {
    const { opened } = browserStubs();
    const api = mockApi({});
    const stop = live(() => {}, () => {});
    await new Promise((r) => setTimeout(r, 0));
    expect(opened).toEqual(['/api/live']);
    expect(api.calls).toEqual([]);
    stop();
  });
});
