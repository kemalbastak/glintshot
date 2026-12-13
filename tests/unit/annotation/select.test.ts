import { describe, expect, it, vi } from 'vitest';
import { AnnotationEngine } from '../../../src/annotation/engine';
import { SelectTool } from '../../../src/annotation/tools/select';
import { handlesOf } from '../../../src/annotation/transform';
import type { Box, Pt, Shape, ToolId } from '../../../src/annotation/types';
import { bounds, click, drag, drawn, engineWith, shapeById, written } from '../../setup/engine';
import { boxOf, docOf, draft, measure, noMods, shift } from '../../setup/shapes';

const TOOLS: readonly ToolId[] = [
  'rect',
  'ellipse',
  'line',
  'arrow',
  'pen',
  'highlighter',
  'mosaic',
];

function withOneOfEach(): AnnotationEngine {
  const engine = engineWith();
  for (const [i, tool] of TOOLS.entries()) {
    const x = 20 + (i % 4) * 90;
    const y = 20 + Math.floor(i / 4) * 90;
    drawn(engine, tool, { x, y }, { x: x + 50, y: y + 40 });
  }
  drawn(engine, 'step', { x: 330, y: 130 }, { x: 330, y: 130 });
  written(engine, { x: 40, y: 220 }, 'abcdefgh');
  return engine;
}

const numbersIn = (value: unknown): number[] =>
  typeof value === 'number'
    ? [value]
    : typeof value === 'object' && value !== null
      ? Object.values(value).flatMap(numbersIn)
      : [];

describe('selecting', () => {
  it('a click selects the topmost shape and a click beside every shape clears the selection', () => {
    const engine = engineWith();
    const lower = drawn(engine, 'mosaic', { x: 50, y: 50 }, { x: 150, y: 150 });
    const upper = drawn(engine, 'mosaic', { x: 100, y: 100 }, { x: 200, y: 200 });
    const before = engine.doc;
    expect(engine.snapshot).toMatchObject({ selected: null, canDelete: false });
    click(engine, { x: 125, y: 125 });
    expect(engine.snapshot).toMatchObject({ selected: upper, canDelete: true });
    click(engine, { x: 60, y: 60 });
    expect(engine.snapshot.selected).toBe(lower);
    click(engine, { x: 350, y: 250 });
    expect(engine.snapshot).toMatchObject({ selected: null, canDelete: false });
    expect(engine.doc).toBe(before);
  });

  it('notifies only when the selection changes', () => {
    const engine = engineWith();
    drawn(engine, 'mosaic', { x: 50, y: 50 }, { x: 150, y: 150 });
    const listener = vi.fn();
    engine.subscribe(listener);
    click(engine, { x: 100, y: 100 });
    click(engine, { x: 100, y: 100 });
    engine.pointerMove({ x: 110, y: 110 }, noMods);
    expect(listener).toHaveBeenCalledTimes(1);
  });

  it('another tool clears the selection, the same tool keeps it', () => {
    const engine = engineWith();
    const id = drawn(engine, 'mosaic', { x: 50, y: 50 }, { x: 150, y: 150 });
    click(engine, { x: 100, y: 100 });
    engine.setTool('select');
    expect(engine.snapshot.selected).toBe(id);
    engine.setTool('rect');
    expect(engine.snapshot).toMatchObject({ selected: null, canDelete: false });
  });

  it('undo past the shape clears the selection, undo of a move keeps it', () => {
    const engine = engineWith();
    const id = drawn(engine, 'mosaic', { x: 50, y: 50 }, { x: 150, y: 150 });
    drag(engine, { x: 100, y: 100 }, { x: 120, y: 100 });
    engine.undo();
    expect(engine.snapshot.selected).toBe(id);
    engine.undo();
    expect(engine.doc.shapes).toEqual([]);
    expect(engine.snapshot).toMatchObject({ selected: null, canDelete: false });
  });

  it('uses the hit tolerance and rejects a bad one', () => {
    const engine = engineWith();
    const id = drawn(engine, 'line', { x: 50, y: 50 }, { x: 150, y: 50 });
    click(engine, { x: 100, y: 62 });
    expect(engine.snapshot.selected).toBeNull();
    engine.setHitTolerance(10);
    click(engine, { x: 100, y: 62 });
    expect(engine.snapshot.selected).toBe(id);
    for (const bad of [-1, Number.NaN, Number.POSITIVE_INFINITY]) {
      expect(() => engine.setHitTolerance(bad)).toThrow(RangeError);
    }
  });
});

describe('moving', () => {
  it('a drag moves every kind of shape in one undo step and changes nothing else', () => {
    const engine = withOneOfEach();
    for (const { id, kind } of engine.doc.shapes) {
      const before = structuredClone(engine.doc);
      const shape = shapeById(engine, id) as Shape;
      const [first] = handlesOf(shape, measure);
      const at = first?.at as Pt;
      const on = kind === 'mosaic' || kind === 'text' ? { x: at.x + 20, y: at.y + 10 } : at;
      const grabbed = kind === 'step' ? { x: 330, y: 130 } : on;
      if (kind === 'ellipse') grabbed.x += 25;
      drag(engine, grabbed, { x: grabbed.x + 12, y: grabbed.y + 7 });
      const moved = structuredClone(engine.doc);
      expect(engine.snapshot.selected, kind).toBe(id);
      expect(moved, kind).not.toEqual(before);
      expect({ ...moved, shapes: moved.shapes.filter((s) => s.id !== id) }).toEqual({
        ...before,
        shapes: before.shapes.filter((s) => s.id !== id),
      });
      engine.undo();
      expect(engine.doc, kind).toEqual(before);
      engine.redo();
      expect(engine.doc, kind).toEqual(moved);
      engine.setTool(null);
      engine.setTool('select');
    }
  });

  it('shows the moved shape as a preview and commits it on release', () => {
    const engine = engineWith();
    const id = drawn(engine, 'mosaic', { x: 50, y: 50 }, { x: 150, y: 150 });
    const before = engine.doc;
    const listener = vi.fn();
    engine.subscribe(listener);
    engine.pointerDown({ x: 100, y: 100 }, noMods);
    engine.pointerMove({ x: 130, y: 90 }, noMods);
    expect(listener).toHaveBeenLastCalledWith(
      expect.objectContaining({ selected: id }),
      before,
      expect.objectContaining({ id, box: boxOf(80, 40, 100, 100) }),
    );
    engine.pointerUp({ x: 130, y: 90 }, noMods);
    expect(listener).toHaveBeenLastCalledWith(expect.anything(), engine.doc, null);
    expect(shapeById(engine, id)).toMatchObject({ box: boxOf(80, 40, 100, 100), block: 24 });
  });

  it('a click that shakes and a drag back to its start leave no undo step', () => {
    const engine = engineWith();
    drawn(engine, 'mosaic', { x: 50, y: 50 }, { x: 150, y: 150 });
    const before = engine.doc;
    engine.pointerDown({ x: 100, y: 100 }, noMods);
    engine.pointerMove({ x: 101, y: 101 }, noMods);
    engine.pointerUp({ x: 101, y: 100 }, noMods);
    expect(engine.doc).toBe(before);
    engine.pointerDown({ x: 100, y: 100 }, noMods);
    engine.pointerMove({ x: 140, y: 140 }, noMods);
    engine.pointerUp({ x: 100, y: 100 }, noMods);
    expect(engine.doc).toBe(before);
  });

  it('keeps a mosaic whole and inside the bounds', () => {
    const engine = engineWith();
    const id = drawn(engine, 'mosaic', { x: 50, y: 50 }, { x: 150, y: 150 });
    drag(engine, { x: 140, y: 140 }, { x: 0, y: 0 });
    expect(shapeById(engine, id)).toMatchObject({ box: boxOf(0, 0, 100, 100) });
    drag(engine, { x: 50, y: 50 }, { x: 900, y: 50 });
    expect(shapeById(engine, id)).toMatchObject({ box: boxOf(300, 0, 100, 100) });
  });

  it('keeps other shapes within reach when the pointer leaves the bounds', () => {
    const engine = engineWith();
    const id = drawn(engine, 'rect', { x: 50, y: 50 }, { x: 150, y: 150 });
    drag(engine, { x: 50, y: 80 }, { x: 5000, y: 80 });
    expect(shapeById(engine, id)).toMatchObject({ box: boxOf(400, 50, 100, 100) });
  });

  it('a tool change, an undo or a redo in the middle of a drag drops the drag', () => {
    const engine = engineWith();
    const id = drawn(engine, 'mosaic', { x: 50, y: 50 }, { x: 150, y: 150 });
    const before = engine.doc;
    const listener = vi.fn();
    engine.subscribe(listener);
    for (const interrupt of [() => engine.redo(), () => engine.setTool('rect')]) {
      engine.pointerDown({ x: 100, y: 100 }, noMods);
      engine.pointerMove({ x: 130, y: 90 }, noMods);
      interrupt();
      expect(listener).toHaveBeenLastCalledWith(expect.anything(), before, null);
      engine.pointerUp({ x: 130, y: 90 }, noMods);
      expect(engine.doc).toBe(before);
    }
    engine.setTool('select');
    engine.pointerDown({ x: 100, y: 100 }, noMods);
    engine.pointerMove({ x: 130, y: 90 }, noMods);
    engine.undo();
    engine.pointerUp({ x: 130, y: 90 }, noMods);
    expect(shapeById(engine, id)).toBeUndefined();
  });
});

describe('resizing', () => {
  it('drags a handle of the selected shape in one undo step, also when grabbed beside it', () => {
    const engine = engineWith();
    const id = drawn(engine, 'rect', { x: 50, y: 50 }, { x: 150, y: 150 });
    click(engine, { x: 50, y: 100 });
    const before = structuredClone(engine.doc);
    drag(engine, { x: 165, y: 163 }, { x: 195, y: 203 });
    expect(shapeById(engine, id)).toMatchObject({ box: boxOf(50, 50, 130, 140) });
    engine.undo();
    expect(engine.doc).toEqual(before);
    engine.redo();
    expect(shapeById(engine, id)).toMatchObject({ box: boxOf(50, 50, 130, 140) });
  });

  it('a handle wins over a shape above it, but only for the selected shape', () => {
    const engine = engineWith();
    const lower = drawn(engine, 'mosaic', { x: 50, y: 50 }, { x: 150, y: 150 });
    const upper = drawn(engine, 'mosaic', { x: 120, y: 120 }, { x: 220, y: 220 });
    click(engine, { x: 80, y: 80 });
    drag(engine, { x: 150, y: 150 }, { x: 160, y: 170 });
    expect(shapeById(engine, lower)).toMatchObject({ box: boxOf(50, 50, 110, 120) });
    click(engine, { x: 350, y: 20 });
    drag(engine, { x: 150, y: 150 }, { x: 160, y: 170 });
    expect(shapeById(engine, upper)).toMatchObject({ box: boxOf(130, 140, 100, 100) });
  });

  it('keeps the middle of a small shape free for moving', () => {
    const engine = engineWith();
    const id = drawn(engine, 'mosaic', { x: 50, y: 50 }, { x: 62, y: 62 });
    click(engine, { x: 56, y: 56 });
    drag(engine, { x: 56, y: 56 }, { x: 76, y: 66 });
    expect(shapeById(engine, id)).toMatchObject({ box: boxOf(70, 60, 12, 12) });
    const line = drawn(engine, 'line', { x: 150, y: 50 }, { x: 162, y: 50 });
    click(engine, { x: 156, y: 50 });
    drag(engine, { x: 156, y: 50 }, { x: 176, y: 60 });
    expect(shapeById(engine, line)).toMatchObject({ a: { x: 170, y: 60 }, b: { x: 182, y: 60 } });
  });

  it('takes the nearest of two handles within reach', () => {
    const engine = engineWith();
    const id = drawn(engine, 'mosaic', { x: 50, y: 50 }, { x: 80, y: 80 });
    click(engine, { x: 65, y: 65 });
    drag(engine, { x: 80, y: 80 }, { x: 90, y: 100 });
    expect(shapeById(engine, id)).toMatchObject({ box: boxOf(50, 50, 40, 50) });
  });

  it('keeps the ratio of a mosaic that is scaled against the bounds', () => {
    const engine = engineWith();
    const id = drawn(engine, 'mosaic', { x: 300, y: 100 }, { x: 380, y: 140 });
    click(engine, { x: 340, y: 120 });
    drag(engine, { x: 375, y: 135 }, { x: 400, y: 140 }, shift);
    expect(shapeById(engine, id)).toMatchObject({ box: boxOf(300, 100, 100, 50) });
  });

  it('limits a mosaic by the full frame and not by the visible part', () => {
    const doc = docOf(draft.mosaic(boxOf(-30, 40, 100, 50)));
    const dragged = (frame: Box, from: Pt, to: Pt, mods = noMods) => {
      const tool = new SelectTool();
      const { style } = engineWith().snapshot;
      const ctx = { style, scale: 2, bounds, frame, doc, selected: 1, tolerance: 8, measure };
      tool.down(from, mods, ctx);
      return tool.up(to, mods, ctx);
    };
    const larger = boxOf(-60, -20, 500, 400);
    expect(dragged(larger, { x: 30, y: 65 }, { x: 40, y: 65 })).toMatchObject({
      shape: { box: boxOf(-20, 40, 100, 50) },
    });
    expect(dragged(larger, { x: 70, y: 90 }, { x: 170, y: 90 }, shift)).toMatchObject({
      shape: { box: boxOf(-30, 40, 200, 100) },
    });
    expect(dragged(bounds, { x: 30, y: 65 }, { x: 40, y: 65 })).toMatchObject({
      shape: { box: boxOf(10, 40, 70, 50) },
    });
    expect(dragged(bounds, { x: 70, y: 90 }, { x: 140, y: 90 }, shift)).toMatchObject({
      shape: { box: boxOf(0, 40, 140, 100) },
    });
  });

  it('keeps a mosaic inside the bounds and at one pixel or more', () => {
    const engine = engineWith();
    const id = drawn(engine, 'mosaic', { x: 250, y: 150 }, { x: 350, y: 250 });
    click(engine, { x: 300, y: 200 });
    drag(engine, { x: 350, y: 250 }, { x: 900, y: 900 });
    expect(shapeById(engine, id)).toMatchObject({ box: boxOf(250, 150, 150, 150) });
    drag(engine, { x: 250, y: 150 }, { x: 900, y: 900 });
    expect(shapeById(engine, id)).toMatchObject({ box: boxOf(399, 299, 1, 1) });
    engine.undo();
    drag(engine, { x: 250, y: 150 }, { x: 0, y: 140 }, shift);
    expect(shapeById(engine, id)).toMatchObject({ box: boxOf(0, 0, 400, 300) });
  });

  it('resizes lines by their ends and text by its font', () => {
    const engine = engineWith();
    const line = drawn(engine, 'arrow', { x: 50, y: 50 }, { x: 150, y: 50 });
    click(engine, { x: 100, y: 50 });
    drag(engine, { x: 150, y: 50 }, { x: 160, y: 90 });
    expect(shapeById(engine, line)).toMatchObject({ a: { x: 50, y: 50 }, b: { x: 160, y: 90 } });
    const text = written(engine, { x: 40, y: 200 }, 'abcdefgh');
    click(engine, { x: 80, y: 212 });
    drag(engine, { x: 120, y: 225 }, { x: 200, y: 225 });
    expect(shapeById(engine, text)).toMatchObject({ at: { x: 40, y: 200 }, fontPx: 40 });
  });

  it('a handle dragged back to its start leaves no undo step between whole pixels', () => {
    const engine = engineWith();
    const ids = [
      drawn(engine, 'rect', { x: 50.1, y: 60.7 }, { x: 150.3, y: 130.9 }),
      drawn(engine, 'line', { x: 200.1, y: 60.7 }, { x: 300.3, y: 130.9 }),
      drawn(engine, 'step', { x: 330.1, y: 200.7 }, { x: 330.1, y: 200.7 }),
      written(engine, { x: 40.1, y: 220.7 }, 'abcdefgh'),
    ];
    const places = [
      { x: 50.1, y: 95 },
      { x: 250.2, y: 95.8 },
      { x: 330.1, y: 200.7 },
      { x: 80, y: 232 },
    ];
    const before = engine.doc;
    for (const [i, id] of ids.entries()) {
      click(engine, places[i] as Pt);
      expect(engine.snapshot.selected).toBe(id);
      const shape = shapeById(engine, id) as Shape;
      for (const { handle, at } of handlesOf(shape, measure)) {
        for (const mods of [noMods, shift]) {
          engine.pointerDown(at, mods);
          engine.pointerMove({ x: at.x + 20, y: at.y + 20 }, mods);
          engine.pointerUp(at, mods);
          expect(engine.doc === before, `${shape.kind} ${handle}`).toBe(true);
        }
      }
    }
  });

  it('keeps every coordinate finite over random moves and resizes', () => {
    let seed = 20261212;
    const next = (): number => {
      seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
      return seed / 4294967296;
    };
    const engine = withOneOfEach();
    const ids = engine.doc.shapes.map((s) => s.id);
    const initial = structuredClone(engine.doc);
    let steps = 0;
    for (let round = 0; round < 600; round += 1) {
      const before = engine.doc;
      const shape = shapeById(engine, ids[Math.floor(next() * ids.length)] as number) as Shape;
      const handles = handlesOf(shape, measure);
      const { at } = handles[Math.floor(next() * handles.length)] ?? { at: { x: 200, y: 150 } };
      click(engine, at);
      drag(
        engine,
        { x: at.x + next() * 4 - 2, y: at.y + next() * 4 - 2 },
        { x: next() * 800 - 200, y: next() * 600 - 150 },
        next() < 0.3 ? shift : noMods,
      );
      if (engine.doc !== before) steps += 1;
      const numbers = numbersIn(engine.doc);
      if (!numbers.every(Number.isFinite)) throw new Error(`round ${round}: ${shape.kind}`);
      for (const s of engine.doc.shapes) {
        if ('box' in s) expect(Math.min(s.box.width, s.box.height)).toBeGreaterThan(0.999);
      }
      if (steps === 150) {
        for (; steps > 0; steps -= 1) engine.undo();
        expect(engine.doc).toEqual(initial);
      }
    }
    expect(engine.doc.shapes.map((s) => s.id)).toEqual(ids);
    expect(engine.bounds).toEqual(bounds);
    expect(engine.doc.region).toBeNull();
  });
});

describe('deleting', () => {
  it('removes the selected shape in one undo step', () => {
    const engine = engineWith();
    const id = drawn(engine, 'mosaic', { x: 50, y: 50 }, { x: 150, y: 150 });
    drawn(engine, 'rect', { x: 200, y: 50 }, { x: 250, y: 150 });
    const before = structuredClone(engine.doc);
    click(engine, { x: 100, y: 100 });
    engine.deleteSelected();
    expect(engine.doc.shapes.map((s) => s.kind)).toEqual(['rect']);
    expect(engine.snapshot).toMatchObject({ selected: null, canDelete: false, canUndo: true });
    engine.undo();
    expect(engine.doc).toEqual(before);
    click(engine, { x: 100, y: 100 });
    expect(engine.snapshot.selected).toBe(id);
    engine.redo();
    expect(shapeById(engine, id)).toBeUndefined();
    expect(engine.snapshot.selected).toBeNull();
  });

  it('does nothing without a selection or after dispose', () => {
    const engine = engineWith();
    drawn(engine, 'mosaic', { x: 50, y: 50 }, { x: 150, y: 150 });
    const before = engine.doc;
    const listener = vi.fn();
    engine.subscribe(listener);
    engine.deleteSelected();
    expect(listener).not.toHaveBeenCalled();
    click(engine, { x: 100, y: 100 });
    engine.dispose();
    engine.deleteSelected();
    expect(engine.doc).toBe(before);
  });

  it('in the middle of a drag drops the drag', () => {
    const engine = engineWith();
    drawn(engine, 'mosaic', { x: 50, y: 50 }, { x: 150, y: 150 });
    const before = structuredClone(engine.doc);
    const listener = vi.fn();
    engine.subscribe(listener);
    engine.pointerDown({ x: 100, y: 100 }, noMods);
    engine.pointerMove({ x: 130, y: 90 }, noMods);
    engine.deleteSelected();
    expect(listener).toHaveBeenLastCalledWith(expect.anything(), engine.doc, null);
    engine.pointerUp({ x: 130, y: 90 }, noMods);
    expect(engine.doc.shapes).toEqual([]);
    engine.undo();
    expect(engine.doc).toEqual(before);
  });
});

describe('bounds', () => {
  it('are handed out as a copy', () => {
    const engine = engineWith();
    engine.bounds.width = 1;
    expect(engine.bounds).toEqual(bounds);
  });
});
