import Konva from 'konva';
import type { AssetStore } from '../assets';
import { composeBase, regionOrigin } from '../base-layer';
import type { AnnotationDoc } from '../document';
import { MOSAIC_COVER_COLOR } from '../style';
import type { FramePixels, ShapeDraft } from '../types';
import { draftCover, type ComposeBand, type DraftPatch, type MosaicDraft } from './mosaic-draft';

export type MosaicShapeDraft = Extract<ShapeDraft, { kind: 'mosaic' }>;
export type MakeDraft = (compose: ComposeBand) => MosaicDraft;

interface Picture {
  frame: FramePixels;
  doc: AnnotationDoc;
  assets: AssetStore | undefined;
}

function composing({ frame, doc, assets }: Picture, shape: MosaicShapeDraft): ComposeBand {
  const at = regionOrigin(doc);
  return (band, box) => {
    const shapes = [...doc.shapes, { ...shape, box, id: doc.nextId }];
    const area = { ...band, x: band.x + at.x, y: band.y + at.y };
    return composeBase(frame, { ...doc, shapes }, assets, area);
  };
}

export class DraftPreview {
  readonly node: Konva.Shape;
  private readonly doc: AnnotationDoc;
  private readonly draft: MosaicDraft | null;
  private readonly canvas = Konva.Util.createCanvasElement();
  private shape: MosaicShapeDraft;
  private patch: DraftPatch | null = null;
  private failed = false;

  constructor(picture: Picture, shape: MosaicShapeDraft, makeDraft: MakeDraft) {
    this.doc = picture.doc;
    this.shape = shape;
    this.draft = shape.mode === 'solid' ? null : makeDraft(composing(picture, shape));
    this.node = new Konva.Shape({
      listening: false,
      perfectDrawEnabled: false,
      sceneFunc: ({ _context }) => this.paint(_context),
    });
    this.draft?.want(shape.box, shape.block);
  }

  shows(doc: AnnotationDoc, { block, mode, color }: MosaicShapeDraft): boolean {
    const { shape } = this;
    return (
      doc === this.doc && block === shape.block && mode === shape.mode && color === shape.color
    );
  }

  resize(shape: MosaicShapeDraft): void {
    this.shape = shape;
    if (!this.failed) this.draft?.want(shape.box, shape.block);
  }

  advance(): boolean {
    if (!this.draft || this.failed) return true;
    try {
      const { patch, done } = this.draft.step();
      if (patch !== this.patch) this.take(patch);
      return done;
    } catch (error) {
      this.failed = true;
      this.draft.cancel();
      this.take(null);
      window.reportError(error);
      return true;
    }
  }

  destroy(): void {
    this.draft?.cancel();
    this.take(null);
    this.node.destroy();
  }

  private take(patch: DraftPatch | null): void {
    this.patch = patch;
    this.canvas.width = patch?.box.width ?? 0;
    this.canvas.height = patch?.box.height ?? 0;
    if (!patch) return;
    const context = this.canvas.getContext('2d');
    if (!context) throw new Error('2d canvas context unavailable');
    context.putImageData(patch.pixels, 0, 0);
  }

  private paint(context: CanvasRenderingContext2D): void {
    const { box, mode, color } = this.shape;
    const toScreen = context.getTransform();
    const cover = draftCover(box, toScreen.a, { x: toScreen.e, y: toScreen.f }, 1);
    context.setTransform(1, 0, 0, 1, 0, 0);
    context.beginPath();
    context.rect(cover.x, cover.y, cover.width, cover.height);
    context.clip();
    context.fillStyle = MOSAIC_COVER_COLOR;
    context.fillRect(cover.x, cover.y, cover.width, cover.height);
    context.setTransform(toScreen);
    if (mode === 'solid' && color) {
      context.fillStyle = color;
      context.fillRect(box.x, box.y, box.width, box.height);
    }
    if (!this.patch) return;
    const { x, y, width, height } = this.patch.box;
    context.drawImage(this.canvas, x, y, width, height);
  }
}
