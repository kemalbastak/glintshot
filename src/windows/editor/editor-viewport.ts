import {
  fitViewport,
  panBy,
  zoomAt,
  zoomStep,
  type Pt,
  type ViewSize,
  type Viewport,
} from '../../annotation';

export const MIN_ZOOM = 1 / 64;

function fitted(image: ViewSize, view: ViewSize): Viewport {
  const fit = fitViewport(image, view);
  if (fit.zoom >= MIN_ZOOM) return fit;
  return {
    zoom: MIN_ZOOM,
    x: (view.width - image.width * MIN_ZOOM) / 2,
    y: (view.height - image.height * MIN_ZOOM) / 2,
  };
}

export class EditorViewport {
  private image: ViewSize;
  private view: ViewSize;
  private viewport: Viewport;
  private fits = true;

  constructor(image: ViewSize, view: ViewSize) {
    this.image = image;
    this.view = view;
    this.viewport = fitted(image, view);
  }

  get current(): Viewport {
    return this.viewport;
  }

  resize(view: ViewSize): void {
    this.view = view;
    if (this.fits) this.fit();
    else this.panBy(0, 0);
  }

  showImage(image: ViewSize): void {
    this.image = image;
    this.fit();
  }

  fit(): void {
    this.fits = true;
    this.viewport = fitted(this.image, this.view);
  }

  actualSize(): void {
    this.zoomTo(1, this.centre);
  }

  step(dir: 1 | -1): void {
    this.zoomTo(zoomStep(this.viewport.zoom, dir), this.centre);
  }

  zoomBy(factor: number, anchor: Pt): void {
    this.zoomTo(this.viewport.zoom * factor, anchor);
  }

  panBy(dx: number, dy: number): void {
    this.viewport = panBy(this.viewport, dx, dy, this.image, this.view);
  }

  private get centre(): Pt {
    return { x: this.view.width / 2, y: this.view.height / 2 };
  }

  private zoomTo(zoom: number, anchor: Pt): void {
    this.fits = false;
    const next = Math.max(MIN_ZOOM, zoom);
    this.viewport = zoomAt(this.viewport, next, anchor, this.image, this.view);
  }
}
