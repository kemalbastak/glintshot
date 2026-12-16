import { arrowStyleOf, withArrowStyle } from './arrow';
import type { AssetStore, ImageAsset } from './assets';
import { applyCrop, clampCrop } from './crop';
import { addShape, emptyDoc, removeShape, replaceShape, type AnnotationDoc } from './document';
import { sameShape } from './fingerprint';
import { intersect, isFiniteBox, sameBox } from './geometry';
import { History } from './history';
import type { MeasureText } from './hit-test';
import { measureText } from './renderer/nodes';
import {
  HIT_TOLERANCE_CSS_PX,
  MAX_TEXT_LENGTH,
  isArrowStyle,
  isHexColor,
  isMosaicMode,
  isStrokePt,
  strokePtOf,
  textFontPx,
  withStroke,
} from './style';
import { createTool, type ToolContext, type ToolController, type ToolOutcome } from './tools/tool';
import type {
  ArrowStyle,
  AssetId,
  Box,
  Modifiers,
  Pt,
  Shape,
  ShapeDraft,
  ShapeId,
  ShapePreview,
  StrokedShape,
  ToolId,
  ToolStyle,
} from './types';

export interface EngineSnapshot {
  tool: ToolId | null;
  style: ToolStyle;
  canUndo: boolean;
  canRedo: boolean;
  shapeCount: number;
  editingText: Pt | null;
  selected: ShapeId | null;
  canDelete: boolean;
  textPending: boolean;
  selectedArrow: ArrowStyle | null;
  selectedStroke: number | null;
}

export type EngineListener = (
  s: EngineSnapshot,
  doc: AnnotationDoc,
  preview: ShapePreview | null,
) => void;

export type ToolDefaults = Pick<
  ToolStyle,
  'fontSizePt' | 'mosaicIntensity' | 'mosaicMode' | 'arrowStyle'
>;

export interface EngineOptions {
  scale: number;
  bounds: Box;
  style: ToolStyle;
  tool: ToolId | null;
  measure?: MeasureText;
  assets?: AssetStore;
}

const INSERTED_SHARE_OF_VIEW = 0.8;

function centredIn(view: Box, { width, height }: ImageAsset): Box {
  const scale = Math.min(
    1,
    (INSERTED_SHARE_OF_VIEW * view.width) / width,
    (INSERTED_SHARE_OF_VIEW * view.height) / height,
  );
  const size = {
    width: Math.max(1, Math.round(width * scale)),
    height: Math.max(1, Math.round(height * scale)),
  };
  return {
    x: Math.round(view.x + (view.width - size.width) / 2),
    y: Math.round(view.y + (view.height - size.height) / 2),
    ...size,
  };
}

function assertFinite(box: Box): void {
  const { x, y, width, height } = box;
  if (!isFiniteBox(box)) throw new RangeError(`box ${x},${y} ${width}x${height}`);
}

function assertColor(hex: string): void {
  if (!isHexColor(hex)) throw new RangeError(`colour ${hex}`);
}

function assertStroke(pt: number): void {
  if (!isStrokePt(pt)) throw new RangeError(`stroke ${pt}`);
}

function assertArrowStyle(s: ArrowStyle): void {
  if (!isArrowStyle(s)) throw new RangeError(`arrow style ${s}`);
}

function assertDefaults(defaults: ToolDefaults): void {
  const { fontSizePt, mosaicIntensity, mosaicMode, arrowStyle } = defaults;
  if (!(Number.isFinite(fontSizePt) && fontSizePt > 0)) {
    throw new RangeError(`font size ${fontSizePt}`);
  }
  if (!Number.isFinite(mosaicIntensity)) {
    throw new RangeError(`mosaic intensity ${mosaicIntensity}`);
  }
  if (mosaicMode !== undefined && !isMosaicMode(mosaicMode)) {
    throw new RangeError(`mosaic mode ${String(mosaicMode)}`);
  }
  if (arrowStyle !== undefined) assertArrowStyle(arrowStyle);
}

interface StrokeChange {
  shape: StrokedShape;
  restyled: StrokedShape;
}

interface TextEdit {
  at: Pt;
  fontPx: number;
  pending: boolean;
}

export class AnnotationEngine {
  private readonly scale: number;
  private readonly area: Box;
  private readonly measure: MeasureText;
  private readonly assets: AssetStore | null;
  private readonly insertedAssets = new Set<AssetId>();
  private readonly history = new History<AnnotationDoc>(emptyDoc);
  private readonly listeners = new Set<EngineListener>();
  private style: ToolStyle;
  private tool: ToolController | null;
  private tolerance: number;
  private preview: ShapePreview | null = null;
  private selected: ShapeId | null = null;
  private textEdit: TextEdit | null = null;
  private textFlush: (() => void) | null = null;
  private disposed = false;

  constructor(opts: EngineOptions) {
    if (!Number.isFinite(opts.scale) || opts.scale <= 0) {
      throw new RangeError(`scale ${opts.scale}`);
    }
    const { width, height } = opts.bounds;
    if (!(width > 0 && height > 0)) throw new RangeError(`bounds ${width}x${height}`);
    assertColor(opts.style.color);
    assertStroke(opts.style.stroke);
    assertDefaults(opts.style);
    this.scale = opts.scale;
    this.area = { ...opts.bounds };
    this.measure = opts.measure ?? measureText;
    this.assets = opts.assets ?? null;
    this.style = { ...opts.style };
    this.tool = opts.tool === null ? null : createTool(opts.tool);
    this.tolerance = HIT_TOLERANCE_CSS_PX * opts.scale;
  }

  get doc(): AnnotationDoc {
    return this.history.current;
  }

  get bounds(): Box {
    const { region } = this.doc;
    return region ? { ...region, x: 0, y: 0 } : { ...this.area };
  }

  get snapshot(): EngineSnapshot {
    return {
      tool: this.tool?.id ?? null,
      style: { ...this.style },
      canUndo: this.history.canUndo,
      canRedo: this.history.canRedo,
      shapeCount: this.doc.shapes.length,
      editingText: this.textEdit ? { ...this.textEdit.at } : null,
      selected: this.selected,
      canDelete: this.selected !== null,
      textPending: this.textEdit?.pending ?? false,
      selectedArrow: this.selectedArrow,
      selectedStroke: this.selectedStroke,
    };
  }

  subscribe(l: EngineListener): () => void {
    this.listeners.add(l);
    return () => {
      this.listeners.delete(l);
    };
  }

  setTextFlush(flush: (() => void) | null): void {
    this.textFlush = flush;
  }

  setHitTolerance(px: number): void {
    if (!(Number.isFinite(px) && px >= 0)) throw new RangeError(`hit tolerance ${px}`);
    this.tolerance = px;
  }

  setTool(t: ToolId | null): void {
    if (this.disposed) return;
    this.endTextEdit();
    this.cancelDrag();
    if (this.tool?.id !== t) this.selected = null;
    this.tool = t === null ? null : createTool(t);
    this.emit();
  }

  setColor(hex: string): void {
    assertColor(hex);
    if (this.disposed) return;
    this.style = { ...this.style, color: hex };
    this.emit();
  }

  setStroke(pt: number): void {
    assertStroke(pt);
    if (this.disposed) return;
    this.style = { ...this.style, stroke: pt };
    this.emit();
  }

  setDefaults(next: ToolDefaults): void {
    assertDefaults(next);
    if (this.disposed) return;
    const { fontSizePt, mosaicIntensity, mosaicMode, arrowStyle } = next;
    this.style = {
      ...this.style,
      fontSizePt,
      mosaicIntensity,
      ...(mosaicMode && { mosaicMode }),
      ...(arrowStyle && { arrowStyle }),
    };
    this.emit();
  }

  setArrowStyle(id: ShapeId, style: ArrowStyle): void {
    assertArrowStyle(style);
    if (this.disposed) return;
    const shape = this.doc.shapes.find((s) => s.id === id);
    if (shape?.kind !== 'arrow' || arrowStyleOf(shape) === style) return;
    this.cancelDrag();
    this.commitTransform(withArrowStyle(shape, style));
    this.emit();
  }

  previewStroke(id: ShapeId, pt: number): void {
    const change = this.strokeChange(id, pt);
    if (!change) return;
    const { shape, restyled } = change;
    const before = this.preview;
    this.cancelDrag();
    this.preview = shape.strokeWidth === restyled.strokeWidth ? null : restyled;
    if (before !== this.preview) this.emit();
  }

  commitStroke(id: ShapeId, pt: number): void {
    const change = this.strokeChange(id, pt);
    if (!change) return;
    const before = { doc: this.doc, preview: this.preview };
    this.cancelDrag();
    this.commitTransform(change.restyled);
    if (before.doc !== this.doc || before.preview !== null) this.emit();
  }

  pointerDown(p: Pt, m: Modifiers): void {
    if (this.disposed || !this.tool) return;
    this.endTextEdit();
    this.apply(this.tool.down(p, m, this.context()));
  }

  pointerMove(p: Pt, m: Modifiers): void {
    if (this.disposed || !this.tool) return;
    this.apply(this.tool.move(p, m, this.context()));
  }

  pointerUp(p: Pt, m: Modifiers): void {
    if (this.disposed || !this.tool) return;
    this.apply(this.tool.up(p, m, this.context()));
  }

  textInput(hasText: boolean): void {
    if (this.disposed || !hasText || !this.textEdit || this.textEdit.pending) return;
    this.textEdit = { ...this.textEdit, pending: true };
    this.emit();
  }

  commitText(text: string): void {
    if (this.disposed || !this.textEdit) return;
    const { at, fontPx } = this.textEdit;
    this.textEdit = null;
    const value = text.slice(0, MAX_TEXT_LENGTH);
    if (value.trim() !== '') {
      this.commit({ kind: 'text', at, text: value, color: this.style.color, fontPx });
    }
    this.emit();
  }

  cancelText(): void {
    if (this.disposed || !this.textEdit) return;
    this.textEdit = null;
    this.emit();
  }

  endTextEdit(): void {
    if (!this.textEdit) return;
    this.textFlush?.();
    this.cancelText();
  }

  deselect(): void {
    if (this.disposed || this.selected === null) return;
    this.cancelDrag();
    this.selected = null;
    this.emit();
  }

  deleteSelected(): void {
    if (this.disposed || this.selected === null) return;
    this.cancelDrag();
    this.record(removeShape(this.doc, this.selected));
    this.selected = null;
    this.emit();
  }

  insertImage(asset: ImageAsset, visible: Box): boolean {
    if (this.disposed) return false;
    if (this.assets?.get(asset.id) !== asset) throw new RangeError(`image asset ${asset.id}`);
    assertFinite(visible);
    this.insertedAssets.delete(asset.id);
    this.endTextEdit();
    this.cancelDrag();
    const view = intersect(visible, this.bounds) ?? this.bounds;
    const before = this.doc;
    this.insertedAssets.add(asset.id);
    this.record(addShape(before, { kind: 'image', box: centredIn(view, asset), asset: asset.id }));
    const inserted = this.doc !== before;
    if (inserted) {
      this.tool = createTool('select');
      this.selected = before.nextId;
    }
    this.emit();
    return inserted;
  }

  crop(box: Box): boolean {
    const crop = this.disposed ? null : clampCrop(box, this.bounds);
    if (!crop) return false;
    this.endTextEdit();
    this.cancelDrag();
    if (!sameBox(crop, this.bounds)) this.record(applyCrop(this.doc, crop, this.measure));
    this.selected = null;
    this.emit();
    return true;
  }

  undo(): void {
    this.travel(() => this.history.undo());
  }

  redo(): void {
    this.travel(() => this.history.redo());
  }

  dispose(): void {
    this.cancelDrag();
    this.listeners.clear();
    this.textFlush = null;
    this.textEdit = null;
    this.selected = null;
    this.disposed = true;
  }

  private get selectedShape(): Shape | null {
    if (this.selected === null) return null;
    return this.doc.shapes.find((s) => s.id === this.selected) ?? null;
  }

  private get selectedArrow(): ArrowStyle | null {
    const shape = this.selectedShape;
    return shape?.kind === 'arrow' ? arrowStyleOf(shape) : null;
  }

  private get selectedStroke(): number | null {
    const shape = this.selectedShape;
    return shape && strokePtOf(shape, this.scale);
  }

  private strokeChange(id: ShapeId, pt: number): StrokeChange | null {
    assertStroke(pt);
    if (this.disposed) return null;
    const shape = this.doc.shapes.find((s) => s.id === id);
    if (!shape || !('strokeWidth' in shape)) return null;
    return { shape, restyled: withStroke(shape, pt, this.scale) };
  }

  private get frame(): Box {
    const { region } = this.doc;
    if (!region) return this.area;
    return { ...this.area, x: this.area.x - region.x, y: this.area.y - region.y };
  }

  private travel(step: () => AnnotationDoc | null): void {
    if (this.disposed) return;
    this.endTextEdit();
    const droppedPreview = this.preview !== null;
    this.cancelDrag();
    const { region } = this.doc;
    const travelled = step() !== null;
    const selectionRemains =
      this.doc.region === region && this.doc.shapes.some((s) => s.id === this.selected);
    if (!selectionRemains) this.selected = null;
    if (travelled || droppedPreview) this.emit();
  }

  private context(): ToolContext {
    return {
      style: this.style,
      scale: this.scale,
      bounds: this.bounds,
      frame: this.frame,
      doc: this.doc,
      selected: this.selected,
      tolerance: this.tolerance,
      measure: this.measure,
    };
  }

  private apply(outcome: ToolOutcome): void {
    switch (outcome.kind) {
      case 'none':
        if (this.preview === null) return;
        this.preview = null;
        break;
      case 'select':
        if (this.selected === outcome.id) return;
        this.selected = outcome.id;
        break;
      case 'transform':
        this.preview = outcome.done ? null : outcome.shape;
        if (outcome.done) this.commitTransform(outcome.shape);
        break;
      case 'preview':
        this.preview = outcome.draft;
        break;
      case 'commit':
        this.preview = null;
        this.commit(outcome.draft);
        break;
      case 'edit-text':
        this.preview = null;
        this.textEdit = {
          at: { ...outcome.at },
          fontPx: textFontPx(this.style.fontSizePt, this.scale),
          pending: false,
        };
        break;
    }
    this.emit();
  }

  private commit(draft: ShapeDraft): void {
    this.record(addShape(this.doc, draft));
  }

  private commitTransform(shape: Shape): void {
    const current = this.doc.shapes.find((s) => s.id === shape.id);
    if (current && !sameShape(current, shape)) this.record(replaceShape(this.doc, shape));
  }

  private record(next: AnnotationDoc): void {
    if (next !== this.doc) this.history.push(next);
    this.releaseForgottenAssets();
  }

  private releaseForgottenAssets(): void {
    if (!this.assets || this.insertedAssets.size === 0) return;
    const reachable = new Set<AssetId>();
    for (const { shapes } of this.history.reachable) {
      for (const shape of shapes) if (shape.kind === 'image') reachable.add(shape.asset);
    }
    for (const id of this.insertedAssets) {
      if (reachable.has(id)) continue;
      this.assets.release(id);
      this.insertedAssets.delete(id);
    }
  }

  private cancelDrag(): void {
    this.tool?.cancel();
    this.preview = null;
  }

  private emit(): void {
    if (this.listeners.size === 0) return;
    const snapshot = this.snapshot;
    for (const l of this.listeners) l(snapshot, this.doc, this.preview);
  }
}
