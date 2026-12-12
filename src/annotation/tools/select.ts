import { directions, moveWithin } from '../box-handles';
import type { AnnotationDoc } from '../document';
import { clampPt, intersect } from '../geometry';
import { hitShape, shapeFrame } from '../hit-test';
import { handlesOf, moveShape, resizeShape, type ShapeHandle } from '../transform';
import type { Box, Modifiers, Pt, Shape } from '../types';
import { NONE } from './drag';
import type { ToolContext, ToolController, ToolOutcome } from './tool';

const HANDLE_REACH_IN_TOLERANCES = 2;
const DRAG_START_IN_TOLERANCES = 1 / 4;

interface GrabbedHandle {
  handle: ShapeHandle;
  at: Pt;
}

interface Drag {
  shape: Shape;
  grabbed: GrabbedHandle | null;
  from: Pt;
  started: boolean;
}

function withinSpan(pointer: number, centre: number, outward: number, side: number, reach: number) {
  if (outward === 0) return Math.abs(pointer - centre) <= reach;
  const depth = (centre - pointer) * outward;
  return depth >= -reach && depth <= Math.min(reach, side / 3);
}

function withinReach(
  { handle, at }: GrabbedHandle,
  p: Pt,
  shape: Shape,
  frame: Box,
  reach: number,
): boolean {
  if (handle !== 'a' && handle !== 'b') {
    const outward = directions(handle);
    return (
      withinSpan(p.x, at.x, outward.x, frame.width, reach) &&
      withinSpan(p.y, at.y, outward.y, frame.height, reach)
    );
  }
  if (shape.kind !== 'line' && shape.kind !== 'arrow') return false;
  const other = handle === 'a' ? shape.b : shape.a;
  const length = Math.hypot(at.x - other.x, at.y - other.y);
  const depth = ((at.x - p.x) * (at.x - other.x) + (at.y - p.y) * (at.y - other.y)) / length;
  return Math.hypot(p.x - at.x, p.y - at.y) <= reach && depth <= length / 3;
}

function handleAt(shape: Shape, p: Pt, ctx: ToolContext): GrabbedHandle | null {
  const reach = HANDLE_REACH_IN_TOLERANCES * ctx.tolerance;
  const frame = shapeFrame(shape, ctx.measure);
  let nearest: GrabbedHandle | null = null;
  let best = Number.POSITIVE_INFINITY;
  for (const candidate of handlesOf(shape, ctx.measure)) {
    const distance = Math.hypot(p.x - candidate.at.x, p.y - candidate.at.y);
    if (distance < best && withinReach(candidate, p, shape, frame, reach)) {
      nearest = candidate;
      best = distance;
    }
  }
  return nearest;
}

function clipped(shape: Shape, frame: Box): Shape {
  if (shape.kind !== 'mosaic') return shape;
  return {
    ...shape,
    box: intersect(shape.box, frame) ?? moveWithin(shape.box, shape.box, frame),
  };
}

function moved(shape: Shape, dx: number, dy: number, frame: Box): Shape {
  const next = moveShape(clipped(shape, frame), dx, dy);
  return next.kind === 'mosaic' ? { ...next, box: moveWithin(next.box, next.box, frame) } : next;
}

function withoutHiddenMosaics({ doc, bounds }: ToolContext): AnnotationDoc {
  const isVisible = (s: Shape) => s.kind !== 'mosaic' || intersect(s.box, bounds) !== null;
  return { ...doc, shapes: doc.shapes.filter(isVisible) };
}

export class SelectTool implements ToolController {
  readonly id = 'select' as const;
  private drag: Drag | null = null;

  down(p: Pt, _m: Modifiers, ctx: ToolContext): ToolOutcome {
    const selected = ctx.doc.shapes.find((s) => s.id === ctx.selected);
    const grabbed = selected ? handleAt(selected, p, ctx) : null;
    const shape =
      selected && grabbed
        ? selected
        : hitShape(withoutHiddenMosaics(ctx), p, ctx.tolerance, ctx.measure);
    this.drag = shape && { shape, grabbed, from: clampPt(p, ctx.bounds), started: false };
    return { kind: 'select', id: shape?.id ?? null };
  }

  move(p: Pt, m: Modifiers, ctx: ToolContext): ToolOutcome {
    const shape = this.transformed(p, m, ctx);
    return shape ? { kind: 'transform', shape, done: false } : NONE;
  }

  up(p: Pt, m: Modifiers, ctx: ToolContext): ToolOutcome {
    const shape = this.transformed(p, m, ctx);
    this.cancel();
    return shape ? { kind: 'transform', shape, done: true } : NONE;
  }

  cancel(): void {
    this.drag = null;
  }

  private transformed(p: Pt, m: Modifiers, ctx: ToolContext): Shape | null {
    const { drag } = this;
    if (!drag) return null;
    const { x, y } = clampPt(p, ctx.bounds);
    const dx = x - drag.from.x;
    const dy = y - drag.from.y;
    const distance = Math.hypot(dx, dy);
    drag.started ||= distance > 0 && distance >= DRAG_START_IN_TOLERANCES * ctx.tolerance;
    if (!drag.started) return null;
    if (distance === 0) return drag.shape;
    if (!drag.grabbed) return moved(drag.shape, dx, dy, ctx.frame);
    const { handle, at } = drag.grabbed;
    const to = { x: at.x + dx, y: at.y + dy };
    if (drag.shape.kind !== 'mosaic') return resizeShape(drag.shape, handle, to, m, ctx.measure);
    const start = clipped(drag.shape, ctx.frame);
    const next = resizeShape(start, handle, clampPt(to, ctx.frame), m, ctx.measure);
    return clipped(next, ctx.frame);
  }
}
