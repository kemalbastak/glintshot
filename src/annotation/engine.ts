import { addShape, emptyDoc, removeShape, replaceShape, type AnnotationDoc } from './document';
import { sameShape } from './fingerprint';
import { History } from './history';
import type { MeasureText } from './hit-test';
import { measureText } from './renderer/nodes';
import { HIT_TOLERANCE_CSS_PX, MAX_TEXT_LENGTH, STROKE_PX, isHexColor, textFontPx } from './style';
import { createTool, type ToolContext, type ToolController, type ToolOutcome } from './tools/tool';
import type {
  Box,
  Modifiers,
  Pt,
  Shape,
  ShapeDraft,
  ShapeId,
  ShapePreview,
  StrokeLevel,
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
}

export type EngineListener = (
  s: EngineSnapshot,
  doc: AnnotationDoc,
  preview: ShapePreview | null,
) => void;

export type ToolDefaults = Pick<ToolStyle, 'fontSizePt' | 'mosaicIntensity'>;

export interface EngineOptions {
  scale: number;
  bounds: Box;
  style: ToolStyle;
  tool: ToolId | null;
  measure?: MeasureText;
}

function assertColor(hex: string): void {
  if (!isHexColor(hex)) throw new RangeError(`colour ${hex}`);
}

function assertStroke(s: StrokeLevel): void {
  if (!Object.hasOwn(STROKE_PX, s)) throw new RangeError(`stroke ${s}`);
}

function assertDefaults({ fontSizePt, mosaicIntensity }: ToolDefaults): void {
  if (!(Number.isFinite(fontSizePt) && fontSizePt > 0)) {
    throw new RangeError(`font size ${fontSizePt}`);
  }
  if (!Number.isFinite(mosaicIntensity)) {
    throw new RangeError(`mosaic intensity ${mosaicIntensity}`);
  }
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
    this.style = { ...opts.style };
    this.tool = opts.tool === null ? null : createTool(opts.tool);
    this.tolerance = HIT_TOLERANCE_CSS_PX * opts.scale;
  }

  get doc(): AnnotationDoc {
    return this.history.current;
  }

  get bounds(): Box {
    return { ...this.area };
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

  setStroke(s: StrokeLevel): void {
    assertStroke(s);
    if (this.disposed) return;
    this.style = { ...this.style, stroke: s };
    this.emit();
  }

  setDefaults({ fontSizePt, mosaicIntensity }: ToolDefaults): void {
    assertDefaults({ fontSizePt, mosaicIntensity });
    if (this.disposed) return;
    this.style = { ...this.style, fontSizePt, mosaicIntensity };
    this.emit();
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

  deleteSelected(): void {
    if (this.disposed || this.selected === null) return;
    this.cancelDrag();
    this.history.push(removeShape(this.doc, this.selected));
    this.selected = null;
    this.emit();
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

  private travel(step: () => AnnotationDoc | null): void {
    if (this.disposed) return;
    this.endTextEdit();
    const droppedPreview = this.preview !== null;
    this.cancelDrag();
    const travelled = step() !== null;
    if (!this.doc.shapes.some((s) => s.id === this.selected)) this.selected = null;
    if (travelled || droppedPreview) this.emit();
  }

  private context(): ToolContext {
    return {
      style: this.style,
      scale: this.scale,
      bounds: this.area,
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
    const next = addShape(this.doc, draft);
    if (next !== this.doc) this.history.push(next);
  }

  private commitTransform(shape: Shape): void {
    const current = this.doc.shapes.find((s) => s.id === shape.id);
    if (current && !sameShape(current, shape)) this.history.push(replaceShape(this.doc, shape));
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
