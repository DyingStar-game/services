import { describe, expect, it } from 'vitest';
import { around, diffLines } from './diff';

describe('diff', () => {
  it('keeps the common lines and says what went and came', () => {
    expect(diffLines('a\nb\nc', 'a\nx\nc')).toEqual([
      { kind: 'same', text: 'a' },
      { kind: 'removed', text: 'b' },
      { kind: 'added', text: 'x' },
      { kind: 'same', text: 'c' },
    ]);
    expect(diffLines('a\nb', 'a\nb').every((l) => l.kind === 'same')).toBe(true);
    expect(diffLines('', 'a').map((l) => l.kind)).toEqual(['removed', 'added']);
  });

  it('shows only the changes and a few lines around them', () => {
    const before = Array.from({ length: 20 }, (_, i) => `l${i}`).join('\n');
    const after = before.replace('l10', 'changed');
    const shown = around(diffLines(before, after), 2);
    expect(shown.map((l) => l?.text ?? '…')).toEqual(['…', 'l8', 'l9', 'l10', 'changed', 'l11', 'l12', '…']);
  });
});
