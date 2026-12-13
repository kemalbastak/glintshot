import { describe, expect, it, vi } from 'vitest';
import type { AnnotationEngine, ArrowStyle, ShapeId } from '../../../src/annotation';
import { click, drag, drawn, engineWith, shapeById } from '../../setup/engine';
import { noMods } from '../../setup/shapes';

const from = { x: 50, y: 50 };
const to = { x: 150, y: 50 };
const unstyled = { fontSizePt: 18, mosaicIntensity: 6 };

function withArrow(arrowStyle?: ArrowStyle): { engine: AnnotationEngine; id: ShapeId } {
  const engine = engineWith();
  if (arrowStyle) engine.setDefaults({ ...unstyled, arrowStyle });
  const id = drawn(engine, 'arrow', from, to);
  click(engine, from);
  return { engine, id };
}

function undoSteps(engine: AnnotationEngine): number {
  let steps = 0;
  while (engine.snapshot.canUndo) {
    engine.undo();
    steps += 1;
  }
  return steps;
}

describe('the style of the selected arrow', () => {
  it('is in the snapshot only while one arrow is selected', () => {
    const { engine } = withArrow('double');
    expect(engine.snapshot.selectedArrow).toBe('double');
    engine.deselect();
    expect(engine.snapshot.selectedArrow).toBeNull();
    drawn(engine, 'line', { x: 50, y: 150 }, { x: 150, y: 150 });
    click(engine, { x: 50, y: 150 });
    expect(engine.snapshot.selected).not.toBeNull();
    expect(engine.snapshot.selectedArrow).toBeNull();
    expect(withArrow().engine.snapshot.selectedArrow).toBe('straight');
  });

  it('changes there and back to the same shape, one undo step for each change', () => {
    const { engine, id } = withArrow('curved');
    const original = engine.doc;
    engine.setArrowStyle(id, 'straight');
    expect(shapeById(engine, id)).toEqual({ ...original.shapes[0], style: 'straight' });
    expect(engine.snapshot).toMatchObject({ selected: id, selectedArrow: 'straight' });
    const straight = engine.doc;
    engine.setArrowStyle(id, 'curved');
    expect(engine.doc).toEqual(original);
    engine.undo();
    expect(engine.doc).toEqual(straight);
    expect(engine.snapshot.selectedArrow).toBe('straight');
    engine.redo();
    expect(engine.doc).toEqual(original);
    expect(undoSteps(engine)).toBe(3);
  });

  it('gives the default bend to an arrow that was never curved', () => {
    const { engine, id } = withArrow();
    expect(shapeById(engine, id)).not.toHaveProperty('bend');
    engine.setArrowStyle(id, 'curved');
    expect(shapeById(engine, id)).toMatchObject({ style: 'curved', bend: 0.2 });
  });

  it('leaves the style of the next arrow alone', () => {
    const { engine, id } = withArrow('curved');
    engine.setArrowStyle(id, 'double');
    drawn(engine, 'arrow', { x: 50, y: 150 }, { x: 150, y: 150 });
    expect(engine.doc.shapes).toMatchObject([{ style: 'double' }, { style: 'curved' }]);
  });

  it('commits and reports nothing for the current style, another shape or after dispose', () => {
    const { engine, id } = withArrow();
    const line = drawn(engine, 'line', { x: 50, y: 150 }, { x: 150, y: 150 });
    const { doc } = engine;
    const listener = vi.fn();
    engine.subscribe(listener);
    engine.setArrowStyle(id, 'straight');
    engine.setArrowStyle(line, 'curved');
    engine.setArrowStyle(99, 'curved');
    expect(listener).not.toHaveBeenCalled();
    expect(engine.doc).toBe(doc);
    engine.dispose();
    engine.setArrowStyle(id, 'curved');
    expect(engine.doc).toBe(doc);
  });

  it('drops a drag that is under way, which would bring the old style back', () => {
    const { engine, id } = withArrow('curved');
    engine.pointerDown({ x: 100, y: 40 }, noMods);
    engine.pointerMove({ x: 120, y: 80 }, noMods);
    engine.setArrowStyle(id, 'double');
    engine.pointerUp({ x: 120, y: 80 }, noMods);
    expect(shapeById(engine, id)).toMatchObject({ a: from, b: to, style: 'double' });
    expect(undoSteps(engine)).toBe(2);
  });

  it('refuses a style it does not know', () => {
    const { engine, id } = withArrow();
    const unknown = 'wavy' as string as ArrowStyle;
    expect(() => engine.setArrowStyle(id, unknown)).toThrow(new RangeError('arrow style wavy'));
    expect(() => engine.setDefaults({ ...unstyled, arrowStyle: unknown })).toThrow(
      new RangeError('arrow style wavy'),
    );
  });
});

it('a new default style reaches the next arrow and stays when none is given', () => {
  const engine = engineWith('arrow');
  engine.setDefaults({ ...unstyled, arrowStyle: 'curved' });
  drag(engine, from, to);
  engine.setDefaults(unstyled);
  drag(engine, { x: 50, y: 150 }, { x: 150, y: 150 });
  expect(engine.doc.shapes).toMatchObject([{ style: 'curved' }, { style: 'curved' }]);
});
