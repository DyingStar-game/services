import { describe, expect, it } from 'vitest';
import { newer } from './version';

describe('newer', () => {
  it('compares numbers, not text', () => {
    expect(newer('1.10.0', '1.9.3')).toBe(true);
    expect(newer('0.5.8', '0.5.8')).toBe(false);
    expect(newer('0.5.7', '0.5.8')).toBe(false);
    expect(newer('1.0', '0.9.9')).toBe(true);
    expect(newer('npc-client-v1.2.0', '1.1.9')).toBe(true);
  });
});
