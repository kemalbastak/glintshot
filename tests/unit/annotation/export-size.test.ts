import { describe, expect, it } from 'vitest';
import { addShape, emptyDoc } from '../../../src/annotation/document';
import type { AnnotationDoc } from '../../../src/annotation/document';
import { outputSize, prepareFrame } from '../../../src/annotation/export';
import { mosaicPatch } from '../../../src/annotation/mosaic';
import type { Box, FramePixels } from '../../../src/annotation/types';

function noiseFrame(width: number, height: number): FramePixels {
  const data = new Uint8ClampedArray(width * height * 4);
  let s = 99;
  for (let i = 0; i < data.length; i += 1) {
    s = (s * 1103515245 + 12345) % 2147483648;
    data[i] = i % 4 === 3 ? 255 : s % 256;
  }
  return { data, width, height };
}

function px(f: FramePixels, x: number, y: number): number[] {
  const i = (y * f.width + x) * 4;
  return [...f.data.subarray(i, i + 4)];
}

function withMosaic(box: Box, block: number, doc: AnnotationDoc = emptyDoc): AnnotationDoc {
  return addShape(doc, { kind: 'mosaic', box, block });
}

describe('outputSize', () => {
  it('output-size-retina', () => {
    const sel = { x: 800, y: 420, width: 1120, height: 680 };
    expect(outputSize(sel, 2, true)).toEqual({ width: 1120, height: 680 });
    expect(outputSize(sel, 2, false)).toEqual({ width: 560, height: 340 });
    expect(outputSize(sel, 1, false)).toEqual({ width: 1120, height: 680 });
  });

  it('rounds fractional selection edges and scales', () => {
    expect(outputSize({ x: 0.4, y: 0, width: 100.2, height: 50.6 }, 1, true)).toEqual({
      width: 101,
      height: 51,
    });
    expect(outputSize({ x: 0, y: 0, width: 301, height: 3 }, 1.5, false)).toEqual({
      width: 201,
      height: 2,
    });
    expect(outputSize({ x: 0, y: 0, width: 1, height: 1 }, 2, false)).toEqual({
      width: 1,
      height: 1,
    });
  });

  it('rejects a non-positive scale', () => {
    expect(() => outputSize({ x: 0, y: 0, width: 2, height: 2 }, 0, true)).toThrow(RangeError);
  });
});

describe('prepareFrame', () => {
  it('crops the selection rows from the frame', () => {
    const frame = noiseFrame(20, 10);
    const out = prepareFrame({
      frame,
      selection: { x: 3.4, y: 2.6, width: 5.2, height: 4 },
      doc: emptyDoc,
      scale: 1,
      retina2x: true,
    });
    expect([out.x, out.y, out.width, out.height]).toEqual([3, 3, 6, 4]);
    expect(px(out, 0, 0)).toEqual(px(frame, 3, 3));
    expect(px(out, 5, 3)).toEqual(px(frame, 8, 6));
  });

  it('clips the selection to the frame and rejects an empty intersection', () => {
    const frame = noiseFrame(10, 10);
    const input = { frame, doc: emptyDoc, scale: 1, retina2x: true };
    const out = prepareFrame({ ...input, selection: { x: -5, y: 8, width: 8, height: 8 } });
    expect([out.x, out.y, out.width, out.height]).toEqual([0, 8, 3, 2]);
    expect(() =>
      prepareFrame({ ...input, selection: { x: 11, y: 0, width: 4, height: 4 } }),
    ).toThrow(RangeError);
  });

  it('rejects a frame whose buffer does not match its size', () => {
    const frame = { data: new Uint8ClampedArray(12), width: 2, height: 2 };
    expect(() =>
      prepareFrame({
        frame,
        selection: { x: 0, y: 0, width: 2, height: 2 },
        doc: emptyDoc,
        scale: 1,
        retina2x: true,
      }),
    ).toThrow(RangeError);
  });

  it('mosaic-clipped-to-selection', () => {
    const frame = noiseFrame(60, 40);
    const mosaic = { x: 10, y: 5, width: 30, height: 30 };
    const selection = { x: 22, y: 12, width: 30, height: 20 };
    const out = prepareFrame({
      frame,
      selection,
      doc: withMosaic(mosaic, 7),
      scale: 1,
      retina2x: true,
    });
    expect([out.width, out.height]).toEqual([30, 20]);
    const live = mosaicPatch(frame, mosaic, 7);
    for (let y = 0; y < 20; y += 1) {
      for (let x = 0; x < 30; x += 1) {
        const fx = x + 22;
        const fy = y + 12;
        const inMosaic = fx < 40 && fy < 35;
        if (inMosaic) {
          const i = ((fy - 5) * live.width + (fx - 10)) * 4;
          expect(px(out, x, y)).toEqual([...live.data.subarray(i, i + 4)]);
        } else {
          expect(px(out, x, y)).toEqual(px(frame, fx, fy));
        }
      }
    }
  });

  it('computes every mosaic from frame pixels, the later one on top', () => {
    const frame = noiseFrame(30, 30);
    const first = { x: 0, y: 0, width: 20, height: 20 };
    const second = { x: 10, y: 10, width: 20, height: 20 };
    const out = prepareFrame({
      frame,
      selection: { x: 0, y: 0, width: 30, height: 30 },
      doc: withMosaic(second, 4, withMosaic(first, 5)),
      scale: 1,
      retina2x: true,
    });
    const top = mosaicPatch(frame, second, 4);
    expect(px(out, 12, 12)).toEqual([...top.data.subarray((2 * 20 + 2) * 4, (2 * 20 + 2) * 4 + 4)]);
    const under = mosaicPatch(frame, first, 5);
    expect(px(out, 2, 2)).toEqual([...under.data.subarray((2 * 20 + 2) * 4, (2 * 20 + 2) * 4 + 4)]);
  });

  it('skips mosaics outside the selection', () => {
    const frame = noiseFrame(30, 30);
    const out = prepareFrame({
      frame,
      selection: { x: 0, y: 0, width: 10, height: 10 },
      doc: withMosaic({ x: 20, y: 20, width: 5, height: 5 }, 2),
      scale: 1,
      retina2x: true,
    });
    expect(px(out, 9, 9)).toEqual(px(frame, 9, 9));
  });
});
