import { addShape, emptyDoc, type AnnotationDoc } from './document';
import { History } from './history';
import { MAX_TEXT_LENGTH, STROKE_PX, isHexColor, textFontPx } from './style';
import { createTool, type ToolContext, type ToolController, type ToolOutcome } from './tools/tool';
import type { Box, Modifiers, Pt, ShapeDraft, StrokeLevel, ToolId, ToolStyle } from './types';

export interface EngineSnapshot {
  tool: ToolId | null;
  style: ToolStyle;
  canUndo: boolean;
  canRedo: boolean;
  shapeCount: number;
  editingText: Pt | null;
}

export type EngineListener = (
  s: EngineSnapshot,
  doc: AnnotationDoc,
  preview: ShapeDraft | null,
) => void;

export interface EngineOptions {
  scale: number;
  bounds: Box;
  style: ToolStyle;
  tool: ToolId | null;
}

function assertColor(hex: string): void {
  if (!isHexColor(hex)) throw new RangeError(`colour ${hex}`);
}

function assertStroke(s: StrokeLevel): void {
  if (!Object.hasOwn(STROKE_PX, s)) throw new RangeError(`stroke ${s}`);
}

export class AnnotationEngine {
  private readonly scale: number;
  private readonly bounds: Box;
  private readonly history = new History<AnnotationDoc>(emptyDoc);
  private readonly listeners = new Set<EngineListener>();
  private style: ToolStyle;
  private tool: ToolController | null;
  private preview: ShapeDraft | null = null;
  private editingText: Pt | null = null;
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
    const { fontSizePt, mosaicIntensity } = opts.style;
    if (!(Number.isFinite(fontSizePt) && fontSizePt > 0)) {
      throw new RangeError(`font size ${fontSizePt}`);
    }
    if (!Number.isFinite(mosaicIntensity)) {
      throw new RangeError(`mosaic intensity ${mosaicIntensity}`);
    }
    this.scale = opts.scale;
    this.bounds = { ...opts.bounds };
    this.style = { ...opts.style };
    this.tool = opts.tool === null ? null : createTool(opts.tool);
  }

  get doc(): AnnotationDoc {
    return this.history.current;
  }

  get snapshot(): EngineSnapshot {
    return {
      tool: this.tool?.id ?? null,
      style: { ...this.style },
      canUndo: this.history.canUndo,
      canRedo: this.history.canRedo,
      shapeCount: this.doc.shapes.length,
      editingText: this.editingText ? { ...this.editingText } : null,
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

  setTool(t: ToolId | null): void {
    if (this.disposed) return;
    this.endTextEdit();
    this.cancelDrag();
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

  commitText(text: string): void {
    const at = this.editingText;
    if (this.disposed || !at) return;
    this.editingText = null;
    const value = text.slice(0, MAX_TEXT_LENGTH);
    if (value.trim() !== '') {
      this.commit({
        kind: 'text',
        at,
        text: value,
        color: this.style.color,
        fontPx: textFontPx(this.style.fontSizePt, this.scale),
      });
    }
    this.emit();
  }

  cancelText(): void {
    if (this.disposed || !this.editingText) return;
    this.editingText = null;
    this.emit();
  }

  undo(): void {
    if (this.disposed) return;
    this.endTextEdit();
    this.cancelDrag();
    if (this.history.undo() !== null) this.emit();
  }

  redo(): void {
    if (this.disposed) return;
    this.endTextEdit();
    this.cancelDrag();
    if (this.history.redo() !== null) this.emit();
  }

  dispose(): void {
    this.cancelDrag();
    this.listeners.clear();
    this.textFlush = null;
    this.editingText = null;
    this.disposed = true;
  }

  private context(): ToolContext {
    return { style: this.style, scale: this.scale, bounds: this.bounds };
  }

  private apply(outcome: ToolOutcome): void {
    switch (outcome.kind) {
      case 'none':
        if (this.preview === null) return;
        this.preview = null;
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
        this.editingText = { ...outcome.at };
        break;
    }
    this.emit();
  }

  private commit(draft: ShapeDraft): void {
    const next = addShape(this.doc, draft);
    if (next !== this.doc) this.history.push(next);
  }

  private endTextEdit(): void {
    if (!this.editingText) return;
    this.textFlush?.();
    this.cancelText();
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
