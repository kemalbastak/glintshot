import { AnnotationEngine, exportSelection } from '../../src/annotation';
import type {
  AnnotationDoc,
  AssetStore,
  Box,
  ExportedBitmap,
  FramePixels,
  MosaicMode,
  Pt,
  ToolId,
} from '../../src/annotation';
import { stageFactory } from './canvas';
import { noMods } from './shapes';

export const EXPORT_SCALE = 2;

export function wholeOf(frame: { width: number; height: number }): Box {
  return { x: 0, y: 0, width: frame.width, height: frame.height };
}

export function editorExport(
  frame: FramePixels,
  doc: AnnotationDoc,
  assets?: AssetStore,
  output: { scale: number; retina2x: boolean } = { scale: EXPORT_SCALE, retina2x: true },
): Promise<ExportedBitmap> {
  return exportSelection(
    { frame, selection: doc.region ?? wholeOf(frame), doc, ...output, ...(assets && { assets }) },
    stageFactory,
  );
}

export function editing(
  frame: FramePixels,
  assets?: AssetStore,
  mosaicMode?: MosaicMode,
): AnnotationEngine {
  return new AnnotationEngine({
    scale: EXPORT_SCALE,
    bounds: wholeOf(frame),
    style: {
      color: '#FF5A5F',
      stroke: 'medium',
      fontSizePt: 18,
      mosaicIntensity: 2,
      ...(mosaicMode && { mosaicMode }),
    },
    tool: 'select',
    ...(assets && { assets }),
  });
}

export function drag(engine: AnnotationEngine, from: Pt, to: Pt): void {
  engine.pointerDown(from, noMods);
  engine.pointerMove(to, noMods);
  engine.pointerUp(to, noMods);
}

export function place(engine: AnnotationEngine, tool: ToolId, from: Pt, to: Pt): void {
  engine.setTool(tool);
  drag(engine, from, to);
  engine.setTool('select');
}

export function part(image: ExportedBitmap, box: Box): Uint8Array {
  const out = new Uint8Array(box.width * box.height * 4);
  const rowBytes = box.width * 4;
  for (let y = 0; y < box.height; y += 1) {
    const from = ((box.y + y) * image.width + box.x) * 4;
    out.set(image.data.subarray(from, from + rowBytes), y * rowBytes);
  }
  return out;
}
