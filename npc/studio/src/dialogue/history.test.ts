import { describe, expect, it } from 'vitest';
import { empty, record, redo, undo, SAME_GESTURE_MS, KEPT } from './history';

describe('undo and redo', () => {
  it('takes back a change, and puts it back', () => {
    let h = record(empty<string>(), 'a', 0);
    const back = undo(h, 'b')!;
    expect(back.value).toBe('a');
    h = back.history;
    const again = redo(h, 'a')!;
    expect(again.value).toBe('b');
    expect(undo(empty<string>(), 'x')).toBeNull();
    expect(redo(empty<string>(), 'x')).toBeNull();
  });

  it('takes a gesture for one step, and a pause for another', () => {
    // Typing "abc": three changes within the same gesture keep only what was before the first.
    let h = record(empty<string>(), '', 0);
    h = record(h, 'a', 100);
    h = record(h, 'ab', 200);
    expect(h.past).toEqual(['']);
    // A pause, then another change.
    h = record(h, 'abc', 200 + SAME_GESTURE_MS + 1);
    expect(h.past).toEqual(['', 'abc']);
    expect(undo(h, 'abcd')!.value).toBe('abc');
  });

  it('forgets what could be redone once something new is done', () => {
    let h = record(empty<string>(), 'a', 0);
    h = undo(h, 'b')!.history;
    expect(h.future).toEqual(['b']);
    h = record(h, 'a', 5000);
    expect(h.future).toEqual([]);
  });

  it('keeps a bounded number of steps', () => {
    let h = empty<number>();
    for (let i = 0; i < KEPT + 20; i++) h = record(h, i, i * (SAME_GESTURE_MS + 1));
    expect(h.past).toHaveLength(KEPT);
    expect(h.past[0]).toBe(20);
  });
});
