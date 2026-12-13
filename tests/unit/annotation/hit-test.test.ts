import { describe, expect, it } from 'vitest';
import { containsPt } from '../../../src/annotation/geometry';
import { expand, hitShape, shapeBounds } from '../../../src/annotation/hit-test';
import type { Pt, ShapeDraft } from '../../../src/annotation/types';
import { alongCurve, arrowOf, boxOf, docOf, draft, measure, shapeOf } from '../../setup/shapes';

const hitKind = (p: Pt, ...drafts: ShapeDraft[]): string | null =>
  hitShape(docOf(...drafts), p, 4, measure)?.kind ?? null;

const hitId = (p: Pt, ...drafts: ShapeDraft[]): number | null =>
  hitShape(docOf(...drafts), p, 4, measure)?.id ?? null;

describe('shapeBounds', () => {
  const bounds = (shape: ShapeDraft) => shapeBounds(shapeOf(shape), measure);

  it('covers the stroke of outlines and lines', () => {
    const outline = boxOf(8, 18, 54, 34);
    expect(bounds(draft.rect(boxOf(10, 20, 50, 30)))).toEqual(outline);
    expect(bounds(draft.ellipse(boxOf(10, 20, 50, 30)))).toEqual(outline);
    expect(bounds(draft.line({ x: 60, y: 50 }, { x: 10, y: 50 }))).toEqual(boxOf(8, 48, 54, 4));
    expect(bounds(draft.pen(10, 20, 60, 25, 30, 50))).toEqual(outline);
    expect(bounds(draft.highlighter(10, 20, 60, 20))).toEqual(boxOf(2, 12, 66, 16));
  });

  it('covers the head of an arrow', () => {
    const { x, y, width, height } = bounds(draft.arrow({ x: 10, y: 50 }, { x: 100, y: 50 }));
    expect(x).toBeCloseTo(8);
    expect(x + width).toBeCloseTo(102);
    expect(y).toBeCloseTo(37);
    expect(height).toBeCloseTo(26);
  });

  it('covers the curve of an arrow and the stroke around it', () => {
    for (const bend of [0.2, -0.35]) {
      const curved = arrowOf({ x: 40, y: 200 }, { x: 260, y: 60 }, { style: 'curved', bend });
      const centre = expand(bounds(curved), -curved.strokeWidth / 2 + 0.05);
      for (let i = 0; i <= 480; i += 1) {
        const { at } = alongCurve(curved, i / 480);
        expect(containsPt(centre, at), `bend ${bend}, ${at.x} ${at.y}`).toBe(true);
      }
    }
  });

  it('covers both heads of a double arrow', () => {
    const double = arrowOf({ x: 10, y: 50 }, { x: 24, y: 50 }, { style: 'double' });
    const { x, width } = bounds(double);
    expect(x).toBeCloseTo(0);
    expect(x + width).toBeCloseTo(34);
  });

  it('is the box of filled shapes, the measured text and the badge', () => {
    const box = boxOf(10, 20, 50, 30);
    expect(bounds(draft.mosaic(box))).toEqual(box);
    expect(bounds(draft.image(box))).toEqual(box);
    expect(bounds(draft.text({ x: 10, y: 20 }, 'abcd\nef'))).toEqual(boxOf(10, 20, 40, 50));
    expect(bounds(draft.step({ x: 50, y: 60 }))).toEqual(boxOf(22, 32, 56, 56));
  });
});

describe('hitShape', () => {
  const box = boxOf(100, 100, 80, 60);

  it('finds nothing in an empty document or away from every shape', () => {
    expect(hitKind({ x: 5, y: 5 })).toBeNull();
    expect(hitKind({ x: 5, y: 5 }, draft.rect(box), draft.mosaic(box))).toBeNull();
  });

  it('returns the topmost of overlapping shapes', () => {
    const onBoth = { x: 100, y: 130 };
    expect(hitId(onBoth, draft.rect(box), draft.rect(box))).toBe(2);
    expect(hitId({ x: 120, y: 120 }, draft.mosaic(box), draft.mosaic(box))).toBe(2);
  });

  it('an arrow below an image in the document is still hit first', () => {
    const arrow = draft.arrow({ x: 110, y: 130 }, { x: 170, y: 130 });
    expect(hitKind({ x: 130, y: 130 }, arrow, draft.image(box), draft.mosaic(box))).toBe('arrow');
    expect(hitKind({ x: 130, y: 150 }, arrow, draft.image(box), draft.mosaic(box))).toBe('mosaic');
    expect(hitKind({ x: 130, y: 150 }, arrow, draft.mosaic(box), draft.image(box))).toBe('image');
  });

  it('prefers what is drawn at the point over an outline around it', () => {
    const inner = draft.line({ x: 120, y: 130 }, { x: 160, y: 130 });
    expect(hitKind({ x: 140, y: 130 }, inner, draft.rect(box))).toBe('line');
    expect(hitKind({ x: 140, y: 130 }, inner, draft.ellipse(box))).toBe('line');
    expect(hitKind({ x: 140, y: 145 }, inner, draft.rect(box))).toBe('rect');
    expect(hitKind({ x: 140, y: 145 }, inner, draft.ellipse(box))).toBe('ellipse');
  });

  it('hits an ellipse on its ring and not in the corners of its box', () => {
    expect(hitKind({ x: 100, y: 130 }, draft.ellipse(box))).toBe('ellipse');
    expect(hitKind({ x: 140, y: 157 }, draft.ellipse(box))).toBe('ellipse');
    expect(hitKind({ x: 102, y: 102 }, draft.ellipse(box))).toBeNull();
    expect(hitKind({ x: 110, y: 111 }, draft.ellipse(boxOf(0, 109, 220, 2)))).toBe('ellipse');
  });

  it('reaches a thin stroke within half its width and the tolerance', () => {
    const strokes = [
      draft.line({ x: 10, y: 50 }, { x: 90, y: 50 }),
      draft.pen(10, 50, 40, 50, 90, 50),
    ];
    for (const stroke of strokes) {
      expect(hitKind({ x: 50, y: 56 }, stroke)).toBe(stroke.kind);
      expect(hitKind({ x: 50, y: 56.5 }, stroke)).toBeNull();
      expect(hitKind({ x: 95, y: 50 }, stroke)).toBe(stroke.kind);
      expect(hitKind({ x: 97, y: 50 }, stroke)).toBeNull();
    }
    expect(hitKind({ x: 50, y: 61 }, draft.highlighter(10, 50, 90, 50))).toBe('highlighter');
  });

  it('hits a stroke that is a single dot', () => {
    expect(hitKind({ x: 13, y: 10 }, draft.pen(10, 10))).toBe('pen');
    expect(hitKind({ x: 13, y: 10 }, draft.pen(10, 10, 10, 10))).toBe('pen');
    expect(hitKind({ x: 30, y: 10 }, draft.pen(10, 10))).toBeNull();
  });

  it('hits the head of an arrow beside its shaft', () => {
    const arrow = draft.arrow({ x: 10, y: 50 }, { x: 100, y: 50 });
    expect(hitKind({ x: 80, y: 60 }, arrow)).toBe('arrow');
    expect(hitKind({ x: 40, y: 60 }, arrow)).toBeNull();
  });

  it.each([
    ['small', { x: 50, y: 150 }, { x: 350, y: 90 }],
    ['across an 8K frame', { x: 0, y: 2000 }, { x: 7680, y: 2000 }],
  ] as const)('hits a %s curved arrow on its curve and not 20 px beside it', (_name, a, b) => {
    const curved = docOf(arrowOf(a, b, { style: 'curved', bend: 0.2 }));
    const hits = (p: Pt, tolerance: number) => hitShape(curved, p, tolerance, measure) !== null;
    for (let i = 0; i <= 480; i += 1) {
      const t = i / 480;
      const { at, normal } = alongCurve(arrowOf(a, b), t);
      expect(hits(at, 0), `on the curve at ${t}`).toBe(true);
      if (t > 0.85) continue;
      for (const side of [-20, 20]) {
        const beside = { x: at.x + side * normal.x, y: at.y + side * normal.y };
        expect(hits(beside, 4), `${side} px beside ${t}`).toBe(false);
      }
    }
  });

  it('hits the head at the start of a double arrow only', () => {
    const [a, b] = [
      { x: 10, y: 50 },
      { x: 100, y: 50 },
    ] as const;
    const besideStart = { x: 30, y: 60 };
    expect(hitKind(besideStart, arrowOf(a, b, { style: 'double' }))).toBe('arrow');
    expect(hitKind(besideStart, arrowOf(a, b))).toBeNull();
  });

  it('hits text in its measured box and a badge in its circle', () => {
    const text = draft.text({ x: 10, y: 20 }, 'abcd');
    expect(hitKind({ x: 45, y: 40 }, text)).toBe('text');
    expect(hitKind({ x: 53, y: 40 }, text)).toBe('text');
    expect(hitKind({ x: 60, y: 40 }, text)).toBeNull();
    expect(hitKind({ x: 70, y: 70 }, draft.step({ x: 50, y: 60 }))).toBe('step');
    expect(hitKind({ x: 81, y: 60 }, draft.step({ x: 50, y: 60 }))).toBe('step');
    expect(hitKind({ x: 76, y: 86 }, draft.step({ x: 50, y: 60 }))).toBeNull();
  });
});
