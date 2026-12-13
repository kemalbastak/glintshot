import { describe, expect, it } from 'vitest';
import { addShape, emptyDoc, exportSelection } from '../../src/annotation';
import type { AnnotationDoc, MosaicMode } from '../../src/annotation';
import { noiseFrame, pixel, samePixels, stageFactory } from '../setup/canvas';
import { wholeOf } from '../setup/export';
import { MODES } from '../setup/redaction';
import { boxOf, docOf, draft } from '../setup/shapes';

const width = 5120;
const height = 2880;

function busyDoc(): AnnotationDoc {
  let doc = addShape(emptyDoc, {
    kind: 'mosaic',
    box: { x: 1000, y: 800, width: 1200, height: 700 },
    block: 36,
  });
  doc = addShape(doc, {
    kind: 'rect',
    box: { x: 200, y: 200, width: 2000, height: 1200 },
    color: '#FF5A5F',
    strokeWidth: 4,
  });
  doc = addShape(doc, {
    kind: 'highlighter',
    points: [300, 2000, 4800, 2100],
    color: '#F2B544',
    strokeWidth: 28,
  });
  doc = addShape(doc, {
    kind: 'arrow',
    a: { x: 4000, y: 300 },
    b: { x: 3000, y: 1200 },
    color: '#4C9AFF',
    strokeWidth: 7,
    headSize: 34,
  });
  doc = addShape(doc, {
    kind: 'text',
    at: { x: 2600, y: 2400 },
    text: 'Glintshot İ ı ş ğ',
    color: '#111214',
    fontPx: 36,
  });
  return addShape(doc, {
    kind: 'step',
    center: { x: 4500, y: 2600 },
    color: '#3DD68C',
    radius: 28,
  });
}

describe('large export (spike S6)', () => {
  it('exports a 5K frame with annotations at full and logical size', async () => {
    const frame = noiseFrame(width, height, 9);
    const doc = busyDoc();
    const selection = { x: 0, y: 0, width, height };
    const t0 = performance.now();
    const full = await exportSelection(
      { frame, selection, doc, scale: 2, retina2x: true },
      stageFactory,
    );
    const t1 = performance.now();
    const half = await exportSelection(
      { frame, selection, doc, scale: 2, retina2x: false },
      stageFactory,
    );
    const t2 = performance.now();
    console.log(
      `S6 ${width}x${height} dpr=${window.devicePixelRatio} retina=${(t1 - t0).toFixed(0)}ms logical=${(t2 - t1).toFixed(0)}ms ua=${navigator.userAgent}`,
    );
    expect([full.width, full.height, full.data.length]).toEqual([
      width,
      height,
      width * height * 4,
    ]);
    expect([half.width, half.height, half.data.length]).toEqual([2560, 1440, 2560 * 1440 * 4]);
    expect(pixel(full, 4000, 1500)).toEqual(pixel(frame, 4000, 1500));
    expect(pixel(full, 1000, 800)).toEqual(pixel(full, 1035, 835));
    expect(pixel(full, 201, 700)).toEqual([255, 90, 95, 255]);
  });

  it('hides a 5K frame under one mosaic of each mode, Blur within 1.2 times the Pixelate time', async () => {
    const frame = noiseFrame(width, height, 9);
    const selection = wholeOf(frame);
    const times = new Map<MosaicMode, number>();
    for (const mode of MODES) {
      const doc = docOf({ ...draft.mosaic(selection, mode), block: 36 });
      const input = { frame, selection, doc, scale: 2, retina2x: true };
      const runs: number[] = [];
      for (let run = 0; run < 5; run += 1) {
        const startedAt = performance.now();
        const out = await exportSelection(input, stageFactory);
        runs.push(performance.now() - startedAt);
        expect([out.width, out.height]).toEqual([width, height]);
        const sample = boxOf(2500, 1400, 100, 100);
        expect(samePixels(out, frame, sample)).toEqual([]);
      }
      times.set(mode, runs.sort((a, b) => a - b)[2] as number);
    }
    const shown = [...times].map(([mode, ms]) => `${mode} ${ms.toFixed(0)} ms`).join(', ');
    console.info(`export of ${width}x${height} under one mosaic, median of 5: ${shown}`);
    const [pixelate, blur] = [times.get('pixelate') ?? 0, times.get('blur') ?? Infinity];
    const message = `Blur takes ${(blur / pixelate).toFixed(2)} of Pixelate`;
    if (import.meta.env.GLINTSHOT_PERF === 'enforce') {
      expect(blur, message).toBeLessThanOrEqual(1.2 * pixelate);
    } else if (blur > 1.2 * pixelate) console.warn(`limit not enforced here: ${message}`);
  });
});
