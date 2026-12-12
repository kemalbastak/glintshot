import { isBaseShape, type AnnotationDoc } from './document';
import { containsPt, normalizeBox } from './geometry';
import type { Box, Pt, Shape } from './types';

export type MeasureText = (text: string, fontPx: number) => { width: number; height: number };
type ArrowShape = Extract<Shape, { kind: 'arrow' }>;

export function expand(box: Box, by: number): Box {
  return {
    x: box.x - by,
    y: box.y - by,
    width: box.width + 2 * by,
    height: box.height + 2 * by,
  };
}

function pointsBox(points: readonly number[]): Box {
  let left = Number.POSITIVE_INFINITY;
  let top = Number.POSITIVE_INFINITY;
  let right = Number.NEGATIVE_INFINITY;
  let bottom = Number.NEGATIVE_INFINITY;
  for (let i = 0; i < points.length; i += 2) {
    const x = points[i] as number;
    const y = points[i + 1] as number;
    left = Math.min(left, x);
    right = Math.max(right, x);
    top = Math.min(top, y);
    bottom = Math.max(bottom, y);
  }
  return { x: left, y: top, width: right - left, height: bottom - top };
}

function arrowHead({ a, b, headSize }: ArrowShape): readonly [Pt, Pt, Pt] {
  const length = Math.hypot(b.x - a.x, b.y - a.y) || 1;
  const along = { x: (b.x - a.x) / length, y: (b.y - a.y) / length };
  const base = { x: b.x - along.x * headSize, y: b.y - along.y * headSize };
  const half = headSize / 2;
  return [
    b,
    { x: base.x - along.y * half, y: base.y + along.x * half },
    { x: base.x + along.y * half, y: base.y - along.x * half },
  ];
}

export function shapeFrame(s: Shape, m: MeasureText): Box {
  switch (s.kind) {
    case 'rect':
    case 'ellipse':
    case 'mosaic':
    case 'image':
      return { ...s.box };
    case 'line':
    case 'arrow':
      return normalizeBox(s.a, s.b);
    case 'pen':
    case 'highlighter':
      return pointsBox(s.points);
    case 'text':
      return { ...s.at, ...m(s.text, s.fontPx) };
    case 'step':
      return expand({ ...s.center, width: 0, height: 0 }, s.radius);
  }
}

export function shapeBounds(s: Shape, m: MeasureText): Box {
  if (s.kind === 'arrow') {
    const corners = [s.a, ...arrowHead(s)].flatMap(({ x, y }) => [x, y]);
    return expand(pointsBox(corners), s.strokeWidth / 2);
  }
  return expand(shapeFrame(s, m), 'strokeWidth' in s ? s.strokeWidth / 2 : 0);
}

function segmentDistance(p: Pt, ax: number, ay: number, bx: number, by: number): number {
  const dx = bx - ax;
  const dy = by - ay;
  const squared = dx * dx + dy * dy;
  const along = squared === 0 ? 0 : ((p.x - ax) * dx + (p.y - ay) * dy) / squared;
  const t = Math.min(1, Math.max(0, along));
  return Math.hypot(p.x - (ax + t * dx), p.y - (ay + t * dy));
}

function nearPolyline(p: Pt, points: readonly number[], reach: number): boolean {
  let fromX = points[0] as number;
  let fromY = points[1] as number;
  for (let i = 0; i < points.length; i += 2) {
    const toX = points[i] as number;
    const toY = points[i + 1] as number;
    if (segmentDistance(p, fromX, fromY, toX, toY) <= reach) return true;
    fromX = toX;
    fromY = toY;
  }
  return false;
}

function nearTriangle(p: Pt, corners: readonly [Pt, Pt, Pt], reach: number): boolean {
  const turns = corners.map((from, i) => {
    const to = corners[(i + 1) % 3] as Pt;
    return (to.x - from.x) * (p.y - from.y) - (to.y - from.y) * (p.x - from.x);
  });
  if (turns.every((turn) => turn >= 0) || turns.every((turn) => turn <= 0)) return true;
  const outline = [...corners, corners[0]].flatMap(({ x, y }) => [x, y]);
  return nearPolyline(p, outline, reach);
}

function insideEllipse(box: Box, p: Pt): boolean {
  if (!(box.width > 0 && box.height > 0)) return false;
  const x = (p.x - box.x - box.width / 2) / (box.width / 2);
  const y = (p.y - box.y - box.height / 2) / (box.height / 2);
  return x * x + y * y <= 1;
}

function insideRect(box: Box, p: Pt): boolean {
  return box.width >= 0 && box.height >= 0 && containsPt(box, p);
}

function drawnAt(s: Shape, p: Pt, tolerance: number, m: MeasureText): boolean {
  switch (s.kind) {
    case 'rect':
    case 'ellipse': {
      const inside = s.kind === 'rect' ? insideRect : insideEllipse;
      const reach = s.strokeWidth / 2 + tolerance;
      return inside(expand(s.box, reach), p) && !inside(expand(s.box, -reach), p);
    }
    case 'line':
      return segmentDistance(p, s.a.x, s.a.y, s.b.x, s.b.y) <= s.strokeWidth / 2 + tolerance;
    case 'arrow': {
      const reach = s.strokeWidth / 2 + tolerance;
      return (
        segmentDistance(p, s.a.x, s.a.y, s.b.x, s.b.y) <= reach ||
        nearTriangle(p, arrowHead(s), reach)
      );
    }
    case 'pen':
    case 'highlighter':
      return nearPolyline(p, s.points, s.strokeWidth / 2 + tolerance);
    case 'mosaic':
    case 'image':
    case 'text':
      return containsPt(expand(shapeFrame(s, m), tolerance), p);
    case 'step':
      return Math.hypot(p.x - s.center.x, p.y - s.center.y) <= s.radius + tolerance;
  }
}

function surrounds(s: Shape, p: Pt): boolean {
  if (s.kind === 'rect') return insideRect(s.box, p);
  return s.kind === 'ellipse' && insideEllipse(s.box, p);
}

export function hitShape(
  doc: AnnotationDoc,
  p: Pt,
  tolerance: number,
  m: MeasureText,
): Shape | null {
  const topmostFirst = [
    ...doc.shapes.filter(isBaseShape),
    ...doc.shapes.filter((s) => !isBaseShape(s)),
  ].reverse();
  return (
    topmostFirst.find((s) => drawnAt(s, p, tolerance, m)) ??
    topmostFirst.find((s) => surrounds(s, p)) ??
    null
  );
}
