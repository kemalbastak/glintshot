import type { Box, Shape, ShapeDraft, ShapeId } from './types';

export interface AnnotationDoc {
  readonly shapes: readonly Shape[];
  readonly nextId: ShapeId;
  readonly region: Box | null;
}

export const MAX_SHAPES = 1000;

export const emptyDoc: AnnotationDoc = Object.freeze({
  shapes: Object.freeze([]),
  nextId: 1,
  region: null,
});

export function addShape(doc: AnnotationDoc, draft: ShapeDraft): AnnotationDoc {
  if (doc.shapes.length >= MAX_SHAPES) return doc;
  const shape = { ...draft, id: doc.nextId } as Shape;
  return { ...doc, shapes: [...doc.shapes, shape], nextId: doc.nextId + 1 };
}

export function removeShape(doc: AnnotationDoc, id: ShapeId): AnnotationDoc {
  const shapes = doc.shapes.filter((s) => s.id !== id);
  return shapes.length === doc.shapes.length ? doc : { ...doc, shapes };
}

export function replaceShape(doc: AnnotationDoc, shape: Shape): AnnotationDoc {
  if (!doc.shapes.some((s) => s.id === shape.id)) return doc;
  return { ...doc, shapes: doc.shapes.map((s) => (s.id === shape.id ? shape : s)) };
}

export function isBaseShape({ kind }: ShapeDraft): boolean {
  return kind === 'image' || kind === 'mosaic';
}

export function stepNumbers(doc: AnnotationDoc): ReadonlyMap<ShapeId, number> {
  const numbers = new Map<ShapeId, number>();
  for (const shape of doc.shapes) {
    if (shape.kind === 'step') numbers.set(shape.id, numbers.size + 1);
  }
  return numbers;
}
