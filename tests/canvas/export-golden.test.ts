import { describe, expect, it } from 'vitest';
import { addShape, emptyDoc, exportSelection } from '../../src/annotation';
import { pixel, solidFrame, stageFactory } from '../setup/canvas';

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
