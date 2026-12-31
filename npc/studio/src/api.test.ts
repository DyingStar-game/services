// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { api, live, setToken } from './api';
import { browserStubs, mockApi } from './test/api';

afterEach(() => setToken(null));

describe("the client's API", () => {
  it('never puts its token in an address: the live view asks for a one-time ticket', async () => {
    const { opened } = browserStubs();
    const mock = mockApi({ 'POST /api/live/ticket': { ticket: 'abc123', expiresIn: 30 } });
    setToken('un-jeton-assez-long');
    const stop = live(() => {}, () => {});
    await new Promise((r) => setTimeout(r, 0));
    expect(opened).toEqual(['/api/live?ticket=abc123']);
    expect(mock.calls[0].auth).toBe('Bearer un-jeton-assez-long');
    expect(opened.join()).not.toContain('jeton');
    stop();
  });

  it('opens the live view as is without a token', async () => {
    const { opened } = browserStubs();
    const mock = mockApi({});
    const stop = live(() => {}, () => {});
    await new Promise((r) => setTimeout(r, 0));
    expect(opened).toEqual(['/api/live']);
    expect(mock.calls).toEqual([]);
    stop();
  });

  it('calls the API beside the page when it is served under a path', async () => {
    const { opened } = browserStubs();
    const mock = mockApi({ 'GET /studio-pnj/api/auth': {} });
    history.replaceState(null, '', '/studio-pnj/?x=1#/npcs');
    try {
      await api.auth();
      expect(mock.calls.map((c) => c.path)).toEqual(['/studio-pnj/api/auth']);
      const stop = live(() => {}, () => {});
      await new Promise((r) => setTimeout(r, 0));
      expect(opened).toEqual(['/studio-pnj/api/live']);
      stop();
    } finally {
      history.replaceState(null, '', '/');
    }
  });
});
