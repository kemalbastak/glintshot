import { describe, expect, it } from 'vitest';
import { addShape, emptyDoc, exportSelection } from '../../src/annotation';
import curvedArrow from '../fixtures/arrows/curved.png?url';
import doubleArrow from '../fixtures/arrows/double.png?url';
import straightArrow from '../fixtures/arrows/straight.png?url';
import { pixel, solidFrame, stageFactory } from '../setup/canvas';
import { drawInSoftware, pixelsOf } from '../setup/screen';
import { arrowOf, boxOf, docOf, draft } from '../setup/shapes';

const gray = [200, 200, 200, 255];
const red = [255, 90, 95, 255];

function goldenDoc() {
  return addShape(emptyDoc, {
    kind: 'rect',
    box: { x: 20, y: 20, width: 40, height: 30 },
    color: '#FF5A5F',
    strokeWidth: 4,
  });
}

function expected(fx: number, fy: number): number[] {
  const outer = fx >= 18 && fx < 62 && fy >= 18 && fy < 52;
  const inner = fx >= 22 && fx < 58 && fy >= 22 && fy < 48;
  return outer && !inner ? red : gray;
}

describe('export golden', () => {
  it('frame plus one rect exports the expected pixels with tolerance 0', async () => {
    const frame = solidFrame(120, 80, gray);
    const out = await exportSelection(
      {
        frame,
        selection: { x: 10, y: 10, width: 80, height: 60 },
        doc: goldenDoc(),
        scale: 2,
        retina2x: true,
      },
      stageFactory,
    );
    expect([out.width, out.height, out.data.length]).toEqual([80, 60, 80 * 60 * 4]);
    const mismatches: string[] = [];
    for (let y = 0; y < 60; y += 1) {
      for (let x = 0; x < 80; x += 1) {
        const want = expected(x + 10, y + 10).join();
        const got = pixel(out, x, y).join();
        if (got !== want) mismatches.push(`${x},${y}: ${got} != ${want}`);
      }
    }
    expect(mismatches.slice(0, 5)).toEqual([]);
  });

  it.each([
    ['pixelate', undefined, [0, 0, 0, 0, 255, 255, 255, 255]],
    ['blur', undefined, [0, 0, 32, 96, 159, 223, 255, 255]],
    ['solid', '#4C4C4C', [76, 76, 76, 76, 76, 76, 76, 76]],
  ] as const)('a %s mosaic over an edge exports the expected grays', async (mode, color, grays) => {
    const frame = solidFrame(12, 8, [0, 0, 0]);
    for (let i = 0; i < frame.data.length; i += 4) {
      if ((i / 4) % 12 >= 6) frame.data.set([255, 255, 255], i);
    }
    const shape = { ...draft.mosaic(boxOf(2, 2, 8, 4), mode, color), block: 4 };
    const selection = boxOf(0, 0, 12, 8);
    const input = { frame, selection, doc: docOf(shape), scale: 1, retina2x: true };
    const out = await exportSelection(input, stageFactory);
    const plain = [0, 0, 0, 0, 0, 0, 255, 255, 255, 255, 255, 255];
    const covered = [0, 0, ...grays, 255, 255];
    for (let y = 0; y < 8; y += 1) {
      const row = y >= 2 && y < 6 ? covered : plain;
      const got = row.map((_, x) => pixel(out, x, y));
      expect(got, `row ${y}`).toEqual(row.map((gray) => [gray, gray, gray, 255]));
    }
  });

  it.each([
    ['straight, as an arrow without a style', straightArrow, {}],
    ['straight', straightArrow, { style: 'straight', bend: 0.2 }],
    ['curved', curvedArrow, { style: 'curved', bend: 0.2 }],
    ['double', doubleArrow, { style: 'double', bend: 0.2 }],
  ] as const)('an arrow drawn %s exports the committed picture', async (_name, url, style) => {
    drawInSoftware();
    const committed = await createImageBitmap(await (await fetch(url)).blob(), {
      colorSpaceConversion: 'none',
    });
    const shape = arrowOf({ x: 24, y: 84 }, { x: 136, y: 40 }, style);
    const selection = boxOf(0, 0, 160, 110);
    const frame = solidFrame(160, 110, gray);
    const input = { frame, selection, doc: docOf(shape), scale: 2, retina2x: true };
    const out = await exportSelection(input, stageFactory);
    const expected = pixelsOf(committed);
    expect([out.width, out.height]).toEqual([expected.width, expected.height]);
    const differing = out.data.reduce((n, v, i) => n + (v === expected.data[i] ? 0 : 1), 0);
    expect(differing).toBe(0);
  });

  it('a 560x340-logical selection at 2x exports 1120x680, or 560x340 without retina', async () => {
    const frame = solidFrame(1400, 900, gray);
    const input = {
      frame,
      selection: { x: 100, y: 50, width: 1120, height: 680 },
      doc: goldenDoc(),
      scale: 2,
    };
    const retina = await exportSelection({ ...input, retina2x: true }, stageFactory);
    expect([retina.width, retina.height]).toEqual([1120, 680]);
    const logical = await exportSelection({ ...input, retina2x: false }, stageFactory);
    expect([logical.width, logical.height, logical.data.length]).toEqual([560, 340, 560 * 340 * 4]);
    expect(pixel(logical, 300, 200)).toEqual(gray);
  });

  it('cleans up its offscreen stage', async () => {
    const frame = solidFrame(40, 40, gray);
    await exportSelection(
      {
        frame,
        selection: { x: 0, y: 0, width: 40, height: 40 },
        doc: goldenDoc(),
        scale: 1,
        retina2x: true,
      },
      stageFactory,
    );
    const { default: Konva } = await import('konva');
    expect(Konva.stages).toHaveLength(0);
  });
});
