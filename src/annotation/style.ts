import type { ArrowStyle, MosaicMode, Shape, StrokedShape } from './types';

export const PALETTE: Readonly<{
  gold: '#F2B544';
  red: '#FF5A5F';
  blue: '#4C9AFF';
  green: '#3DD68C';
  black: '#111214';
}> = Object.freeze({
  gold: '#F2B544',
  red: '#FF5A5F',
  blue: '#4C9AFF',
  green: '#3DD68C',
  black: '#111214',
} as const);

export const STROKE_PT = Object.freeze({ min: 1, max: 60, default: 4 } as const);

export const PEN_TENSION = 0.5;

export const HIGHLIGHTER: Readonly<{ alpha: 0.45; blend: 'multiply' }> = Object.freeze({
  alpha: 0.45,
  blend: 'multiply',
} as const);

export const STEP_TEXT_COLOR = '#FFFFFF';
export const MOSAIC_PREVIEW_COLOR = '#FFFFFF';
export const MOSAIC_COVER_COLOR = '#808080';
export const ANNOTATION_FONT_FAMILY = 'Inter, system-ui, sans-serif';
export const TEXT_LINE_HEIGHT = 1.25;
export const MAX_TEXT_LENGTH = 2000;
export const MOSAIC_INTENSITY_RANGE: Readonly<{ min: number; max: number }> = Object.freeze({
  min: 1,
  max: 10,
});

const MOSAIC_CELLS = [10, 12, 13, 15, 16, 18, 21, 24, 27, 30] as const;

const mosaicModes: Readonly<Record<MosaicMode, true>> = { pixelate: true, blur: true, solid: true };
const arrowStyles: Readonly<Record<ArrowStyle, true>> = {
  straight: true,
  curved: true,
  double: true,
};

export const HIT_TOLERANCE_CSS_PX = 4;
export const SELECTION_CHROME = Object.freeze({
  stroke: PALETTE.gold,
  handleFill: '#FFFFFF',
  handleCssPx: 8,
  lineCssPx: 1.5,
});

export const CROP_DIM_COLOR = 'rgba(10, 11, 14, 0.55)';

const hexColor = /^#[0-9a-fA-F]{6}$/;

export function strokePx(pt: number, scale: number): number {
  return pt * scale;
}

export function arrowHeadPx(pt: number, scale: number): number {
  return Math.min(4 * pt + 6, pt + 27) * scale;
}

export function highlighterPx(pt: number, scale: number): number {
  return Math.min(4 * pt, 2 * pt + 14) * scale;
}

export function strokePtOf(s: Shape, scale: number): number | null {
  if (!('strokeWidth' in s)) return null;
  const width = s.strokeWidth / scale;
  const pt = s.kind === 'highlighter' ? Math.max(width / 4, (width - 14) / 2) : width;
  return Math.min(STROKE_PT.max, Math.max(STROKE_PT.min, Math.round(pt)));
}

export function withStroke(s: StrokedShape, pt: number, scale: number): StrokedShape {
  if (s.kind === 'highlighter') return { ...s, strokeWidth: highlighterPx(pt, scale) };
  const strokeWidth = strokePx(pt, scale);
  return s.kind === 'arrow'
    ? { ...s, strokeWidth, headSize: arrowHeadPx(pt, scale) }
    : { ...s, strokeWidth };
}

export function stepRadius(scale: number): number {
  return 14 * scale;
}

export function textFontPx(fontSizePt: number, scale: number): number {
  return fontSizePt * scale;
}

export function mosaicBlock(intensity: number, scale: number): number {
  const level = Math.min(
    MOSAIC_INTENSITY_RANGE.max,
    Math.max(MOSAIC_INTENSITY_RANGE.min, Math.round(intensity)),
  );
  return Math.round((MOSAIC_CELLS[level - 1] as number) * scale);
}

export function isHexColor(v: string): boolean {
  return hexColor.test(v);
}

export function isStrokePt(v: number): boolean {
  return Number.isInteger(v) && v >= STROKE_PT.min && v <= STROKE_PT.max;
}

export function isArrowStyle(v: string): boolean {
  return Object.hasOwn(arrowStyles, v);
}

export function isMosaicMode(v: string): boolean {
  return Object.hasOwn(mosaicModes, v);
}
