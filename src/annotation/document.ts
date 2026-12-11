import type { Shape, ShapeDraft, ShapeId } from './types';

export interface AnnotationDoc {
  readonly shapes: readonly Shape[];
  readonly nextId: ShapeId;
}

export const MAX_SHAPES = 1000;

export const emptyDoc: AnnotationDoc = Object.freeze({ shapes: Object.freeze([]), nextId: 1 });

export function addShape(doc: AnnotationDoc, draft: ShapeDraft): AnnotationDoc {
  if (doc.shapes.length >= MAX_SHAPES) return doc;
  const shape = { ...draft, id: doc.nextId } as Shape;
  return { shapes: [...doc.shapes, shape], nextId: doc.nextId + 1 };
}

export function stepNumbers(doc: AnnotationDoc): ReadonlyMap<ShapeId, number> {
  const numbers = new Map<ShapeId, number>();
  for (const shape of doc.shapes) {
    if (shape.kind === 'step') numbers.set(shape.id, numbers.size + 1);
  }
  return numbers;
}
