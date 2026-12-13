import Konva from 'konva';
import type { AssetStore } from '../assets';
import { composeBase, regionOrigin } from '../base-layer';
import type { AnnotationDoc } from '../document';
import { intersect, without } from '../geometry';
import { MOSAIC_COVER_COLOR } from '../style';
import type { Box, FramePixels, Pt, Shape } from '../types';

interface Painted {
  canvas: HTMLCanvasElement;
  context: CanvasRenderingContext2D;
  frame: FramePixels;
  area: Box;
  doc: AnnotationDoc;
  cover: Box | null;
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

function within(area: Box, at: Pt, box: Box): Box | null {
  return intersect({ ...box, x: box.x + at.x, y: box.y + at.y }, area);
}

function fill({ context, area }: Pick<Painted, 'context' | 'area'>, boxes: readonly Box[]): void {
  context.fillStyle = MOSAIC_COVER_COLOR;
  for (const { x, y, width, height } of boxes) {
    context.fillRect(x - area.x, y - area.y, width, height);
  }
}

export class CoveredFrame {
  private painted: Painted | null = null;

  paint(
    frame: FramePixels,
    doc: AnnotationDoc,
    assets: AssetStore | undefined,
    area: Box,
    draft: Box | null = null,
  ): HTMLCanvasElement {
    const at = regionOrigin(doc);
    const cover = draft && within(area, at, draft);
    const last = this.painted;
    if (last?.frame !== frame || last.doc.region !== doc.region) {
      const pixels = composeBase(frame, doc, assets, area);
      const made = emptyCanvas(area);
      made.context.putImageData(new ImageData(pixels, area.width, area.height), 0, 0);
      if (cover) fill({ ...made, area }, [cover]);
      this.clear();
      this.painted = { ...made, frame, area, doc, cover };
      return made.canvas;
    }
    this.painted = null;
    const uncovered = last.cover;
    const changed = changedBoxes(last.doc.shapes, doc.shapes)
      .flatMap((box) => within(area, at, box) ?? [])
      .filter((box) => !uncovered || without(box, uncovered).length > 0);
    const stale = uncovered ? [uncovered, ...changed] : changed;
    for (const box of stale.flatMap((part) => without(part, cover))) {
      const pixels = new ImageData(composeBase(frame, doc, assets, box), box.width, box.height);
      last.context.putImageData(pixels, box.x - area.x, box.y - area.y);
    }
    if (cover) fill(last, without(cover, uncovered));
    this.painted = { ...last, doc, cover };
    return last.canvas;
  }

  clear(): void {
    if (this.painted) this.painted.canvas.width = 0;
    this.painted = null;
  }
}
