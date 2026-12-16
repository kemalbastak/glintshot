import Konva from 'konva';
import type { AnnotationEngine, ArrowStyle, EngineSnapshot, ShapeId, ToolId } from '../annotation';
import type { LastToolId, ToolDefaultsView, ToolStateView } from '../ipc/types';

export function sameSnapshot(a: EngineSnapshot, b: EngineSnapshot): boolean {
  return (
    a.tool === b.tool &&
    a.style.color === b.style.color &&
    a.style.stroke === b.style.stroke &&
    a.canUndo === b.canUndo &&
    a.canRedo === b.canRedo &&
    a.shapeCount === b.shapeCount &&
    a.selected === b.selected &&
    a.canDelete === b.canDelete &&
    a.textPending === b.textPending &&
    a.selectedArrow === b.selectedArrow &&
    a.selectedStroke === b.selectedStroke &&
    a.editingText?.x === b.editingText?.x &&
    a.editingText?.y === b.editingText?.y
  );
}

export function rememberable(tool: ToolId | null): LastToolId | null {
  return tool === 'image' || tool === 'crop' ? null : tool;
}

export function sameToolState(a: ToolStateView, b: ToolStateView): boolean {
  return a.tool === b.tool && a.color === b.color && a.stroke === b.stroke;
}

export function applyToolDefaults(
  engine: AnnotationEngine,
  before: ToolDefaultsView,
  next: ToolDefaultsView,
): void {
  const { fontSizePt, mosaicIntensity, mosaicMode, arrowStyle, color, stroke } = next;
  engine.setDefaults({ fontSizePt, mosaicIntensity, mosaicMode, arrowStyle });
  const { style, editingText } = engine.snapshot;
  if (next.rememberLastTool || editingText) return;
  if (color !== before.color && style.color === before.color) engine.setColor(color);
  if (stroke !== before.stroke && style.stroke === before.stroke) engine.setStroke(stroke);
}

export function restyleSelectedArrow(engine: AnnotationEngine, style: ArrowStyle): void {
  const { selected } = engine.snapshot;
  if (selected !== null) engine.setArrowStyle(selected, style);
}

export class StrokeDrag {
  private shape: ShapeId | null = null;
  private styleBefore: number | null = null;

  preview(engine: AnnotationEngine, pt: number): void {
    const { selected, selectedStroke, style } = engine.snapshot;
    this.shape = selectedStroke === null ? null : selected;
    if (this.shape !== null) {
      engine.previewStroke(this.shape, pt);
      return;
    }
    const before = this.styleBefore ?? style.stroke;
    this.styleBefore = pt === before ? null : before;
    engine.setStroke(pt);
  }

  commit(engine: AnnotationEngine, pt: number): void {
    const { shape } = this;
    this.shape = null;
    this.styleBefore = null;
    if (shape !== null && shape === engine.snapshot.selected) engine.commitStroke(shape, pt);
    engine.setStroke(pt);
  }

  committedStroke({ style }: EngineSnapshot): number {
    return this.styleBefore ?? style.stroke;
  }
}

export function offscreenStage(width: number, height: number): Konva.Stage {
  return new Konva.Stage({ container: document.createElement('div'), width, height });
}

export function fillLayer(root: HTMLElement): HTMLElement {
  const layer = document.createElement('div');
  Object.assign(layer.style, { position: 'absolute', inset: '0' });
  root.appendChild(layer);
  return layer;
}
