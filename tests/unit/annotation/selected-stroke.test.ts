import { describe, expect, it, vi } from 'vitest';
import type { AnnotationEngine, Shape, ShapePreview, ToolId } from '../../../src/annotation';
import { click, drawn, engineWith, shapeById, written } from '../../setup/engine';
import { noMods } from '../../setup/shapes';

const from = { x: 50, y: 50 };
const to = { x: 150, y: 120 };

function withSelected(tool: ToolId) {
  const engine = engineWith();
  const id = tool === 'text' ? written(engine, from, 'Note') : drawn(engine, tool, from, to);
  const shape = shapeById(engine, id);
  click(engine, tool === 'ellipse' ? { x: 50, y: 85 } : from);
  expect(engine.snapshot.selected).toBe(id);
  const painted: Array<ShapePreview | null> = [];
  engine.subscribe((_snapshot, _doc, preview) => painted.push(preview));
  return { engine, id, shape, painted };
}

function undoSteps(engine: AnnotationEngine): number {
  let steps = 0;
  while (engine.snapshot.canUndo) {
    engine.undo();
    steps += 1;
  }
  return steps;
}

const widthOf = (shape: ShapePreview | Shape | null | undefined) =>
  shape && 'strokeWidth' in shape ? shape.strokeWidth : null;

describe('the thickness of the selected shape', () => {
  it.each([
    ['rect', 8, [10, 60]],
    ['ellipse', 8, [10, 60]],
    ['line', 8, [10, 60]],
    ['arrow', 8, [10, 60]],
    ['pen', 8, [10, 60]],
    ['highlighter', 32, [40, 148]],
  ] as const)('%s: follows the drag and is one undo step', (tool, before, during) => {
    const { engine, id, shape, painted } = withSelected(tool);
    const { doc } = engine;
    engine.previewStroke(id, 5);
    engine.previewStroke(id, 30);
    expect(painted.map(widthOf)).toEqual(during);
    expect(engine.doc).toBe(doc);
    expect(engine.snapshot.selectedStroke).toBe(4);
    engine.commitStroke(id, 30);
    expect(painted.at(-1)).toBeNull();
    const restyled = shapeById(engine, id);
    expect(restyled).toEqual({
      ...shape,
      strokeWidth: during[1],
      ...(tool === 'arrow' && { headSize: 114 }),
    });
    expect(engine.snapshot).toMatchObject({ selected: id, selectedStroke: 30 });
    engine.undo();
    expect(widthOf(shapeById(engine, id))).toBe(before);
    expect(shapeById(engine, id)).toEqual(shape);
    engine.redo();
    expect(shapeById(engine, id)).toEqual(restyled);
    expect(undoSteps(engine)).toBe(2);
  });

  it('is in the snapshot only while a shape with a line is selected', () => {
    const { engine } = withSelected('line');
    engine.setStroke(12);
    expect(engine.snapshot.selectedStroke).toBe(4);
    engine.deselect();
    expect(engine.snapshot.selectedStroke).toBeNull();
    for (const tool of ['text', 'step', 'mosaic'] as const) {
      expect(withSelected(tool).engine.snapshot.selectedStroke, tool).toBeNull();
    }
  });

  it('does nothing to a shape without a line or one that is not there', () => {
    const { engine, id, painted } = withSelected('text');
    const { doc } = engine;
    for (const target of [id, 99]) {
      engine.previewStroke(target, 5);
      engine.commitStroke(target, 5);
    }
    expect(painted).toEqual([]);
    expect(engine.doc).toBe(doc);
  });

  it('there and back leaves neither a preview nor an undo step', () => {
    const { engine, id, painted } = withSelected('line');
    const { doc } = engine;
    engine.previewStroke(id, 30);
    engine.previewStroke(id, 4);
    expect(painted.map(widthOf)).toEqual([60, null]);
    engine.commitStroke(id, 4);
    expect(painted).toHaveLength(2);
    expect(engine.doc).toBe(doc);
  });

  it.each<[string, (engine: AnnotationEngine) => void, number]>([
    ['deselect', (engine) => engine.deselect(), 1],
    ['a tool change', (engine) => engine.setTool('rect'), 1],
    ['undo', (engine) => engine.undo(), 0],
    ['delete', (engine) => engine.deleteSelected(), 0],
    ['crop', (engine) => void engine.crop({ x: 0, y: 0, width: 300, height: 200 }), 1],
    ['a click beside it', (engine) => click(engine, { x: 300, y: 250 }), 1],
  ])('%s drops the preview', (_name, interrupt, shapes) => {
    const { engine, id, painted } = withSelected('line');
    engine.previewStroke(id, 30);
    interrupt(engine);
    expect(painted.at(-1)).toBeNull();
    expect(engine.doc.shapes.map(widthOf)).toEqual(Array.from({ length: shapes }, () => 8));
  });

  it('drops a move of the shape that is under way', () => {
    const { engine, id } = withSelected('line');
    engine.pointerDown(from, noMods);
    engine.pointerMove({ x: 90, y: 90 }, noMods);
    engine.previewStroke(id, 30);
    engine.pointerUp({ x: 90, y: 90 }, noMods);
    expect(shapeById(engine, id)).toMatchObject({ a: from, b: to, strokeWidth: 8 });
  });

  it('refuses a thickness outside the range and is silent after dispose', () => {
    const { engine, id } = withSelected('line');
    for (const pt of [0, 61, 4.5]) {
      expect(() => engine.previewStroke(id, pt)).toThrow(new RangeError(`stroke ${pt}`));
      expect(() => engine.commitStroke(id, pt)).toThrow(new RangeError(`stroke ${pt}`));
    }
    const { doc } = engine;
    const listener = vi.fn();
    engine.dispose();
    engine.subscribe(listener);
    engine.previewStroke(id, 30);
    engine.commitStroke(id, 30);
    expect(listener).not.toHaveBeenCalled();
    expect(engine.doc).toBe(doc);
  });
});
