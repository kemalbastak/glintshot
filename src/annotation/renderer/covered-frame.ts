import Konva from 'konva';
import type { AssetStore } from '../assets';
import { composeBase, regionOrigin } from '../base-layer';
import type { AnnotationDoc } from '../document';
import { intersect } from '../geometry';
import type { Box, FramePixels, Shape } from '../types';

interface Painted {
  canvas: HTMLCanvasElement;
  context: CanvasRenderingContext2D;
  frame: FramePixels;
  area: Box;
  doc: AnnotationDoc;
}

function emptyCanvas({ width, height }: Box): Pick<Painted, 'canvas' | 'context'> {
  const canvas = Konva.Util.createCanvasElement();
  canvas.width = width;
  canvas.height = height;
  const context = canvas.getContext('2d');
  if (!context) throw new Error('2d canvas context unavailable');
  return { canvas, context };
}

function pixelBox({ x, y, width, height }: Box): Box {
  const left = Math.floor(x);
  const top = Math.floor(y);
  return {
    x: left,
    y: top,
    width: Math.ceil(x + width) - left,
    height: Math.ceil(y + height) - top,
  };
}

function changedBoxes(before: readonly Shape[], after: readonly Shape[]): Box[] {
  let same = 0;
  while (same < after.length && after[same] === before[same]) same += 1;
  const changed = new Set([...before.slice(same), ...after.slice(same)]);
  return [...changed].flatMap((shape) =>
    shape.kind === 'mosaic' || shape.kind === 'image' ? [pixelBox(shape.box)] : [],
  );
}

export class CoveredFrame {
  private painted: Painted | null = null;

  paint(
    frame: FramePixels,
    doc: AnnotationDoc,
    assets: AssetStore | undefined,
    area: Box,
  ): HTMLCanvasElement {
    const last = this.painted;
    if (last?.frame !== frame || last.doc.region !== doc.region) {
      const pixels = composeBase(frame, doc, assets, area);
      const made = emptyCanvas(area);
      made.context.putImageData(new ImageData(pixels, area.width, area.height), 0, 0);
      this.clear();
      this.painted = { ...made, frame, area, doc };
      return made.canvas;
    }
    this.painted = null;
    const at = regionOrigin(doc);
    for (const changed of changedBoxes(last.doc.shapes, doc.shapes)) {
      const box = intersect({ ...changed, x: changed.x + at.x, y: changed.y + at.y }, area);
      if (!box) continue;
      const pixels = new ImageData(composeBase(frame, doc, assets, box), box.width, box.height);
      last.context.putImageData(pixels, box.x - area.x, box.y - area.y);
    }
    this.painted = { ...last, doc };
    return last.canvas;
  }

  clear(): void {
    if (this.painted) this.painted.canvas.width = 0;
    this.painted = null;
  }
}
