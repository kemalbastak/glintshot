import Konva from 'konva';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import {
  addShape,
  applyCrop,
  AssetStore,
  emptyDoc,
  exportSelection,
  KonvaRenderer,
} from '../../src/annotation';
import type {
  AnnotationDoc,
  ExportedBitmap,
  FramePixels,
  MosaicMode,
  ShapeDraft,
  Viewport,
} from '../../src/annotation';
import { measureText } from '../../src/annotation/renderer/nodes';
import {
  frameBitmap,
  frameCanvas,
  noiseFrame,
  pixel,
  solidFrame,
  stageFactory,
} from '../setup/canvas';
import { editorExport } from '../setup/export';
import { MODES } from '../setup/redaction';
import { drawInSoftware } from '../setup/screen';
import { arrowOf, boxOf, draft } from '../setup/shapes';

const selection = boxOf(60, 40, 150, 100);
const coral = '#FF5A5F';
const gold = [242, 181, 68];

let store: AssetStore;

beforeEach(() => {
  store = new AssetStore();
});

afterEach(() => {
  store.dispose();
});

const docOf = (...drafts: ShapeDraft[]): AnnotationDoc => drafts.reduce(addShape, emptyDoc);

async function everyKind(mode?: MosaicMode): Promise<AnnotationDoc> {
  const asset = store.add(await frameBitmap(noiseFrame(60, 40, 12)));
  return docOf(
    { kind: 'rect', box: boxOf(80, 50, 70, 40), color: coral, strokeWidth: 4 },
    { kind: 'image', box: boxOf(170, 30, 60, 40), asset: asset.id },
    { kind: 'ellipse', box: boxOf(40, 20, 90, 60), color: '#3DD68C', strokeWidth: 7 },
    draft.mosaic(boxOf(150, 60, 85, 49), mode),
    { kind: 'line', a: { x: 70, y: 130 }, b: { x: 200, y: 45 }, color: coral, strokeWidth: 2 },
    {
      kind: 'arrow',
      a: { x: 30, y: 60 },
      b: { x: 190, y: 120 },
      color: '#4C9AFF',
      strokeWidth: 4,
      headSize: 22,
    },
    { kind: 'pen', points: [90, 120, 120, 80, 160, 110, 205, 70], color: coral, strokeWidth: 4 },
    { kind: 'highlighter', points: [50, 90, 230, 96], color: '#F2B544', strokeWidth: 16 },
    { kind: 'step', center: { x: 75, y: 125 }, color: '#4C9AFF', radius: 12 },
    { kind: 'step', center: { x: 100, y: 100 }, color: '#4C9AFF', radius: 14 },
    { kind: 'text', at: { x: 110, y: 60 }, text: 'Glint\nshot', color: coral, fontPx: 20 },
    { ...draft.mosaic(boxOf(195, 95, 60, 70), mode), block: 8 },
  );
}

function overlayExport(
  frame: FramePixels,
  doc: AnnotationDoc,
  output = { scale: 2, retina2x: true },
): Promise<ExportedBitmap> {
  return exportSelection({ frame, selection, doc, ...output, assets: store }, stageFactory);
}

const cropped = (doc: AnnotationDoc): AnnotationDoc => applyCrop(doc, selection, measureText);

describe('export parity', () => {
  it.each(MODES)('gives both paths the same bytes for a document with %s', async (mode) => {
    const frame = noiseFrame(300, 200, 3);
    const doc = await everyKind(mode);
    const overlay = await overlayExport(frame, doc);
    const editor = await editorExport(frame, cropped(doc), store);
    expect([editor.width, editor.height]).toEqual([150, 100]);
    expect(editor.data).toEqual(overlay.data);
    expect(pixel(editor, 31, 60)).toEqual([76, 154, 255, 255]);
  });

  it.each(['straight', 'curved', 'double'] as const)(
    'gives both paths the same bytes for a %s arrow that the crop cuts',
    async (style) => {
      const frame = noiseFrame(300, 200, 3);
      const doc = docOf(arrowOf({ x: 30, y: 130 }, { x: 190, y: 90 }, { style, bend: 0.2 }));
      const overlay = await overlayExport(frame, doc);
      const editor = await editorExport(frame, cropped(doc), store);
      expect(editor.data).toEqual(overlay.data);
      expect(editor.data).not.toEqual((await overlayExport(frame, emptyDoc)).data);
    },
  );

  it('halves the output at scale 2 without retina output, on both paths alike', async () => {
    const frame = noiseFrame(300, 200, 3);
    const doc = await everyKind();
    const output = { scale: 2, retina2x: false };
    const overlay = await overlayExport(frame, doc, output);
    const editor = await editorExport(frame, cropped(doc), store, output);
    expect([editor.width, editor.height]).toEqual([75, 50]);
    expect(editor.data).toEqual(overlay.data);
  });

  it('keeps the size of a shot without monitor information, whose scale counts as 1', async () => {
    const frame = noiseFrame(300, 200, 3);
    const doc = await everyKind();
    const output = { scale: 1, retina2x: false };
    const overlay = await overlayExport(frame, doc, output);
    const editor = await editorExport(frame, cropped(doc), store, output);
    expect([editor.width, editor.height]).toEqual([150, 100]);
    expect(editor.data).toEqual(overlay.data);
  });

  it('blends the highlighter by multiply and numbers the badges as the overlay does', async () => {
    const white = solidFrame(300, 200, [255, 255, 255]);
    const doc = cropped(
      docOf(
        { kind: 'highlighter', points: [70, 70, 150, 70], color: '#F2B544', strokeWidth: 16 },
        { kind: 'step', center: { x: 20, y: 20 }, color: '#4C9AFF', radius: 12 },
        { kind: 'step', center: { x: 160, y: 110 }, color: '#4C9AFF', radius: 14 },
      ),
    );
    expect(doc.shapes).toHaveLength(2);
    const out = await editorExport(white, doc);
    const got = pixel(out, 50, 30);
    gold.forEach((c, i) =>
      expect(Math.abs((got[i] as number) - (255 * 0.55 + 0.45 * c))).toBeLessThanOrEqual(2),
    );
    expect(got[3]).toBe(255);
    expect(pixel(out, 50, 5)).toEqual([255, 255, 255, 255]);
    expect(pixel(out, 89, 70)).toEqual([76, 154, 255, 255]);
    const single = docOf({
      kind: 'step',
      center: { x: 160, y: 110 },
      color: '#4C9AFF',
      radius: 14,
    });
    const alone = await overlayExport(white, single);
    expect(out.data.subarray(40 * 150 * 4)).toEqual(alone.data.subarray(40 * 150 * 4));
  });
});

describe('drawing a new mosaic', () => {
  const view = { width: 200, height: 120 };

  function screenOf(frame: FramePixels, opts: { contentScale: number; viewport?: Viewport }) {
    const { contentScale, viewport } = opts;
    const layer = new Konva.Layer({ listening: false, scaleX: contentScale, scaleY: contentScale });
    layer.getCanvas().setPixelRatio(2);
    stageFactory(view.width, view.height).add(layer);
    const renderer = new KonvaRenderer(layer, { scale: 2, assets: store });
    renderer.setFrame(frameCanvas(frame), frame);
    if (viewport) renderer.setViewport(viewport);
    return (doc: AnnotationDoc, preview: ShapeDraft): ImageData => {
      renderer.render(doc, null);
      renderer.render(doc, preview);
      layer.draw();
      const ctx = layer.getCanvas()._canvas.getContext('2d');
      if (!ctx) throw new Error('2d canvas context unavailable');
      return ctx.getImageData(0, 0, view.width * 2, view.height * 2);
    };
  }

  it.each(MODES)('looks the same in the overlay and the editor with %s', async (mode) => {
    drawInSoftware();
    const frame = noiseFrame(300, 200, 3);
    const doc = await everyKind(mode);
    const box = boxOf(85, 62, 90, 55);
    const drawn = draft.mosaic(box, mode);
    const overlay = screenOf(frame, { contentScale: 0.5 })(doc, drawn);
    const editor = screenOf(frame, { contentScale: 1, viewport: { zoom: 0.5, x: 0, y: 0 } });
    expect(editor(doc, drawn).data).toEqual(overlay.data);
  });

  it.each(MODES)(
    'shows %s with the pixels of the export, at their size and enlarged',
    async (mode) => {
      drawInSoftware();
      const frame = noiseFrame(300, 200, 3);
      const picture = docOf(draft.mosaic(boxOf(90, 60, 60, 50), 'pixelate'), {
        kind: 'image',
        box: boxOf(110, 50, 60, 40),
        asset: store.add(await frameBitmap(noiseFrame(60, 40, 12))).id,
      });
      const doc = cropped(picture);
      const box = boxOf(21, 13, 100, 71);
      const drawn = draft.mosaic(box, mode);
      const committed = addShape(doc, drawn);
      const out = await editorExport(frame, committed, store);
      for (const zoom of [0.5, 1]) {
        const at = { zoom, x: 0, y: 0 };
        const during = screenOf(frame, { contentScale: 1, viewport: at })(doc, drawn);
        const canvas = frameCanvas({ ...out, data: new Uint8ClampedArray(out.data) });
        const ctx = document.createElement('canvas').getContext('2d');
        if (!ctx) throw new Error('2d canvas context unavailable');
        const [width, height] = [out.width * zoom * 2, out.height * zoom * 2];
        Object.assign(ctx.canvas, { width, height });
        ctx.drawImage(canvas, 0, 0, width, height);
        const expected = ctx.getImageData(0, 0, width, height);
        const wrong: string[] = [];
        for (let y = (box.y + 2) * zoom * 2; y < (box.y + box.height - 2) * zoom * 2; y += 1) {
          for (let x = (box.x + 2) * zoom * 2; x < (box.x + box.width - 2) * zoom * 2; x += 1) {
            if (pixel(during, x, y).join() !== pixel(expected, x, y).join())
              wrong.push(`${x},${y}`);
          }
        }
        expect(wrong, `zoom ${zoom * 2}`).toEqual([]);
      }
    },
  );
});
