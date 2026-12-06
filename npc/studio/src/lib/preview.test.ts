// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { movedSituations } from './preview';
import { mockApi } from '../test/api';

afterEach(() => localStorage.clear());

const kept = [
  { name: 'seul', situation: { set: { 'need.social': 10 } } },
  { name: 'calme', situation: { set: { 'need.social': 90 } } },
];

describe('movedSituations', () => {
  it('names the kept situations whose goal changes', async () => {
    localStorage.setItem('studio.scenarios.villager', JSON.stringify(kept));
    mockApi({
      'GET /api/content/minds/villager': { name: 'villager', from: 'own', version: 2, template: false, yaml: '', form: { saved: true } },
      'POST /api/minds/try': (body: unknown) => ({ winner: (body as { form: { saved?: boolean } }).form.saved ? 'chat' : 'wander' }),
    });
    const moved = await movedSituations('villager', { saved: false });
    expect(moved.map((m) => [m.name, m.before, m.now])).toEqual([
      ['seul', 'chat', 'wander'],
      ['calme', 'chat', 'wander'],
    ]);
    expect(await movedSituations('villager', { saved: true })).toEqual([]);
  });

  it('says nothing with no kept situation, or when the preview cannot run', async () => {
    mockApi({});
    expect(await movedSituations('villager', {})).toEqual([]);
    expect(await movedSituations(undefined, {})).toEqual([]);
    localStorage.setItem('studio.scenarios.villager', JSON.stringify(kept));
    expect(await movedSituations('villager', {})).toEqual([]);
  });
});
