import { describe, expect, it, vi } from 'vitest';
import { drawn, engineWith } from '../../setup/engine';
import { noMods } from '../../setup/shapes';

function withSelectedMosaic() {
  const engine = engineWith();
  const id = drawn(engine, 'mosaic', { x: 50, y: 50 }, { x: 150, y: 150 });
  engine.pointerDown({ x: 100, y: 100 }, noMods);
  expect(engine.snapshot.selected).toBe(id);
  return engine;
}

describe('deselect', () => {
  it('clears the selection and keeps the tool and the document', () => {
    const engine = withSelectedMosaic();
    engine.pointerUp({ x: 100, y: 100 }, noMods);
    const before = engine.doc;
    engine.deselect();
    expect(engine.snapshot).toMatchObject({ selected: null, canDelete: false, tool: 'select' });
    expect(engine.doc).toBe(before);
  });

  it('in the middle of a drag drops the drag', () => {
    const engine = withSelectedMosaic();
    const before = engine.doc;
    const listener = vi.fn();
    engine.pointerMove({ x: 130, y: 90 }, noMods);
    engine.subscribe(listener);
    engine.deselect();
    expect(listener).toHaveBeenLastCalledWith(expect.anything(), before, null);
    engine.pointerUp({ x: 130, y: 90 }, noMods);
    expect(engine.doc).toBe(before);
  });

  it('tells nobody when nothing is selected', () => {
    const engine = engineWith();
    const listener = vi.fn();
    engine.subscribe(listener);
    engine.deselect();
    expect(listener).not.toHaveBeenCalled();
  });
});
