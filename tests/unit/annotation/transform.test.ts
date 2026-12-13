import { describe, expect, it } from 'vitest';
import { shapeFrame } from '../../../src/annotation/hit-test';
import {
  handlesOf,
  moveShape,
  resizeShape,
  type ShapeHandle,
} from '../../../src/annotation/transform';
import type { Modifiers, Pt, Shape, ShapeDraft } from '../../../src/annotation/types';
import { arrowOf, boxOf, draft, measure, noMods, shapeOf, shift } from '../../setup/shapes';

const start = boxOf(100, 100, 80, 40);
const boxed = [draft.rect(start), draft.ellipse(start), draft.mosaic(start), draft.image(start)];
const everyDraft: ShapeDraft[] = [
  ...boxed,
  draft.line({ x: 10, y: 20 }, { x: 50, y: 60 }),
  draft.arrow({ x: 10, y: 20 }, { x: 50, y: 60 }),
  draft.pen(10, 20, 30, 25, 50, 60),
  draft.highlighter(10, 20, 30, 25, 50, 60),
  draft.text({ x: 10, y: 20 }, 'abcd'),
  draft.step({ x: 50, y: 60 }),
];

const resize = (shape: ShapeDraft, handle: ShapeHandle, to: Pt, mods: Modifiers = noMods): Shape =>
  resizeShape(shapeOf(shape), handle, to, mods, measure);

const frameAfter = (shape: ShapeDraft, handle: ShapeHandle, to: Pt, mods?: Modifiers) =>
  shapeFrame(resize(shape, handle, to, mods), measure);

const handleNames = (shape: ShapeDraft): string[] =>
  handlesOf(shapeOf(shape), measure).map(({ handle }) => handle);

describe('moveShape', () => {
  it('shifts every coordinate of every kind and nothing else', () => {
    for (const shape of everyDraft) {
      const before = shapeOf(shape);
      const frozen = structuredClone(before);
      const moved = moveShape(before, 7, -3);
      const from = shapeFrame(before, measure);
      expect(shapeFrame(moved, measure), shape.kind).toEqual({
        ...from,
        x: from.x + 7,
        y: from.y - 3,
      });
      expect(moveShape(moved, -7, 3), shape.kind).toEqual(before);
      expect(before).toEqual(frozen);
    }
  });

  it('keeps a mosaic on whole pixels with its size', () => {
    expect(moveShape(shapeOf(draft.mosaic(start)), 0.4, 1.6)).toMatchObject({
      box: boxOf(100, 102, 80, 40),
      block: 12,
    });
  });
});

describe('handlesOf', () => {
  it('gives eight to boxes and strokes, the ends of lines and the corners of text and steps', () => {
    for (const shape of boxed) expect(handleNames(shape)).toHaveLength(8);
    expect(handleNames(draft.pen(10, 20, 50, 60))).toHaveLength(8);
    expect(handlesOf(shapeOf(draft.line({ x: 1, y: 2 }, { x: 30, y: 40 })), measure)).toEqual([
      { handle: 'a', at: { x: 1, y: 2 } },
      { handle: 'b', at: { x: 30, y: 40 } },
    ]);
    expect(handleNames(draft.arrow({ x: 1, y: 2 }, { x: 30, y: 40 }))).toEqual(['a', 'b']);
    expect(handleNames(draft.text({ x: 1, y: 2 }, 'ab'))).toEqual(['nw', 'ne', 'se', 'sw']);
    expect(handlesOf(shapeOf(draft.step({ x: 50, y: 60 })), measure)).toEqual([
      { handle: 'nw', at: { x: 22, y: 32 } },
      { handle: 'ne', at: { x: 78, y: 32 } },
      { handle: 'se', at: { x: 78, y: 88 } },
      { handle: 'sw', at: { x: 22, y: 88 } },
    ]);
  });

  it('offers no handle along an axis a stroke has no extent in', () => {
    expect(handleNames(draft.pen(10, 20, 50, 20))).toEqual(['e', 'w']);
    expect(handleNames(draft.highlighter(10, 20, 10, 60))).toEqual(['n', 's']);
    expect(handleNames(draft.pen(10, 20))).toEqual([]);
  });
});

describe('resizeShape', () => {
  it('moves the dragged sides of a box and keeps the others', () => {
    for (const shape of boxed) {
      expect(frameAfter(shape, 'e', { x: 150, y: 999 })).toEqual(boxOf(100, 100, 50, 40));
      expect(frameAfter(shape, 'n', { x: 999, y: 90 })).toEqual(boxOf(100, 90, 80, 50));
    }
    const rect = draft.rect(start);
    expect(frameAfter(rect, 'nw', { x: 90, y: 120 })).toEqual(boxOf(90, 120, 90, 20));
    expect(frameAfter(rect, 'se', { x: 120, y: 130 })).toEqual(boxOf(100, 100, 20, 30));
    expect(frameAfter(rect, 'e', { x: 70, y: 0 })).toEqual(boxOf(70, 100, 30, 40));
  });

  it('keeps the size of a box at one image pixel or more', () => {
    for (const shape of boxed.slice(0, 3)) {
      expect(frameAfter(shape, 'se', { x: 100, y: 100 })).toEqual(boxOf(100, 100, 1, 1));
      expect(frameAfter(shape, 'nw', { x: 180, y: 140 })).toEqual(boxOf(179, 139, 1, 1));
      expect(frameAfter(shape, 'w', { x: 180, y: 0 })).toEqual(boxOf(179, 100, 1, 40));
    }
    expect(frameAfter(draft.image(start), 'se', { x: 100, y: 100 })).toEqual(boxOf(100, 100, 2, 1));
  });

  it('keeps the ratio at the corners of an image, and of other boxes with shift', () => {
    const wide = boxOf(100, 100, 120, 60);
    expect(frameAfter(draft.image(start), 'se', { x: 220, y: 110 })).toEqual(wide);
    expect(frameAfter(draft.rect(start), 'se', { x: 220, y: 110 }, shift)).toEqual(wide);
    expect(frameAfter(draft.image(start), 'nw', { x: 60, y: 130 })).toEqual(boxOf(60, 80, 120, 60));
  });

  it('keeps a resized mosaic on whole pixels', () => {
    expect(frameAfter(draft.mosaic(start), 'se', { x: 150.4, y: 130.6 })).toEqual(
      boxOf(100, 100, 50, 31),
    );
  });

  it('moves one end of a line or arrow, snaps with shift and keeps a pixel of length', () => {
    const a = { x: 10, y: 20 };
    const b = { x: 50, y: 20 };
    for (const shape of [draft.line(a, b), draft.arrow(a, b)]) {
      expect(resize(shape, 'a', { x: 5, y: 6 })).toEqual({ ...shapeOf(shape), a: { x: 5, y: 6 } });
      expect(resize(shape, 'b', { x: 70, y: 80 })).toMatchObject({ a, b: { x: 70, y: 80 } });
      const snapped = resize(shape, 'b', { x: 60, y: 23 }, shift) as Extract<
        Shape,
        { kind: 'line' }
      >;
      expect(snapped.b.y).toBeCloseTo(20);
      expect(snapped.b.x).toBeCloseTo(10 + Math.hypot(50, 3));
      expect(resize(shape, 'b', a)).toMatchObject({ a, b: { x: 11, y: 20 } });
    }
  });

  it('keeps the bend of a curved arrow whose end moves or which is moved', () => {
    const a = { x: 10, y: 20 };
    const b = { x: 50, y: 20 };
    const curved = arrowOf(a, b, { style: 'curved', bend: 0.35 });
    const whole = shapeOf(curved);
    expect(handlesOf(whole, measure)).toEqual([
      { handle: 'a', at: a },
      { handle: 'b', at: b },
    ]);
    expect(resize(curved, 'b', { x: 70, y: 80 })).toEqual({ ...whole, b: { x: 70, y: 80 } });
    const snapped = resize(curved, 'a', { x: 12, y: 22 }, shift);
    const end = { x: expect.closeTo(50 - Math.hypot(38, 2)), y: expect.closeTo(20) };
    expect(snapped).toEqual({ ...whole, a: end });
    const [from, to] = [
      { x: 17, y: 17 },
      { x: 57, y: 17 },
    ];
    expect(moveShape(whole, 7, -3)).toEqual({ ...whole, a: from, b: to });
  });

  it('scales the points of a stroke and keeps its width', () => {
    const pen = draft.pen(10, 20, 30, 30, 50, 60);
    expect(resize(pen, 'se', { x: 90, y: 40 })).toEqual({
      ...shapeOf(pen),
      points: [10, 20, 50, 25, 90, 40],
    });
    expect(resize(draft.pen(10, 20, 50, 20), 'e', { x: 90, y: 99 })).toMatchObject({
      points: [10, 20, 90, 20],
    });
    expect(frameAfter(pen, 'se', { x: 10, y: 20 })).toEqual(boxOf(10, 20, 1, 1));
  });

  it('scales the font of text around the opposite corner', () => {
    const text = draft.text({ x: 10, y: 20 }, 'abcd');
    expect(resize(text, 'se', { x: 90, y: 30 })).toEqual({ ...shapeOf(text), fontPx: 40 });
    expect(resize(text, 'nw', { x: 30, y: 40 })).toMatchObject({
      fontPx: 10,
      at: { x: 30, y: 32.5 },
    });
    expect(resize(text, 'se', { x: 0, y: 0 })).toMatchObject({ at: { x: 10, y: 20 }, fontPx: 1 });
    expect(resize(text, 'n', { x: 0, y: 0 })).toEqual(shapeOf(text));
  });

  it('changes the radius of a step around its centre', () => {
    const step = draft.step({ x: 50, y: 60 });
    expect(resize(step, 'se', { x: 90, y: 70 })).toEqual({ ...shapeOf(step), radius: 40 });
    expect(resize(step, 'nw', { x: 50, y: 60 })).toEqual({ ...shapeOf(step), radius: 0.5 });
  });

  it('ignores a handle the shape does not have', () => {
    expect(resize(draft.rect(start), 'a', { x: 1, y: 1 })).toEqual(shapeOf(draft.rect(start)));
    const line = draft.line({ x: 1, y: 2 }, { x: 30, y: 40 });
    expect(resize(line, 'se', { x: 1, y: 1 })).toEqual(shapeOf(line));
  });
});
