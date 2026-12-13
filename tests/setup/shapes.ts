import { addShape, emptyDoc, type AnnotationDoc, type MeasureText } from '../../src/annotation';
import type { Box, Modifiers, MosaicMode, Pt, Shape, ShapeDraft } from '../../src/annotation';

const color = '#FF5A5F';

export const noMods: Modifiers = { shift: false, alt: false, meta: false, ctrl: false };
export const shift: Modifiers = { ...noMods, shift: true };

export const measure: MeasureText = (text, fontPx) => {
  const lines = text.split('\n');
  return {
    width: Math.max(...lines.map((line) => line.length)) * fontPx * 0.5,
    height: lines.length * fontPx * 1.25,
  };
};

export const boxOf = (x: number, y: number, width: number, height: number): Box => ({
  x,
  y,
  width,
  height,
});

type MosaicDraft = Extract<ShapeDraft, { kind: 'mosaic' }>;
type ArrowDraft = Extract<ShapeDraft, { kind: 'arrow' }>;

export const arrowOf = (a: Pt, b: Pt, over: Partial<ArrowDraft> = {}): ArrowDraft => ({
  kind: 'arrow',
  a,
  b,
  color,
  strokeWidth: 4,
  headSize: 22,
  ...over,
});

export const draft = {
  rect: (box: Box): ShapeDraft => ({ kind: 'rect', box, color, strokeWidth: 4 }),
  ellipse: (box: Box): ShapeDraft => ({ kind: 'ellipse', box, color, strokeWidth: 4 }),
  line: (a: Pt, b: Pt): ShapeDraft => ({ kind: 'line', a, b, color, strokeWidth: 4 }),
  arrow: arrowOf,
  pen: (...points: number[]): ShapeDraft => ({ kind: 'pen', points, color, strokeWidth: 4 }),
  highlighter: (...points: number[]): ShapeDraft => ({
    kind: 'highlighter',
    points,
    color,
    strokeWidth: 16,
  }),
  mosaic: (box: Box, mode?: MosaicMode, fill = color): MosaicDraft => ({
    kind: 'mosaic',
    box,
    block: 12,
    ...(mode && { mode }),
    ...(mode === 'solid' && { color: fill }),
  }),
  image: (box: Box): ShapeDraft => ({ kind: 'image', box, asset: 1 }),
  text: (at: Pt, text: string, fontPx = 20): ShapeDraft => ({
    kind: 'text',
    at,
    text,
    color,
    fontPx,
  }),
  step: (center: Pt): ShapeDraft => ({ kind: 'step', center, color, radius: 28 }),
};

export function alongCurve({ a, b, bend = 0.2 }: ArrowDraft, t: number): { at: Pt; normal: Pt } {
  const control = {
    x: (a.x + b.x) / 2 + bend * (b.y - a.y),
    y: (a.y + b.y) / 2 - bend * (b.x - a.x),
  };
  const mix = (from: number, over: number, to: number): number =>
    (1 - t) ** 2 * from + 2 * t * (1 - t) * over + t ** 2 * to;
  const slope = (from: number, over: number, to: number): number =>
    (1 - t) * (over - from) + t * (to - over);
  const dx = slope(a.x, control.x, b.x);
  const dy = slope(a.y, control.y, b.y);
  const length = Math.hypot(dx, dy);
  return {
    at: { x: mix(a.x, control.x, b.x), y: mix(a.y, control.y, b.y) },
    normal: { x: -dy / length, y: dx / length },
  };
}

export function docOf(...drafts: ShapeDraft[]): AnnotationDoc {
  return drafts.reduce(addShape, emptyDoc);
}

export function shapeOf(shape: ShapeDraft): Shape {
  return { ...shape, id: 7 } as Shape;
}
