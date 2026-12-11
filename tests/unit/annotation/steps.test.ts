import { describe, expect, it } from 'vitest';
import { AnnotationEngine } from '../../../src/annotation/engine';
import { MAX_SHAPES, addShape, emptyDoc, stepNumbers } from '../../../src/annotation/document';
import type { AnnotationDoc, ShapeDraft } from '../../../src/annotation';

const noMods = { shift: false, alt: false, meta: false, ctrl: false };
const style = { color: '#FF5A5F', stroke: 'medium' as const, fontSizePt: 18, mosaicIntensity: 6 };
const bounds = { x: 0, y: 0, width: 1000, height: 800 };

function numbers(doc: AnnotationDoc): number[] {
  const map = stepNumbers(doc);
  return doc.shapes.filter((s) => s.kind === 'step').map((s) => map.get(s.id) ?? -1);
}

function placeStep(engine: AnnotationEngine, x: number): void {
  engine.pointerDown({ x, y: 10 }, noMods);
  engine.pointerUp({ x, y: 10 }, noMods);
}

describe('step numbers', () => {
  it('steps-renumber-undo-redo', () => {
    const engine = new AnnotationEngine({ scale: 2, bounds, style, tool: 'step' });
    placeStep(engine, 10);
    placeStep(engine, 20);
    placeStep(engine, 30);
    expect(numbers(engine.doc)).toEqual([1, 2, 3]);
    engine.undo();
    expect(numbers(engine.doc)).toEqual([1, 2]);
    engine.redo();
    expect(numbers(engine.doc)).toEqual([1, 2, 3]);
    engine.undo();
    placeStep(engine, 40);
    expect(numbers(engine.doc)).toEqual([1, 2, 3]);
  });

  it('renumbers when a middle step is gone', () => {
    const step = (x: number): ShapeDraft => ({
      kind: 'step',
      center: { x, y: 0 },
      color: '#FF5A5F',
      radius: 28,
    });
    let doc = addShape(addShape(addShape(emptyDoc, step(1)), step(2)), step(3));
    doc = { ...doc, shapes: doc.shapes.filter((s) => s.id !== 2) };
    expect(numbers(doc)).toEqual([1, 2]);
    expect([...stepNumbers(doc).keys()]).toEqual([1, 3]);
  });

  it('ignores non-step shapes in numbering', () => {
    const doc = addShape(
      addShape(emptyDoc, {
        kind: 'rect',
        box: { x: 0, y: 0, width: 2, height: 2 },
        color: '#FF5A5F',
        strokeWidth: 4,
      }),
      { kind: 'step', center: { x: 0, y: 0 }, color: '#FF5A5F', radius: 28 },
    );
    expect(stepNumbers(doc).get(2)).toBe(1);
    expect(stepNumbers(doc).has(1)).toBe(false);
  });

  it('addShape assigns ids and stops at MAX_SHAPES', () => {
    const draft: ShapeDraft = { kind: 'step', center: { x: 0, y: 0 }, color: '#111214', radius: 1 };
    let doc = emptyDoc;
    for (let i = 0; i < MAX_SHAPES; i += 1) doc = addShape(doc, draft);
    expect(doc.shapes).toHaveLength(MAX_SHAPES);
    expect(doc.shapes[0]?.id).toBe(1);
    expect(addShape(doc, draft)).toBe(doc);
  });
});
