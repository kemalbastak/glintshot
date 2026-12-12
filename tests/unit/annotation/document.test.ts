import { describe, expect, it } from 'vitest';
import {
  addShape,
  emptyDoc,
  removeShape,
  replaceShape,
  type AnnotationDoc,
} from '../../../src/annotation/document';
import type { Shape, ShapeDraft } from '../../../src/annotation/types';

const rect = (x: number): ShapeDraft => ({
  kind: 'rect',
  box: { x, y: 0, width: 10, height: 10 },
  color: '#FF5A5F',
  strokeWidth: 4,
});

const region = { x: 5, y: 6, width: 70, height: 80 };
const cropped: AnnotationDoc = { ...emptyDoc, region };

function threeRects(): AnnotationDoc {
  return [rect(1), rect(2), rect(3)].reduce(addShape, cropped);
}

describe('annotation document', () => {
  it('starts without a region and keeps the region when a shape is added', () => {
    expect(emptyDoc.region).toBeNull();
    expect(addShape(emptyDoc, rect(1)).region).toBeNull();
    expect(addShape(cropped, rect(1)).region).toEqual(region);
  });

  it('removes one shape and keeps the order, the ids, the next id and the region', () => {
    const doc = threeRects();
    const before = structuredClone(doc);
    const removed = removeShape(doc, 2);
    expect(removed.shapes.map((s) => s.id)).toEqual([1, 3]);
    expect(removed).toMatchObject({ nextId: 4, region });
    expect(doc).toEqual(before);
    expect(removeShape(doc, 9)).toBe(doc);
  });

  it('replaces a shape in place and leaves the other shapes untouched', () => {
    const doc = threeRects();
    const moved = { ...rect(40), id: 2 } as Shape;
    const replaced = replaceShape(doc, moved);
    expect(replaced.shapes).toEqual([doc.shapes[0], moved, doc.shapes[2]]);
    expect(replaced.shapes[0]).toBe(doc.shapes[0]);
    expect(replaced).toMatchObject({ nextId: 4, region });
    expect(replaceShape(doc, { ...moved, id: 9 })).toBe(doc);
  });
});
