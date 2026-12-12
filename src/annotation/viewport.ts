import type { Pt } from './types';

export const ZOOM_STEPS = [0.1, 0.25, 0.5, 1, 2, 4, 8] as const;

export interface Viewport {
  zoom: number;
  x: number;
  y: number;
}

export interface ViewSize {
  width: number;
  height: number;
}

const MIN_VISIBLE_PX = 32;
const STEP_TOLERANCE = 1e-3;
const SMALLEST_STEP = Math.min(...ZOOM_STEPS);
const LARGEST_STEP = Math.max(...ZOOM_STEPS);

export function fitViewport(image: ViewSize, view: ViewSize): Viewport {
  const largest = Math.min(1, view.width / image.width, view.height / image.height);
  const zoom = largest > 0 ? largest : 1;
  return {
    zoom,
    x: (view.width - image.width * zoom) / 2,
    y: (view.height - image.height * zoom) / 2,
  };
}

export function toImage(v: Viewport, p: Pt): Pt {
  return { x: (p.x - v.x) / v.zoom, y: (p.y - v.y) / v.zoom };
}

export function toScreen(v: Viewport, p: Pt): Pt {
  return { x: p.x * v.zoom + v.x, y: p.y * v.zoom + v.y };
}

function reachable(at: number, length: number, view: number): number {
  const visible = Math.min(MIN_VISIBLE_PX, length, view);
  return Math.min(view - visible, Math.max(visible - length, at));
}

function keptInView(v: Viewport, image: ViewSize, view: ViewSize): Viewport {
  return {
    zoom: v.zoom,
    x: reachable(v.x, image.width * v.zoom, view.width),
    y: reachable(v.y, image.height * v.zoom, view.height),
  };
}

export function zoomAt(
  v: Viewport,
  zoom: number,
  anchor: Pt,
  image: ViewSize,
  view: ViewSize,
): Viewport {
  const smallest = Math.min(SMALLEST_STEP, fitViewport(image, view).zoom);
  const next = Math.min(LARGEST_STEP, Math.max(smallest, zoom));
  const fixed = toImage(v, anchor);
  return keptInView(
    { zoom: next, x: anchor.x - fixed.x * next, y: anchor.y - fixed.y * next },
    image,
    view,
  );
}

export function zoomStep(current: number, dir: 1 | -1): number {
  const next =
    dir === 1
      ? ZOOM_STEPS.find((step) => step > current * (1 + STEP_TOLERANCE))
      : ZOOM_STEPS.filter((step) => step < current * (1 - STEP_TOLERANCE)).at(-1);
  return next ?? current;
}

export function panBy(
  v: Viewport,
  dx: number,
  dy: number,
  image: ViewSize,
  view: ViewSize,
): Viewport {
  return keptInView({ ...v, x: v.x + dx, y: v.y + dy }, image, view);
}
