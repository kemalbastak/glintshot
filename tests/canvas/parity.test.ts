import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { addShape, applyCrop, AssetStore, emptyDoc, exportSelection } from '../../src/annotation';
import type {
  AnnotationDoc,
  ExportedBitmap,
  FramePixels,
  MosaicMode,
  ShapeDraft,
} from '../../src/annotation';
import { measureText } from '../../src/annotation/renderer/nodes';
import { frameBitmap, noiseFrame, pixel, solidFrame, stageFactory } from '../setup/canvas';
import { editorExport } from '../setup/export';
import { MODES } from '../setup/redaction';
import { boxOf, draft } from '../setup/shapes';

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
