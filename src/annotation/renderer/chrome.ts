import Konva from 'konva';
import type { AnnotationDoc } from '../document';
import { shapeFrame, type MeasureText } from '../hit-test';
import { SELECTION_CHROME } from '../style';
import { handlesOf } from '../transform';
import type { Shape, ShapeId, ShapePreview } from '../types';
import { measureText } from './nodes';

export class ChromeRenderer {
  private readonly layer: Konva.Layer;
  private readonly scale: number;
  private readonly measure: MeasureText;
  private shown: Shape | null = null;

  constructor(layer: Konva.Layer, opts: { scale: number; measure?: MeasureText }) {
    if (!Number.isFinite(opts.scale) || opts.scale <= 0) {
      throw new RangeError(`scale ${opts.scale}`);
    }
    this.layer = layer;
    this.scale = opts.scale;
    this.measure = opts.measure ?? measureText;
  }

  render(doc: AnnotationDoc, preview: ShapePreview | null, selected: ShapeId | null): void {
    const dragged = preview && 'id' in preview && preview.id === selected ? preview : null;
    const shape = dragged ?? doc.shapes.find((s) => s.id === selected) ?? null;
    if (shape === this.shown) return;
    this.shown = shape;
    this.layer.destroyChildren();
    if (shape) this.layer.add(...this.outline(shape), ...this.handles(shape));
    this.layer.batchDraw();
  }

  destroy(): void {
    this.shown = null;
    this.layer.destroyChildren();
  }

  private outline(shape: Shape): Konva.Rect[] {
    if (shape.kind === 'line' || shape.kind === 'arrow') return [];
    return [new Konva.Rect({ ...shapeFrame(shape, this.measure), ...this.stroke() })];
  }

  private handles(shape: Shape): Konva.Rect[] {
    const size = SELECTION_CHROME.handleCssPx * this.scale;
    return handlesOf(shape, this.measure).map(
      ({ at }) =>
        new Konva.Rect({
          x: at.x - size / 2,
          y: at.y - size / 2,
          width: size,
          height: size,
          fill: SELECTION_CHROME.handleFill,
          ...this.stroke(),
        }),
    );
  }

  private stroke(): Konva.ShapeConfig {
    return {
      stroke: SELECTION_CHROME.stroke,
      strokeWidth: SELECTION_CHROME.lineCssPx * this.scale,
      listening: false,
      perfectDrawEnabled: false,
    };
  }
}
