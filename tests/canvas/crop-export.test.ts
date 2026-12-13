import { describe, expect, it } from 'vitest';
import { exportSelection } from '../../src/annotation';
import type { Box, ExportedBitmap, FramePixels } from '../../src/annotation';
import { copyRows } from '../../src/annotation/mosaic';
import { noiseFrame, pixel, samePixels, stageFactory } from '../setup/canvas';
import { editing, editorExport, part, place, wholeOf } from '../setup/export';
import { MODES } from '../setup/redaction';
import { boxOf } from '../setup/shapes';

const frame = noiseFrame(300, 200, 17);
const crop = boxOf(60, 40, 150, 100);

function frameBytes(source: FramePixels, box: Box): Uint8Array {
  return new Uint8Array(copyRows(source, box).buffer);
}

function inCrop(image: ExportedBitmap, box: Box): { data: Uint8Array; width: number } {
  return { data: part(image, box), width: box.width };
}

describe('crop export', () => {
  it('has the size of the crop and the source pixels of that part bit for bit', async () => {
    const engine = editing(frame);
    expect(engine.crop(crop)).toBe(true);
    const out = await editorExport(frame, engine.doc);
    expect([out.width, out.height]).toEqual([150, 100]);
    expect(out.data).toEqual(frameBytes(frame, crop));
    expect(engine.crop(boxOf(10, 20, 8, 8))).toBe(true);
    const again = await editorExport(frame, engine.doc);
    expect([again.width, again.height]).toEqual([8, 8]);
    expect(again.data).toEqual(frameBytes(frame, boxOf(70, 60, 8, 8)));
  });

  it.each(MODES)('keeps the pixels of a %s mosaic that the crop cuts', async (mode) => {
    const engine = editing(frame, undefined, mode);
    place(engine, 'mosaic', { x: 20, y: 10 }, { x: 117, y: 91 });
    place(engine, 'mosaic', { x: 190, y: 120 }, { x: 250, y: 180 });
    const before = await editorExport(frame, engine.doc);
    engine.crop(crop);
    expect(engine.doc.shapes).toHaveLength(2);
    const out = await editorExport(frame, engine.doc);
    expect(out.data).toEqual(part(before, crop));
    const raw = { data: frameBytes(frame, crop), width: 150 };
    expect(samePixels(out, raw, boxOf(0, 0, 57, 51))).toEqual([]);
    expect(samePixels(out, raw, boxOf(130, 80, 20, 20))).toEqual([]);
    expect(samePixels(out, raw, boxOf(57, 0, 73, 100))).toHaveLength(73 * 100);
  });

  it('leaves out a shape that lies outside the crop and keeps one that reaches in', async () => {
    const engine = editing(frame);
    place(engine, 'rect', { x: 230, y: 150 }, { x: 280, y: 190 });
    place(engine, 'rect', { x: 100, y: 80 }, { x: 260, y: 170 });
    const before = await editorExport(frame, engine.doc);
    engine.crop(crop);
    expect(engine.doc.shapes).toHaveLength(1);
    const out = await editorExport(frame, engine.doc);
    expect(pixel(out, 40, 60)).toEqual([255, 90, 95, 255]);
    expect(pixel(out, 80, 40)).toEqual([255, 90, 95, 255]);
    expect(out.data).toEqual(part(before, crop));
    engine.crop(boxOf(0, 0, 30, 30));
    expect(engine.doc.shapes).toHaveLength(0);
    const empty = await editorExport(frame, engine.doc);
    expect(empty.data).toEqual(frameBytes(frame, boxOf(60, 40, 30, 30)));
  });

  it.each(MODES)('draws every annotation and a %s mosaic at its place', async (mode) => {
    const engine = editing(frame, undefined, mode);
    place(engine, 'ellipse', { x: 70, y: 50 }, { x: 140, y: 100 });
    place(engine, 'arrow', { x: 40, y: 30 }, { x: 180, y: 120 });
    place(engine, 'pen', { x: 90, y: 130 }, { x: 200, y: 60 });
    place(engine, 'highlighter', { x: 50, y: 90 }, { x: 220, y: 95 });
    place(engine, 'mosaic', { x: 150, y: 70 }, { x: 240, y: 150 });
    place(engine, 'step', { x: 120, y: 110 }, { x: 120, y: 110 });
    place(engine, 'step', { x: 204, y: 136 }, { x: 204, y: 136 });
    const before = await editorExport(frame, engine.doc);
    engine.crop(crop);
    const out = await editorExport(frame, engine.doc);
    const expected = part(before, crop);
    let maxDelta = 0;
    for (let i = 0; i < expected.length; i += 1) {
      maxDelta = Math.max(maxDelta, Math.abs((out.data[i] as number) - (expected[i] as number)));
    }
    expect(maxDelta).toBeLessThanOrEqual(1);
    const exact = samePixels(out, inCrop(before, crop), wholeOf(out));
    expect(exact.length).toBeGreaterThan(150 * 100 - 50);
    expect(pixel(out, 50, 70)).toEqual([255, 90, 95, 255]);
  });

  it.each(MODES)('exports the whole image with a %s mosaic after an undo', async (mode) => {
    const engine = editing(frame, undefined, mode);
    place(engine, 'mosaic', { x: 20, y: 10 }, { x: 117, y: 91 });
    const before = await editorExport(frame, engine.doc);
    engine.crop(crop);
    engine.undo();
    const out = await editorExport(frame, engine.doc);
    expect([out.width, out.height]).toEqual([300, 200]);
    expect(out.data).toEqual(before.data);
    engine.redo();
    expect((await editorExport(frame, engine.doc)).data).toEqual(part(before, crop));
  });

  it('never exports what a crop removed, whatever selection the host passes', async () => {
    const engine = editing(frame);
    engine.crop(crop);
    const out = await exportSelection(
      { frame, selection: wholeOf(frame), doc: engine.doc, scale: 1, retina2x: true },
      stageFactory,
    );
    expect([out.width, out.height]).toEqual([150, 100]);
    expect(out.data).toEqual(frameBytes(frame, crop));
  });
});
