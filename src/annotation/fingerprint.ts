import type { AnnotationDoc } from './document';
import type { Box, Shape } from './types';

const fingerprints = new WeakMap<Shape, string>();

function inKeyOrder(_key: string, value: unknown): unknown {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) return value;
  return Object.fromEntries(Object.entries(value).sort(([a], [b]) => (a < b ? -1 : 1)));
}

function fingerprint(shape: Shape): string {
  const known = fingerprints.get(shape);
  if (known !== undefined) return known;
  const computed = JSON.stringify({ ...shape, id: undefined }, inKeyOrder);
  fingerprints.set(shape, computed);
  return computed;
}

function sameRegion(a: Box | null, b: Box | null): boolean {
  if (a === null || b === null) return a === b;
  return a.x === b.x && a.y === b.y && a.width === b.width && a.height === b.height;
}

export function sameShape(a: Shape, b: Shape): boolean {
  return a === b || fingerprint(a) === fingerprint(b);
}

export function sameContent(a: AnnotationDoc, b: AnnotationDoc): boolean {
  if (a === b) return true;
  return (
    sameRegion(a.region, b.region) &&
    a.shapes.length === b.shapes.length &&
    a.shapes.every((shape, i) => sameShape(shape, b.shapes[i] as Shape))
  );
}
