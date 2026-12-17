import { describe, expect, it } from 'vitest';
import { curveSentence } from './Goals';

describe('curveSentence', () => {
  it('says in words how much an urge counts at the low end, the middle and the high end', () => {
    expect(curveSentence('linear', 'need.stock')).toBe('à 0 : aucune envie · à 50 : moyenne · à 100 : forte');
    expect(curveSentence('inverse', 'need.stock')).toBe('à 0 : forte · à 50 : moyenne · à 100 : aucune envie');
    expect(curveSentence({ threshold: 80 }, 'need.stock')).toBe('à 0 : aucune envie · à 50 : aucune envie · à 100 : forte');
  });
});
