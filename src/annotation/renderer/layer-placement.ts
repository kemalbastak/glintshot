import type Konva from 'konva';
import type { Viewport } from '../viewport';

interface Placement {
  x: number;
  y: number;
  scaleX: number;
  scaleY: number;
}

export class LayerPlacement {
  private readonly layer: Konva.Layer;
  private placedByHost: Placement | null = null;

  constructor(layer: Konva.Layer) {
    this.layer = layer;
  }

  apply(v: Viewport | null): void {
    if (v === null) {
      if (this.placedByHost) this.layer.setAttrs(this.placedByHost);
      this.placedByHost = null;
      return;
    }
    const { zoom, x, y } = v;
    if (![zoom, x, y].every(Number.isFinite) || zoom <= 0) {
      throw new RangeError(`viewport ${zoom} at ${x},${y}`);
    }
    this.placedByHost ??= {
      ...this.layer.position(),
      scaleX: this.layer.scaleX(),
      scaleY: this.layer.scaleY(),
    };
    this.layer.setAttrs({ x, y, scaleX: zoom, scaleY: zoom });
  }
}
