import { describe, expect, it } from 'vitest';
import { addShape, emptyDoc, exportSelection } from '../../src/annotation';
import { noiseFrame, pixel, stageFactory } from '../setup/canvas';

const mosaic = { x: 30, y: 20, width: 100, height: 80 };
const selection = { x: 50, y: 40, width: 120, height: 100 };
const block = 12;

describe('mosaic export', () => {
  it('pixelates the covered frame pixels into uniform blocks, clipped to the selection', async () => {
    const frame = noiseFrame(200, 150, 11);
    const doc = addShape(emptyDoc, { kind: 'mosaic', box: mosaic, block });
    const out = await exportSelection(
      { frame, selection, doc, scale: 2, retina2x: true },
      stageFactory,
    );
    expect([out.width, out.height]).toEqual([120, 100]);
    const blocks = new Map<string, Set<string>>();
    const outsideMismatches: string[] = [];
    for (let y = 0; y < out.height; y += 1) {
      for (let x = 0; x < out.width; x += 1) {
        const fx = x + selection.x;
        const fy = y + selection.y;
        const got = pixel(out, x, y).join();
        const inRegion =
          fx >= mosaic.x &&
          fx < mosaic.x + mosaic.width &&
          fy >= mosaic.y &&
          fy < mosaic.y + mosaic.height;
        if (!inRegion) {
          if (got !== pixel(frame, fx, fy).join()) outsideMismatches.push(`${fx},${fy}`);
          continue;
        }
        const key = `${Math.floor((fx - mosaic.x) / block)}:${Math.floor((fy - mosaic.y) / block)}`;
        const values = blocks.get(key) ?? new Set<string>();
        values.add(got);
        blocks.set(key, values);
      }
    }
    expect(outsideMismatches).toEqual([]);
    expect([...blocks.values()].filter((v) => v.size !== 1)).toEqual([]);
    const distinct = new Set([...blocks.values()].flatMap((v) => [...v]));
    expect(distinct.size).toBeLessThanOrEqual(blocks.size);
    const columns = Math.floor(99 / block) - Math.floor(20 / block) + 1;
    const rows = Math.floor(79 / block) - Math.floor(20 / block) + 1;
    expect(blocks.size).toBe(columns * rows);
  });

  it('stays below every annotation, also one drawn before it (DEV-7)', async () => {
    const frame = noiseFrame(200, 150, 3);
    let doc = addShape(emptyDoc, {
      kind: 'rect',
      box: { x: 60, y: 50, width: 40, height: 30 },
      color: '#3DD68C',
      strokeWidth: 4,
    });
    doc = addShape(doc, { kind: 'mosaic', box: mosaic, block });
    const out = await exportSelection(
      { frame, selection, doc, scale: 1, retina2x: true },
      stageFactory,
    );
    expect(pixel(out, 60 - selection.x, 60 - selection.y)).toEqual([61, 214, 140, 255]);
  });
});
