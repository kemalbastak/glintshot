import type { ArrowStyle, Pt, ShapeDraft } from './types';

export type ArrowShape = Extract<ShapeDraft, { kind: 'arrow' }>;
type ArrowHead = readonly [Pt, Pt, Pt];

export const DEFAULT_BEND = 0.2;
const CURVE_PIECES = 24;
const EXACT_STEPS_PER_PX = 256;

export function arrowStyleOf(s: ArrowShape): ArrowStyle {
  return s.style ?? 'straight';
}

export function arrowControl({ a, b, bend = DEFAULT_BEND }: ArrowShape): Pt {
  return {
    x: (a.x + b.x) / 2 + bend * (b.y - a.y),
    y: (a.y + b.y) / 2 - bend * (b.x - a.x),
  };
}

function towards(from: Pt, to: Pt, share: number): Pt {
  return { x: from.x + share * (to.x - from.x), y: from.y + share * (to.y - from.y) };
}

function exactInFloat32(v: number): number {
  return Math.round(v * EXACT_STEPS_PER_PX) / EXACT_STEPS_PER_PX;
}

export function arrowShaft(s: ArrowShape): readonly number[] {
  const { a, b } = s;
  if (arrowStyleOf(s) !== 'curved') return [a.x, a.y, b.x, b.y];
  const control = arrowControl(s);
  const afterA = towards(a, control, 2 / 3);
  const beforeB = towards(b, control, 2 / 3);
  const handles = [afterA.x, afterA.y, beforeB.x, beforeB.y].map(exactInFloat32);
  return [a.x, a.y, ...handles, b.x, b.y];
}

export function arrowPolyline(s: ArrowShape): readonly number[] {
  if (arrowStyleOf(s) !== 'curved') return arrowShaft(s);
  const { a, b } = s;
  const control = arrowControl(s);
  return Array.from({ length: CURVE_PIECES + 1 }, (_, i) => {
    const t = i / CURVE_PIECES;
    const { x, y } = towards(towards(a, control, t), towards(control, b, t), t);
    return [x, y];
  }).flat();
}

function headAt(tip: Pt, from: Pt, size: number): ArrowHead {
  const length = Math.hypot(tip.x - from.x, tip.y - from.y) || 1;
  const along = { x: (tip.x - from.x) / length, y: (tip.y - from.y) / length };
  const base = { x: tip.x - along.x * size, y: tip.y - along.y * size };
  const half = size / 2;
  return [
    tip,
    { x: base.x - along.y * half, y: base.y + along.x * half },
    { x: base.x + along.y * half, y: base.y - along.x * half },
  ];
}

export function arrowHeads(s: ArrowShape): readonly ArrowHead[] {
  const { a, b, headSize } = s;
  const style = arrowStyleOf(s);
  const end = headAt(b, style === 'curved' ? arrowControl(s) : a, headSize);
  return style === 'double' ? [end, headAt(a, b, headSize)] : [end];
}

export function withArrowStyle<S extends ArrowShape>(s: S, style: ArrowStyle): S {
  return style === 'curved' ? { bend: DEFAULT_BEND, ...s, style } : { ...s, style };
}
