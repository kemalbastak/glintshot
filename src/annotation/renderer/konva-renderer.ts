import Konva from 'konva';
import type { AssetStore } from '../assets';
import { composeBase, documentArea, regionOrigin } from '../base-layer';
import { isBaseShape, stepNumbers, type AnnotationDoc } from '../document';
import { intersect, roundBox } from '../geometry';
import { expand } from '../hit-test';
import { assertFrame } from '../mosaic';
import type { Box, FramePixels, Shape, ShapeDraft, ShapeId, ShapePreview } from '../types';
import type { Viewport } from '../viewport';
import { LayerPlacement } from './layer-placement';
import { createNode, imageConfig, nodeSpec, updateNode } from './nodes';

export type { FramePixels } from '../types';

const BASE_PATCH_MARGIN = 64;

type ContentNode = Konva.Group | Konva.Shape;
type MosaicShape = Extract<Shape, { kind: 'mosaic' }>;
type ImageShape = Extract<Shape, { kind: 'image' }>;

interface Entry {
  shape: Shape;
  step: number | undefined;
  node: ContentNode;
}

function lastMosaicIndex(shapes: readonly Shape[]): number {
  for (let i = shapes.length - 1; i >= 0; i -= 1) {
    if (shapes[i]?.kind === 'mosaic') return i;
  }
  return -1;
}

export class KonvaRenderer {
  private readonly layer: Konva.Layer;
  private readonly placement: LayerPlacement;
  private readonly scale: number;
  private readonly assets: AssetStore | undefined;
  private readonly entries = new Map<ShapeId, Entry>();
  private frameNode: Konva.Image | null = null;
  private frame: FramePixels | null = null;
  private region: Box | null = null;
  private base: readonly Shape[] = [];
  private previewDraft: ShapeDraft | null = null;
  private previewNode: ContentNode | null = null;

  constructor(layer: Konva.Layer, opts: { scale: number; assets?: AssetStore }) {
    if (!Number.isFinite(opts.scale) || opts.scale <= 0) {
      throw new RangeError(`scale ${opts.scale}`);
    }
    this.layer = layer;
    this.placement = new LayerPlacement(layer);
    this.scale = opts.scale;
    this.assets = opts.assets;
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
    this.showRegion();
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
    const lastMosaic = lastMosaicIndex(doc.shapes);
    const moved = preview && 'id' in preview ? preview : null;
    const movedAt = moved ? doc.shapes.findIndex((s) => s.id === moved.id) : -1;
    const movesInPlace =
      moved !== null && (!isBaseShape(moved) || (moved.kind === 'image' && movedAt > lastMosaic));
    const movedInPlace = movesInPlace ? moved : null;
    const overlaid = movedInPlace ? null : preview;
    const shapes = movedInPlace
      ? doc.shapes.map((s) => (s.id === movedInPlace.id ? movedInPlace : s))
      : doc.shapes;
    const base = shapes.filter(isBaseShape);
    const staleFrom = this.staleFrom(doc, base);
    let reorder = false;
    let baseCount = 0;
    const live = new Set<ShapeId>();
    for (const shape of shapes) {
      live.add(shape.id);
      if (isBaseShape(shape)) baseCount += 1;
      const step = numbers.get(shape.id);
      const entry = this.entries.get(shape.id);
      const isStale = shape.kind === 'mosaic' && baseCount > staleFrom;
      if (entry && entry.shape === shape && entry.step === step && !isStale) continue;
      if (entry?.shape.kind === shape.kind && entry.step === step && shape.kind !== 'mosaic') {
        if (shape.kind === 'image')
          entry.node.setAttrs(imageConfig(shape.box, this.sourceOf(shape)));
        else updateNode(entry.node, nodeSpec(shape, step, this.scale));
        entry.shape = shape;
        continue;
      }
      entry?.node.destroy();
      this.entries.delete(shape.id);
      const node = this.build(doc, shape, step, base.slice(0, baseCount));
      if (node) this.entries.set(shape.id, { shape, step, node });
      reorder = true;
    }
    this.base = base;
    for (const [id, entry] of this.entries) {
      if (live.has(id)) continue;
      entry.node.destroy();
      this.entries.delete(id);
    }
    if (overlaid !== this.previewDraft) reorder = this.updatePreview(overlaid) || reorder;
    if (reorder) this.restack(shapes);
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
    if (this.region) this.clipTo(null);
    this.region = null;
    this.base = [];
  }

  private staleFrom(doc: AnnotationDoc, base: readonly Shape[]): number {
    if (doc.region !== this.region) {
      if (doc.region || this.region) this.clipTo(doc.region);
      this.region = doc.region;
      this.showRegion();
      return 0;
    }
    let same = 0;
    while (same < base.length && base[same] === this.base[same]) same += 1;
    return same;
  }

  private clipTo(region: Box | null): void {
    const size = region ? roundBox(region) : null;
    this.layer.setAttrs({
      clipX: size ? 0 : undefined,
      clipY: size ? 0 : undefined,
      clipWidth: size?.width,
      clipHeight: size?.height,
    });
  }

  private showRegion(): void {
    if (!this.frameNode || !this.frame) return;
    const shown = documentArea(this.frame, { region: this.region });
    this.frameNode.visible(shown !== null);
    if (!shown) return;
    this.frameNode.size({ width: shown.width, height: shown.height });
    this.frameNode.crop(this.region ? shown : { x: 0, y: 0, width: 0, height: 0 });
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

  private sourceOf(shape: ImageShape): CanvasImageSource {
    const asset = this.assets?.get(shape.asset);
    if (!asset) throw new RangeError(`image asset ${shape.asset} is not in the store`);
    return asset.source;
  }

  private build(
    doc: AnnotationDoc,
    shape: Shape,
    step: number | undefined,
    below: readonly Shape[],
  ): ContentNode | null {
    if (shape.kind === 'image')
      return new Konva.Image(imageConfig(shape.box, this.sourceOf(shape)));
    if (shape.kind === 'mosaic') return this.patch(doc, shape, below);
    return createNode(nodeSpec(shape, step, this.scale));
  }

  private patch(
    doc: AnnotationDoc,
    shape: MosaicShape,
    below: readonly Shape[],
  ): Konva.Image | null {
    const { frame } = this;
    const shown = frame && documentArea(frame, doc);
    if (!frame || !shown) return null;
    const at = regionOrigin(doc);
    const box = roundBox(shape.box);
    const rect = intersect({ ...box, x: box.x + at.x, y: box.y + at.y }, shown);
    const area = rect && intersect(expand(rect, BASE_PATCH_MARGIN), shown);
    if (!rect || !area) return null;
    const pixels = composeBase(frame, { ...doc, shapes: below }, this.assets, area);
    const canvas = Konva.Util.createCanvasElement();
    canvas.width = area.width;
    canvas.height = area.height;
    const ctx = canvas.getContext('2d');
    if (!ctx) throw new Error('2d canvas context unavailable');
    ctx.putImageData(new ImageData(pixels, area.width, area.height), 0, 0);
    return new Konva.Image({
      x: rect.x - at.x,
      y: rect.y - at.y,
      offsetX: rect.x - area.x,
      offsetY: rect.y - area.y,
      width: area.width,
      height: area.height,
      image: canvas,
      listening: false,
      perfectDrawEnabled: false,
    });
  }

  private restack(shapes: readonly Shape[]): void {
    const baseNodes: ContentNode[] = [];
    const others: ContentNode[] = [];
    for (const shape of shapes) {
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
