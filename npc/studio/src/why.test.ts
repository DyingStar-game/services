import { describe, expect, it } from 'vitest';
import { parseWhy, whySentences } from './why';

describe('why', () => {
  it('says the choice, what weighed on it and the runner-up', () => {
    const raw = JSON.stringify({
      goal: 'chat',
      score: 0.72,
      reasons: [
        { input: 'need.social', value: 20, counts: 0.8 },
        { input: 'nearby.npc', value: 1, counts: 1 },
      ],
      urge: 0,
      rival: ['wander', 0.15],
    });
    const w = parseWhy(raw)!;
    const s = whySentences(w);
    expect(s[0]).toContain('72 sur 100');
    expect(s[1]).toContain('20');
    expect(s[1]).toContain('beaucoup');
    expect(s[2]).toContain('un autre PNJ est près');
    expect(s.at(-1)).toContain('Juste derrière');
  });
  it('ignores what is not a why', () => {
    expect(parseWhy('')).toBeNull();
    expect(parseWhy('{oops')).toBeNull();
    expect(parseWhy(undefined)).toBeNull();
  });
});

import { fallbackReason } from './why';
describe('fallbackReason', () => {
  it('says why the model was dropped', () => {
    expect(fallbackReason('timeout')).toContain('trop lentement');
    expect(fallbackReason('rejected')).toContain('format');
    expect(fallbackReason(undefined)).toBeNull();
  });
});
