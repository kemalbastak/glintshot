import Konva from 'konva';
import { HANDLES, handlePoint } from '../box-handles';
import type { AnnotationDoc } from '../document';
import { intersect } from '../geometry';
import { shapeFrame, type MeasureText } from '../hit-test';
import { CROP_DIM_COLOR, SELECTION_CHROME } from '../style';
import { handlesOf } from '../transform';
import type { Box, Pt, Shape, ShapeId, ShapePreview } from '../types';
import type { Viewport } from '../viewport';
import { LayerPlacement } from './layer-placement';
import { measureText } from './nodes';

interface ShownCrop {
  crop: Box;
  area: Box;
}

function boxPath({ x, y, width, height }: Box): string {
  return `M${x} ${y}h${width}v${height}h${-width}Z`;
}

export class ChromeRenderer {
  private readonly layer: Konva.Layer;
  private readonly placement: LayerPlacement;
  private readonly unzoomedScale: number;
  private readonly measure: MeasureText;
  private scale: number;
  private shown: Shape | null = null;
  private shownCrop: ShownCrop | null = null;
  private selectionNodes: Konva.Shape[] = [];
  private cropNodes: Konva.Shape[] = [];

  constructor(layer: Konva.Layer, opts: { scale: number; measure?: MeasureText }) {
    if (!Number.isFinite(opts.scale) || opts.scale <= 0) {
      throw new RangeError(`scale ${opts.scale}`);
    }
    this.layer = layer;
    this.placement = new LayerPlacement(layer);
    this.unzoomedScale = opts.scale;
    this.scale = opts.scale;
    this.measure = opts.measure ?? measureText;
  }

  setViewport(v: Viewport | null): void {
    this.placement.apply(v);
    const scale = v ? 1 / v.zoom : this.unzoomedScale;
    if (scale !== this.scale) {
      this.scale = scale;
      this.drawSelection();
      this.drawCrop();
    }
    this.layer.batchDraw();
  }

  render(doc: AnnotationDoc, preview: ShapePreview | null, selected: ShapeId | null): void {
    const dragged = preview && 'id' in preview && preview.id === selected ? preview : null;
    const shape = dragged ?? doc.shapes.find((s) => s.id === selected) ?? null;
    if (shape === this.shown) return;
    this.shown = shape;
    this.drawSelection();
    this.layer.batchDraw();
  }

  renderCrop(crop: Box | null, area: Box): void {
    this.shownCrop = crop && { crop: { ...crop }, area: { ...area } };
    this.drawCrop();
    this.layer.batchDraw();
  }

  destroy(): void {
    this.shown = null;
    this.shownCrop = null;
    this.drawSelection();
    this.drawCrop();
  }

  private drawSelection(): void {
    const shape = this.shown;
    const nodes = shape
      ? [
          ...this.outline(shape),
          ...this.handles(handlesOf(shape, this.measure).map(({ at }) => at)),
        ]
      : [];
    this.selectionNodes = this.replaced(this.selectionNodes, nodes);
  }

  private drawCrop(): void {
    this.cropNodes = this.replaced(
      this.cropNodes,
      this.shownCrop ? this.cropChrome(this.shownCrop) : [],
    );
  }

  private replaced(current: Konva.Shape[], next: Konva.Shape[]): Konva.Shape[] {
    for (const node of current) node.destroy();
    if (next.length > 0) this.layer.add(...next);
    return next;
  }

  private outline(shape: Shape): Konva.Shape[] {
    if (shape.kind === 'line' || shape.kind === 'arrow') return [];
    return [new Konva.Rect({ ...shapeFrame(shape, this.measure), ...this.stroke() })];
  }

  private handles(points: readonly Pt[]): Konva.Shape[] {
    const size = SELECTION_CHROME.handleCssPx * this.scale;
    return points.map(
      (at) =>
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

  private cropChrome({ crop, area }: ShownCrop): Konva.Shape[] {
    const bright = intersect(crop, area);
    return [
      new Konva.Path({
        data: boxPath(area) + (bright ? boxPath(bright) : ''),
        fill: CROP_DIM_COLOR,
        fillRule: 'evenodd',
        listening: false,
        perfectDrawEnabled: false,
      }),
      new Konva.Rect({ ...crop, ...this.stroke() }),
      ...this.handles(HANDLES.map((handle) => handlePoint(crop, handle))),
    ];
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
