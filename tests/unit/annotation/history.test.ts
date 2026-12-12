import { describe, expect, it } from 'vitest';
import { History } from '../../../src/annotation/history';

describe('History', () => {
  it('history-cap-200', () => {
    const h = new History(0);
    for (let i = 1; i <= 201; i += 1) h.push(i);
    expect(h.depth).toBe(200);
    let undone = 0;
    while (h.undo() !== null) undone += 1;
    expect(undone).toBe(200);
    expect(h.current).toBe(1);
  });

  it('undo-empty-noop', () => {
    const h = new History('a');
    expect(h.canUndo).toBe(false);
    expect(h.undo()).toBeNull();
    expect(h.current).toBe('a');
    expect(h.canRedo).toBe(false);
    expect(h.redo()).toBeNull();
  });

  it('undo and redo walk the stack and push clears redo', () => {
    const h = new History('a');
    h.push('b');
    h.push('c');
    expect(h.undo()).toBe('b');
    expect(h.canRedo).toBe(true);
    expect(h.redo()).toBe('c');
    h.undo();
    h.push('d');
    expect(h.canRedo).toBe(false);
    expect(h.current).toBe('d');
    expect(h.undo()).toBe('b');
  });

  it('lists every value that undo or redo can reach', () => {
    const h = new History('a', 2);
    for (const value of ['b', 'c', 'd']) h.push(value);
    h.undo();
    expect([...h.reachable].sort()).toEqual(['b', 'c', 'd']);
    h.push('e');
    expect([...h.reachable].sort()).toEqual(['b', 'c', 'e']);
  });

  it('reset clears both stacks', () => {
    const h = new History(1, 3);
    h.push(2);
    h.undo();
    h.reset(9);
    expect(h.current).toBe(9);
    expect(h.canUndo).toBe(false);
    expect(h.canRedo).toBe(false);
    expect(h.depth).toBe(0);
  });

  it.each([0, -1, 1.5, Number.NaN])('rejects cap %s', (cap) => {
    expect(() => new History(0, cap)).toThrow(RangeError);
  });
});
