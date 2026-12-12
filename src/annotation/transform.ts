import {
  HANDLES,
  anchorOf,
  directions,
  handlePoint,
  resizeFree,
  type Direction,
  type Handle,
} from './box-handles';
import { roundBox, snapAngle } from './geometry';
import { shapeFrame, type MeasureText } from './hit-test';
import { SNAP_STEP_RAD } from './tools/line';
import type { Box, Modifiers, Pt, Shape } from './types';

export type ShapeHandle = Handle | 'a' | 'b';
type BoxShape = Extract<Shape, { box: Box }>;
type LineShape = Extract<Shape, { a: Pt }>;
type StrokeShape = Extract<Shape, { points: readonly number[] }>;
type TextShape = Extract<Shape, { kind: 'text' }>;
type StepShape = Extract<Shape, { kind: 'step' }>;

const MIN_SIZE_PX = 1;

function isCorner(handle: Handle): boolean {
  const { x, y } = directions(handle);
  return x !== 0 && y !== 0;
}

function handlesOn(frame: Box, wanted: (handle: Handle) => boolean) {
  return HANDLES.filter(wanted).map((handle) => ({ handle, at: handlePoint(frame, handle) }));
}

export function handlesOf(s: Shape, m: MeasureText): readonly { handle: ShapeHandle; at: Pt }[] {
  const frame = shapeFrame(s, m);
  switch (s.kind) {
    case 'line':
    case 'arrow':
      return [
        { handle: 'a', at: { ...s.a } },
        { handle: 'b', at: { ...s.b } },
      ];
    case 'text':
    case 'step':
      return handlesOn(frame, isCorner);
    case 'pen':
    case 'highlighter':
      return handlesOn(frame, (handle) => {
        const { x, y } = directions(handle);
        return (x === 0 || frame.width > 0) && (y === 0 || frame.height > 0);
      });
    default:
      return handlesOn(frame, () => true);
  }
}

function shift(p: Pt, dx: number, dy: number): Pt {
  return { x: p.x + dx, y: p.y + dy };
}

export function moveShape(s: Shape, dx: number, dy: number): Shape {
  switch (s.kind) {
    case 'rect':
    case 'ellipse':
    case 'image':
      return { ...s, box: { ...s.box, ...shift(s.box, dx, dy) } };
    case 'mosaic':
      return { ...s, box: roundBox({ ...s.box, ...shift(s.box, dx, dy) }) };
    case 'line':
    case 'arrow':
      return { ...s, a: shift(s.a, dx, dy), b: shift(s.b, dx, dy) };
    case 'pen':
    case 'highlighter':
      return { ...s, points: s.points.map((v, i) => v + (i % 2 === 0 ? dx : dy)) };
    case 'text':
      return { ...s, at: shift(s.at, dx, dy) };
    case 'step':
      return { ...s, center: shift(s.center, dx, dy) };
  }
}

function atLeastOnePixel(start: Box, resized: Box, handle: Handle): Box {
  const side = directions(handle);
  const anchor = anchorOf(start, handle);
  const collapsedX = side.x !== 0 && resized.width < MIN_SIZE_PX;
  const collapsedY = side.y !== 0 && resized.height < MIN_SIZE_PX;
  return {
    x: collapsedX ? anchor.x - (side.x < 0 ? MIN_SIZE_PX : 0) : resized.x,
    y: collapsedY ? anchor.y - (side.y < 0 ? MIN_SIZE_PX : 0) : resized.y,
    width: collapsedX ? MIN_SIZE_PX : resized.width,
    height: collapsedY ? MIN_SIZE_PX : resized.height,
  };
}

function cornerScale(start: Box, handle: Handle, to: Pt): number {
  const side = directions(handle);
  const anchor = anchorOf(start, handle);
  return Math.max(
    ((to.x - anchor.x) * side.x) / start.width,
    ((to.y - anchor.y) * side.y) / start.height,
    MIN_SIZE_PX / Math.min(start.width, start.height),
  );
}

function besideAnchor(anchor: number, side: Direction, length: number): number {
  return side < 0 ? anchor - length : anchor;
}

function placedAtAnchor(start: Box, handle: Handle, size: { width: number; height: number }): Box {
  const side = directions(handle);
  const anchor = anchorOf(start, handle);
  return {
    x: besideAnchor(anchor.x, side.x, size.width),
    y: besideAnchor(anchor.y, side.y, size.height),
    ...size,
  };
}

function resizeBox(start: Box, handle: Handle, to: Pt, keepRatio: boolean): Box {
  if (keepRatio && isCorner(handle) && start.width > 0 && start.height > 0) {
    const scale = cornerScale(start, handle, to);
    return placedAtAnchor(start, handle, {
      width: start.width * scale,
      height: start.height * scale,
    });
  }
  return atLeastOnePixel(start, resizeFree(start, handle, to), handle);
}

function resizeBoxShape(s: BoxShape, handle: Handle, to: Pt, mods: Modifiers): Shape {
  const box = resizeBox(s.box, handle, to, mods.shift || s.kind === 'image');
  return { ...s, box: s.kind === 'mosaic' ? roundBox(box) : box };
}

function resizeLine(s: LineShape, handle: 'a' | 'b', to: Pt, mods: Modifiers): Shape {
  const fixed = handle === 'a' ? s.b : s.a;
  const end = mods.shift ? snapAngle(fixed, to, SNAP_STEP_RAD) : to;
  if (Math.hypot(end.x - fixed.x, end.y - fixed.y) >= MIN_SIZE_PX) return { ...s, [handle]: end };
  const dx = s[handle].x - fixed.x;
  const dy = s[handle].y - fixed.y;
  const length = Math.hypot(dx, dy);
  if (length === 0) return s;
  return { ...s, [handle]: shift(fixed, dx / length, dy / length) };
}

function resizeStroke(s: StrokeShape, frame: Box, handle: Handle, to: Pt, mods: Modifiers): Shape {
  const next = resizeBox(frame, handle, to, mods.shift);
  const scaleX = frame.width > 0 ? next.width / frame.width : null;
  const scaleY = frame.height > 0 ? next.height / frame.height : null;
  const points = s.points.map((v, i) => {
    if (i % 2 === 0) return scaleX === null ? v : next.x + (v - frame.x) * scaleX;
    return scaleY === null ? v : next.y + (v - frame.y) * scaleY;
  });
  return { ...s, points };
}

function resizeText(s: TextShape, frame: Box, handle: Handle, to: Pt, m: MeasureText): Shape {
  if (!isCorner(handle) || !(frame.width > 0 && frame.height > 0)) return s;
  const fontPx = Math.max(MIN_SIZE_PX, s.fontPx * cornerScale(frame, handle, to));
  const { x, y } = placedAtAnchor(frame, handle, m(s.text, fontPx));
  return { ...s, at: { x, y }, fontPx };
}

function resizeStep(s: StepShape, handle: Handle, to: Pt): Shape {
  if (!isCorner(handle)) return s;
  const reach = Math.max(Math.abs(to.x - s.center.x), Math.abs(to.y - s.center.y));
  return { ...s, radius: Math.max(MIN_SIZE_PX / 2, reach) };
}

export function resizeShape(
  s: Shape,
  handle: ShapeHandle,
  to: Pt,
  mods: Modifiers,
  m: MeasureText,
): Shape {
  if (handle === 'a' || handle === 'b') {
    return s.kind === 'line' || s.kind === 'arrow' ? resizeLine(s, handle, to, mods) : s;
  }
  switch (s.kind) {
    case 'line':
    case 'arrow':
      return s;
    case 'pen':
    case 'highlighter':
      return resizeStroke(s, shapeFrame(s, m), handle, to, mods);
    case 'text':
      return resizeText(s, shapeFrame(s, m), handle, to, m);
    case 'step':
      return resizeStep(s, handle, to);
    default:
      return resizeBoxShape(s, handle, to, mods);
  }
}
