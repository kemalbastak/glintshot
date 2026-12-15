import { describe, expect, it, vi } from 'vitest';
import { AnnotationEngine } from '../../../src/annotation/engine';
import { MAX_SHAPES } from '../../../src/annotation/document';
import { prepareFrame } from '../../../src/annotation/export';
import type { Modifiers, Pt, ToolId, ToolStyle } from '../../../src/annotation/types';

const noMods: Modifiers = { shift: false, alt: false, meta: false, ctrl: false };
const style: ToolStyle = { color: '#FF5A5F', stroke: 4, fontSizePt: 18, mosaicIntensity: 6 };
const bounds = { x: 0, y: 0, width: 200, height: 100 };

function engineWith(tool: ToolId | null = 'rect'): AnnotationEngine {
  return new AnnotationEngine({ scale: 2, bounds, style, tool });
}

function drag(engine: AnnotationEngine, from: Pt, to: Pt): void {
  engine.pointerDown(from, noMods);
  engine.pointerMove({ x: (from.x + to.x) / 2, y: (from.y + to.y) / 2 }, noMods);
  engine.pointerUp(to, noMods);
}

function frame(): { data: Uint8ClampedArray; width: number; height: number } {
  const data = new Uint8ClampedArray(200 * 100 * 4);
  for (let i = 0; i < data.length; i += 1) data[i] = (i * 31) % 256;
  return { data, width: 200, height: 100 };
}

describe('AnnotationEngine', () => {
  it('selection-move-keeps-annotations', () => {
    const engine = engineWith('rect');
    drag(engine, { x: 10, y: 10 }, { x: 50, y: 40 });
    engine.setTool('mosaic');
    drag(engine, { x: 60, y: 10 }, { x: 90, y: 40 });
    const before = structuredClone(engine.doc);
    const f = frame();
    for (const selection of [
      { x: 0, y: 0, width: 100, height: 60 },
      { x: 40, y: 20, width: 100, height: 60 },
      { x: 40, y: 20, width: 30, height: 10 },
    ]) {
      prepareFrame({ frame: f, selection, doc: engine.doc, scale: 2, retina2x: true });
    }
    expect(engine.doc).toEqual(before);
    expect(engine.doc.shapes[0]).toMatchObject({ box: { x: 10, y: 10, width: 40, height: 30 } });
  });

  it('undo-after-resize-deep-equal', () => {
    const engine = engineWith('ellipse');
    drag(engine, { x: 10, y: 10 }, { x: 50, y: 40 });
    drag(engine, { x: 5, y: 5 }, { x: 25, y: 20 });
    const before = structuredClone(engine.doc.shapes);
    const f = frame();
    prepareFrame({
      frame: f,
      selection: { x: 0, y: 0, width: 120, height: 80 },
      doc: engine.doc,
      scale: 2,
      retina2x: true,
    });
    drag(engine, { x: 30, y: 30 }, { x: 70, y: 60 });
    engine.undo();
    expect(engine.doc.shapes).toEqual(before);
  });

  it('undo and redo of every tool type restore the exact document', () => {
    const engine = engineWith(null);
    const docs = [structuredClone(engine.doc)];
    const tools: ToolId[] = ['rect', 'ellipse', 'line', 'arrow', 'pen', 'highlighter', 'mosaic'];
    for (const [i, tool] of tools.entries()) {
      engine.setTool(tool);
      drag(engine, { x: 5 + i, y: 5 }, { x: 40 + i, y: 30 });
      docs.push(structuredClone(engine.doc));
    }
    engine.setTool('step');
    engine.pointerDown({ x: 9, y: 9 }, noMods);
    engine.pointerUp({ x: 9, y: 9 }, noMods);
    docs.push(structuredClone(engine.doc));
    engine.setTool('text');
    engine.pointerDown({ x: 20, y: 20 }, noMods);
    engine.commitText('hi');
    docs.push(structuredClone(engine.doc));
    expect(engine.doc.shapes.map((s) => s.kind)).toEqual([...tools, 'step', 'text']);
    for (let i = docs.length - 2; i >= 0; i -= 1) {
      engine.undo();
      expect(engine.doc).toEqual(docs[i]);
    }
    for (let i = 1; i < docs.length; i += 1) {
      engine.redo();
      expect(engine.doc).toEqual(docs[i]);
    }
  });

  it('undo with an empty stack is a no-op and reports canUndo false', () => {
    const engine = engineWith();
    const listener = vi.fn();
    engine.subscribe(listener);
    engine.undo();
    engine.redo();
    expect(engine.snapshot).toMatchObject({ canUndo: false, canRedo: false, shapeCount: 0 });
    expect(listener).not.toHaveBeenCalled();
  });

  it('notifies listeners of previews, commits and undo state', () => {
    const engine = engineWith('rect');
    const listener = vi.fn();
    const off = engine.subscribe(listener);
    engine.pointerDown({ x: 1, y: 1 }, noMods);
    engine.pointerMove({ x: 9, y: 9 }, noMods);
    expect(listener).toHaveBeenLastCalledWith(
      expect.objectContaining({ canUndo: false, shapeCount: 0 }),
      engine.doc,
      expect.objectContaining({ kind: 'rect' }),
    );
    engine.pointerUp({ x: 9, y: 9 }, noMods);
    expect(listener).toHaveBeenLastCalledWith(
      expect.objectContaining({ canUndo: true, shapeCount: 1 }),
      engine.doc,
      null,
    );
    off();
    engine.undo();
    expect(listener).toHaveBeenCalledTimes(2);
  });

  it('a drag without extent clears the preview and adds nothing', () => {
    const engine = engineWith('rect');
    const listener = vi.fn();
    engine.subscribe(listener);
    engine.pointerDown({ x: 1, y: 1 }, noMods);
    engine.pointerMove({ x: 9, y: 9 }, noMods);
    engine.pointerMove({ x: 1, y: 1 }, noMods);
    expect(listener).toHaveBeenLastCalledWith(expect.anything(), engine.doc, null);
    engine.pointerUp({ x: 1, y: 1 }, noMods);
    expect(engine.doc.shapes).toEqual([]);
    expect(engine.snapshot.canUndo).toBe(false);
  });

  it('hover moves without a drag do not notify', () => {
    const engine = engineWith('rect');
    const listener = vi.fn();
    engine.subscribe(listener);
    engine.pointerMove({ x: 3, y: 3 }, noMods);
    expect(listener).not.toHaveBeenCalled();
  });

  it('ignores pointers while no tool is active', () => {
    const engine = engineWith(null);
    drag(engine, { x: 1, y: 1 }, { x: 30, y: 30 });
    expect(engine.doc.shapes).toEqual([]);
    expect(engine.snapshot.tool).toBeNull();
  });

  it('colour and stroke apply to shapes created afterwards', () => {
    const engine = engineWith('line');
    drag(engine, { x: 0, y: 0 }, { x: 10, y: 0 });
    engine.setColor('#3DD68C');
    engine.setStroke(7);
    drag(engine, { x: 0, y: 5 }, { x: 10, y: 5 });
    expect(engine.doc.shapes).toMatchObject([
      { color: '#FF5A5F', strokeWidth: 8 },
      { color: '#3DD68C', strokeWidth: 14 },
    ]);
    expect(engine.snapshot.style).toMatchObject({ color: '#3DD68C', stroke: 7 });
  });

  it('rejects invalid colours, strokes and options', () => {
    const engine = engineWith();
    expect(() => engine.setColor('red')).toThrow(RangeError);
    for (const stroke of [0, 61, 4.5, Number.NaN]) {
      expect(() => engine.setStroke(stroke), `${stroke}`).toThrow(RangeError);
    }
    expect(engine.snapshot.style.stroke).toBe(4);
    expect(() => new AnnotationEngine({ scale: 0, bounds, style, tool: null })).toThrow(RangeError);
    expect(
      () => new AnnotationEngine({ scale: 1, bounds: { ...bounds, width: 0 }, style, tool: null }),
    ).toThrow(RangeError);
    expect(
      () => new AnnotationEngine({ scale: 1, bounds, style: { ...style, color: 'x' }, tool: null }),
    ).toThrow(RangeError);
    for (const bad of [
      { fontSizePt: 0 },
      { fontSizePt: Number.NaN },
      { mosaicIntensity: Number.NaN },
    ]) {
      expect(
        () => new AnnotationEngine({ scale: 1, bounds, style: { ...style, ...bad }, tool: null }),
      ).toThrow(RangeError);
    }
  });

  it('switching tools mid-drag cancels the drag', () => {
    const engine = engineWith('rect');
    engine.pointerDown({ x: 1, y: 1 }, noMods);
    engine.pointerMove({ x: 9, y: 9 }, noMods);
    engine.setTool('ellipse');
    engine.pointerUp({ x: 9, y: 9 }, noMods);
    expect(engine.doc.shapes).toEqual([]);
  });

  it('stops adding shapes at MAX_SHAPES without growing history', () => {
    const engine = engineWith('step');
    for (let i = 0; i < MAX_SHAPES + 5; i += 1) {
      engine.pointerDown({ x: 5, y: 5 }, noMods);
      engine.pointerUp({ x: 5, y: 5 }, noMods);
    }
    expect(engine.snapshot.shapeCount).toBe(MAX_SHAPES);
  });

  it('text edits store image coordinates, font px and the current colour', () => {
    const engine = engineWith('text');
    engine.pointerDown({ x: 40, y: 30 }, noMods);
    expect(engine.snapshot.editingText).toEqual({ x: 40, y: 30 });
    engine.pointerUp({ x: 40, y: 30 }, noMods);
    engine.commitText('Merhaba İ ı ş ğ');
    expect(engine.snapshot.editingText).toBeNull();
    expect(engine.doc.shapes).toEqual([
      {
        id: 1,
        kind: 'text',
        at: { x: 40, y: 30 },
        text: 'Merhaba İ ı ş ğ',
        color: '#FF5A5F',
        fontPx: 36,
      },
    ]);
  });

  it('blank text or a cancel adds nothing and commit without an edit is ignored', () => {
    const engine = engineWith('text');
    engine.commitText('ignored');
    engine.pointerDown({ x: 1, y: 1 }, noMods);
    engine.commitText('  \n ');
    engine.pointerDown({ x: 2, y: 2 }, noMods);
    engine.cancelText();
    expect(engine.snapshot.editingText).toBeNull();
    expect(engine.doc.shapes).toEqual([]);
  });

  it('caps text length', () => {
    const engine = engineWith('text');
    engine.pointerDown({ x: 1, y: 1 }, noMods);
    engine.commitText('x'.repeat(5000));
    const shape = engine.doc.shapes[0];
    expect(shape?.kind === 'text' ? shape.text.length : 0).toBe(2000);
  });

  it('a tool change asks the text flush hook first, or drops the edit without one', () => {
    const engine = engineWith('text');
    engine.pointerDown({ x: 1, y: 1 }, noMods);
    engine.setTool('rect');
    expect(engine.snapshot.editingText).toBeNull();
    expect(engine.doc.shapes).toEqual([]);
    engine.setTool('text');
    const flush = vi.fn(() => engine.commitText('kept'));
    engine.setTextFlush(flush);
    engine.pointerDown({ x: 5, y: 5 }, noMods);
    engine.pointerDown({ x: 9, y: 9 }, noMods);
    expect(flush).toHaveBeenCalledTimes(1);
    expect(engine.snapshot.editingText).toEqual({ x: 9, y: 9 });
    engine.setTextFlush(null);
    engine.undo();
    expect(engine.snapshot.editingText).toBeNull();
    expect(engine.doc.shapes).toEqual([]);
  });

  it('dispose stops notifications and pointer input', () => {
    const engine = engineWith('rect');
    const listener = vi.fn();
    engine.subscribe(listener);
    engine.dispose();
    drag(engine, { x: 1, y: 1 }, { x: 30, y: 30 });
    engine.setColor('#111214');
    expect(listener).not.toHaveBeenCalled();
    expect(engine.doc.shapes).toEqual([]);
  });
});
