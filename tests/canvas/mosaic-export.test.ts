import { describe, expect, it } from 'vitest';
import { addShape, emptyDoc, exportSelection, intersect } from '../../src/annotation';
import type { Box, ExportedBitmap, FramePixels } from '../../src/annotation';
import { copyRows } from '../../src/annotation/mosaic';
import { noiseFrame, pixel, samePixels, stageFactory } from '../setup/canvas';
import { MODES, revealed } from '../setup/redaction';
import { docOf, draft } from '../setup/shapes';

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

  describe.each(MODES)('as %s', (mode) => {
    const shape = { ...draft.mosaic(mosaic, mode), block };
    const inSelection = intersect(mosaic, selection) as Box;

    async function exported(frame: FramePixels): Promise<ExportedBitmap> {
      const doc = docOf(shape);
      return exportSelection({ frame, selection, doc, scale: 2, retina2x: true }, stageFactory);
    }

    it('keeps no pixel of the frame under it and every pixel beside it', async () => {
      const frame = noiseFrame(200, 150, 11);
      const out = await exported(frame);
      const raw = { data: copyRows(frame, selection), width: selection.width };
      expect(samePixels(out, raw, inSelection, selection)).toEqual([]);
      const beside = 120 * 100 - inSelection.width * inSelection.height;
      expect(samePixels(out, raw, selection, selection)).toHaveLength(beside);
    });

    it('shows nothing of two frames that differ only inside its cells', async () => {
      expect(await revealed(exported, noiseFrame(200, 150, 11), shape)).toEqual([]);
    });

    it.each([
      ['one pixel', 1, 1],
      ['a trace of every pixel', 0.1, inSelection.width * inSelection.height],
    ])('is told apart from a mosaic that lets %s through', async (_name, share, count) => {
      const leaking = async (frame: FramePixels): Promise<ExportedBitmap> => {
        const out = await exported(frame);
        for (let n = 0; n < count; n += 1) {
          const x = inSelection.x + (n % inSelection.width);
          const y = inSelection.y + Math.floor(n / inSelection.width);
          const original = pixel(frame, x, y);
          const at = ((y - selection.y) * out.width + x - selection.x) * 4;
          original.forEach((value, i) => {
            const kept = out.data[at + i] as number;
            out.data[at + i] = Math.round(kept * (1 - share) + value * share);
          });
        }
        return out;
      };
      const found = await revealed(leaking, noiseFrame(200, 150, 11), shape);
      expect(found.length).toBeGreaterThan(count * 0.9);
    });
  });

  it.each(MODES)('as %s stays below every annotation, also one drawn before it', async (mode) => {
    const frame = noiseFrame(200, 150, 3);
    let doc = addShape(emptyDoc, {
      kind: 'rect',
      box: { x: 60, y: 50, width: 40, height: 30 },
      color: '#3DD68C',
      strokeWidth: 4,
    });
    doc = addShape(doc, { ...draft.mosaic(mosaic, mode, '#111214'), block });
    const out = await exportSelection(
      { frame, selection, doc, scale: 1, retina2x: true },
      stageFactory,
    );
    expect(pixel(out, 60 - selection.x, 60 - selection.y)).toEqual([61, 214, 140, 255]);
  });
});
