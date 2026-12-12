import type { AnnotationDoc } from './document';
import { intersect, isFiniteBox, roundBox } from './geometry';
import { expand, shapeBounds, type MeasureText } from './hit-test';
import { PEN_TENSION } from './style';
import { moveShape } from './transform';
import type { Box, Shape } from './types';

export const MIN_CROP_PX = 8;

export function clampCrop(b: Box, bounds: Box): Box | null {
  const crop = isFiniteBox(b) ? intersect(roundBox(b), bounds) : null;
  return crop && crop.width >= MIN_CROP_PX && crop.height >= MIN_CROP_PX ? crop : null;
}

function longestSegment(points: readonly number[]): number {
  let longest = 0;
  for (let i = 2; i < points.length; i += 2) {
    const dx = (points[i] as number) - (points[i - 2] as number);
    const dy = (points[i + 1] as number) - (points[i - 1] as number);
    longest = Math.max(longest, Math.hypot(dx, dy));
  }
  return longest;
}

function reachOf(shape: Shape, m: MeasureText): Box {
  const bounds = shapeBounds(shape, m);
  const isCurved = shape.kind === 'pen' && shape.points.length > 4;
  return isCurved ? expand(bounds, PEN_TENSION * longestSegment(shape.points)) : bounds;
}

export function applyCrop(doc: AnnotationDoc, crop: Box, m: MeasureText): AnnotationDoc {
  const staysInDocument = (shape: Shape): boolean =>
    shape.kind === 'mosaic' || intersect(reachOf(shape, m), crop) !== null;
  const keepsOrigin = crop.x === 0 && crop.y === 0;
  const rebased = (shape: Shape): Shape =>
    keepsOrigin ? shape : moveShape(shape, -crop.x, -crop.y);
  return {
    ...doc,
    shapes: doc.shapes.filter(staysInDocument).map(rebased),
    region: {
      ...crop,
      x: (doc.region?.x ?? 0) + crop.x,
      y: (doc.region?.y ?? 0) + crop.y,
    },
  };
}
