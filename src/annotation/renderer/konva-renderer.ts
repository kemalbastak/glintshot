import Konva from 'konva';
import { isBaseShape, stepNumbers, type AnnotationDoc } from '../document';
import { assertFrame, mosaicPatch, mosaicRect } from '../mosaic';
import type { FramePixels, Shape, ShapeDraft, ShapeId, ShapePreview } from '../types';
import type { Viewport } from '../viewport';
import { LayerPlacement } from './layer-placement';
import { createNode, nodeSpec, updateNode } from './nodes';

export type { FramePixels } from '../types';

type ContentNode = Konva.Group | Konva.Shape;

interface Entry {
  shape: Shape;
  step: number | undefined;
  node: ContentNode;
}

export class KonvaRenderer {
  private readonly layer: Konva.Layer;
  private readonly placement: LayerPlacement;
  private readonly scale: number;
  private readonly entries = new Map<ShapeId, Entry>();
  private frameNode: Konva.Image | null = null;
  private frame: FramePixels | null = null;
  private previewDraft: ShapeDraft | null = null;
  private previewNode: ContentNode | null = null;

  constructor(layer: Konva.Layer, opts: { scale: number }) {
    if (!Number.isFinite(opts.scale) || opts.scale <= 0) {
      throw new RangeError(`scale ${opts.scale}`);
    }
    this.layer = layer;
    this.placement = new LayerPlacement(layer);
    this.scale = opts.scale;
  }

  setViewport(v: Viewport | null): void {
    this.placement.apply(v);
    this.layer.batchDraw();
  }

  setFrame(source: CanvasImageSource, pixels: FramePixels): void {
    assertFrame(pixels);
    this.frame = pixels;
    this.frameNode?.destroy();
    this.frameNode = new Konva.Image({
      image: source,
      width: pixels.width,
      height: pixels.height,
      listening: false,
      perfectDrawEnabled: false,
    });
    for (const [id, entry] of this.entries) {
      if (entry.shape.kind === 'mosaic') {
        entry.node.destroy();
        this.entries.delete(id);
      }
    }
    this.layer.add(this.frameNode);
    this.frameNode.moveToBottom();
    this.layer.batchDraw();
  }

  render(doc: AnnotationDoc, preview: ShapePreview | null): void {
    const numbers = stepNumbers(doc);
    const movedInPlace = preview && 'id' in preview && !isBaseShape(preview) ? preview : null;
    const overlaid = movedInPlace ? null : preview;
    let reorder = false;
    const live = new Set<ShapeId>();
    for (const committed of doc.shapes) {
      const shape = movedInPlace?.id === committed.id ? movedInPlace : committed;
      live.add(shape.id);
      const step = numbers.get(shape.id);
      const entry = this.entries.get(shape.id);
      if (entry && entry.shape === shape && entry.step === step) continue;
      if (entry?.shape.kind === shape.kind && entry.step === step && !isBaseShape(shape)) {
        updateNode(entry.node, nodeSpec(shape, step, this.scale));
        entry.shape = shape;
        continue;
      }
      entry?.node.destroy();
      this.entries.delete(shape.id);
      const node = this.build(shape, step);
      if (node) this.entries.set(shape.id, { shape, step, node });
      reorder = true;
    }
    for (const [id, entry] of this.entries) {
      if (live.has(id)) continue;
      entry.node.destroy();
      this.entries.delete(id);
    }
    if (overlaid !== this.previewDraft) reorder = this.updatePreview(overlaid) || reorder;
    if (reorder) this.restack(doc);
    this.layer.batchDraw();
  }

  destroy(): void {
    for (const entry of this.entries.values()) entry.node.destroy();
    this.entries.clear();
    this.previewNode?.destroy();
    this.previewNode = null;
    this.previewDraft = null;
    this.frameNode?.destroy();
    this.frameNode = null;
    this.frame = null;
  }

  private updatePreview(preview: ShapeDraft | null): boolean {
    const spec = preview ? nodeSpec(preview, undefined, this.scale) : null;
    const sameKind = this.previewDraft?.kind === preview?.kind;
    this.previewDraft = preview;
    if (spec && spec.type !== 'step' && sameKind && this.previewNode) {
      this.previewNode.setAttrs(spec.config);
      return false;
    }
    this.previewNode?.destroy();
    this.previewNode = spec ? createNode(spec) : null;
    return true;
  }

  private build(shape: Shape, step: number | undefined): ContentNode | null {
    if (shape.kind !== 'mosaic') return createNode(nodeSpec(shape, step, this.scale));
    const rect = this.frame ? mosaicRect(this.frame, shape.box) : null;
    if (!this.frame || !rect) return null;
    const canvas = Konva.Util.createCanvasElement();
    canvas.width = rect.width;
    canvas.height = rect.height;
    const ctx = canvas.getContext('2d');
    if (!ctx) throw new Error('2d canvas context unavailable');
    ctx.putImageData(mosaicPatch(this.frame, shape.box, shape.block), 0, 0);
    return new Konva.Image({
      ...rect,
      image: canvas,
      listening: false,
      perfectDrawEnabled: false,
    });
  }

  private restack(doc: AnnotationDoc): void {
    const baseNodes: ContentNode[] = [];
    const others: ContentNode[] = [];
    for (const shape of doc.shapes) {
      const node = this.entries.get(shape.id)?.node;
      if (node) (isBaseShape(shape) ? baseNodes : others).push(node);
    }
    const ordered = [this.frameNode, ...baseNodes, ...others, this.previewNode].filter(
      (n): n is ContentNode => n !== null,
    );
    this.layer.removeChildren();
    if (ordered.length > 0) this.layer.add(...ordered);
  }
}
