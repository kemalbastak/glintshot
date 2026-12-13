import Konva from 'konva';
import type { AssetStore } from '../assets';
import { documentArea } from '../base-layer';
import { emptyDoc, isBaseShape, stepNumbers, type AnnotationDoc } from '../document';
import { sameBox } from '../geometry';
import { assertFrame } from '../mosaic';
import type { Box, FramePixels, Shape, ShapeDraft, ShapeId, ShapePreview } from '../types';
import type { Viewport } from '../viewport';
import { CoveredFrame } from './covered-frame';
import { DraftPreview, type MakeDraft, type MosaicShapeDraft } from './draft-preview';
import { LayerPlacement } from './layer-placement';
import { MosaicDraft, withMargin } from './mosaic-draft';
import { createNode, imageConfig, nodeSpec, updateNode } from './nodes';
import { wholePixelClip } from './whole-pixel-clip';

export type { FramePixels } from '../types';

type ContentNode = Konva.Group | Konva.Shape;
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

function sameShapes(a: readonly Shape[], b: readonly Shape[]): boolean {
  return a.length === b.length && a.every((shape, i) => shape === b[i]);
}

function drawnMosaic(preview: ShapePreview | null): MosaicShapeDraft | null {
  return preview?.kind === 'mosaic' && !('id' in preview) ? preview : null;
}

function sameCover(a: Box | null, b: Box | null): boolean {
  return a === b || (a !== null && b !== null && sameBox(a, b));
}

export class KonvaRenderer {
  private readonly layer: Konva.Layer;
  private readonly placement: LayerPlacement;
  private readonly scale: number;
  private readonly assets: AssetStore | undefined;
  private readonly makeDraft: MakeDraft;
  private readonly entries = new Map<ShapeId, Entry>();
  private readonly coveredFrame = new CoveredFrame();
  private frameNode: Konva.Image | null = null;
  private frame: FramePixels | null = null;
  private source: CanvasImageSource | null = null;
  private covered: AnnotationDoc = emptyDoc;
  private coveredIsStale = false;
  private draftCover: Box | null = null;
  private draft: DraftPreview | null = null;
  private previewDraft: ShapeDraft | null = null;
  private previewNode: ContentNode | null = null;

  constructor(layer: Konva.Layer, opts: { scale: number; assets?: AssetStore; draft?: MakeDraft }) {
    if (!Number.isFinite(opts.scale) || opts.scale <= 0) {
      throw new RangeError(`scale ${opts.scale}`);
    }
    this.layer = layer;
    this.placement = new LayerPlacement(layer);
    this.scale = opts.scale;
    this.assets = opts.assets;
    this.makeDraft = opts.draft ?? ((compose) => new MosaicDraft(compose));
    layer.on('beforeDraw.draft', () => {
      if (this.draft && !this.draft.advance()) layer.batchDraw();
    });
  }

  get shownFrame(): CanvasImageSource | null {
    return this.frameNode?.image() ?? null;
  }

  setViewport(v: Viewport | null): void {
    this.placement.apply(v);
    this.layer.batchDraw();
  }

  setFrame(source: CanvasImageSource, pixels: FramePixels): void {
    assertFrame(pixels);
    this.frame = pixels;
    this.source = source;
    this.frameNode?.destroy();
    this.frameNode = new Konva.Image({
      image: undefined,
      listening: false,
      perfectDrawEnabled: false,
    });
    this.showFrame();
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
    const drawn = drawnMosaic(preview);
    const lastCovered = drawn ? shapes.length - 1 : lastMosaic;
    this.cover(
      doc,
      shapes.slice(0, lastCovered + 1).filter(isBaseShape),
      drawn && withMargin(drawn.box),
    );
    let reorder = this.updateDraft(doc, drawn);
    const live = new Set<ShapeId>();
    for (const [index, shape] of shapes.entries()) {
      if (index <= lastCovered && isBaseShape(shape)) continue;
      live.add(shape.id);
      const step = numbers.get(shape.id);
      const entry = this.entries.get(shape.id);
      if (entry && entry.shape === shape && entry.step === step) continue;
      if (entry?.shape.kind === shape.kind && entry.step === step) {
        if (shape.kind === 'image')
          entry.node.setAttrs(imageConfig(shape.box, this.sourceOf(shape)));
        else updateNode(entry.node, nodeSpec(shape, step, this.scale));
        entry.shape = shape;
        continue;
      }
      entry?.node.destroy();
      this.entries.delete(shape.id);
      this.entries.set(shape.id, { shape, step, node: this.build(shape, step) });
      reorder = true;
    }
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
    this.layer.off('beforeDraw.draft');
    this.draft?.destroy();
    this.draft = null;
    this.draftCover = null;
    this.previewNode?.destroy();
    this.previewNode = null;
    this.previewDraft = null;
    this.frameNode?.destroy();
    this.frameNode = null;
    this.frame = null;
    this.source = null;
    this.layer.setAttr('clipFunc', undefined);
    this.covered = emptyDoc;
    this.coveredIsStale = false;
    this.coveredFrame.clear();
  }

  private cover(doc: AnnotationDoc, shapes: readonly Shape[], draftCover: Box | null): void {
    const sameDoc = doc.region === this.covered.region && sameShapes(shapes, this.covered.shapes);
    if (!sameDoc || !sameCover(draftCover, this.draftCover)) {
      this.covered = { ...doc, shapes };
      this.draftCover = draftCover;
      this.coveredIsStale = true;
    }
    if (this.coveredIsStale) this.showFrame();
  }

  private showFrame(): void {
    const { covered, draftCover, frame, frameNode, source } = this;
    if (!frameNode || !frame || !source) return;
    const shown = documentArea(frame, covered);
    const composed = shown !== null && (covered.shapes.length > 0 || draftCover !== null);
    frameNode.visible(shown !== null);
    this.layer.clipFunc(wholePixelClip(shown?.width ?? 0, shown?.height ?? 0));
    if (shown) {
      const image = composed
        ? this.coveredFrame.paint(frame, covered, this.assets, shown, draftCover)
        : source;
      frameNode.image(image);
      frameNode.size({ width: shown.width, height: shown.height });
      frameNode.crop(covered.region && !composed ? shown : { x: 0, y: 0, width: 0, height: 0 });
    }
    if (!composed) this.coveredFrame.clear();
    this.coveredIsStale = false;
  }

  private updateDraft(doc: AnnotationDoc, drawn: MosaicShapeDraft | null): boolean {
    const { draft, frame } = this;
    if (drawn && draft?.shows(doc, drawn)) {
      draft.resize(drawn);
      return false;
    }
    draft?.destroy();
    this.draft =
      drawn && frame
        ? new DraftPreview({ frame, doc, assets: this.assets }, drawn, this.makeDraft)
        : null;
    return draft !== this.draft;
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

  private build(shape: Shape, step: number | undefined): ContentNode {
    if (shape.kind === 'image')
      return new Konva.Image(imageConfig(shape.box, this.sourceOf(shape)));
    return createNode(nodeSpec(shape, step, this.scale));
  }

  private restack(shapes: readonly Shape[]): void {
    const baseNodes: ContentNode[] = [];
    const others: ContentNode[] = [];
    for (const shape of shapes) {
      const node = this.entries.get(shape.id)?.node;
      if (node) (isBaseShape(shape) ? baseNodes : others).push(node);
    }
    const drawn = this.draft?.node ?? null;
    const ordered = [this.frameNode, ...baseNodes, drawn, ...others, this.previewNode].filter(
      (n): n is ContentNode => n !== null,
    );
    this.layer.removeChildren();
    if (ordered.length > 0) this.layer.add(...ordered);
  }
}
