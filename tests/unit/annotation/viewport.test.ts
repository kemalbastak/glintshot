import { describe, expect, it } from 'vitest';
import type { Pt } from '../../../src/annotation/types';
import {
  ZOOM_STEPS,
  fitViewport,
  panBy,
  toImage,
  toScreen,
  zoomAt,
  zoomStep,
  type ViewSize,
  type Viewport,
} from '../../../src/annotation/viewport';
import { drag, engineWith } from '../../setup/engine';

const image: ViewSize = { width: 4000, height: 3000 };
const view: ViewSize = { width: 1200, height: 800 };

const distance = (a: Pt, b: Pt): number => Math.hypot(a.x - b.x, a.y - b.y);

function visible(v: Viewport, size: ViewSize, shown: ViewSize): { x: number; y: number } {
  const span = (at: number, length: number, limit: number) =>
    Math.min(limit, at + length) - Math.max(0, at);
  return {
    x: span(v.x, size.width * v.zoom, shown.width),
    y: span(v.y, size.height * v.zoom, shown.height),
  };
}

describe('toScreen and toImage', () => {
  it('round-trip within a hundredth of a pixel at every zoom', () => {
    for (const zoom of [0.1, 1, 8]) {
      const v = { zoom, x: -123.4, y: 56.7 };
      for (const p of [
        { x: 0, y: 0 },
        { x: 3999.5, y: 0.25 },
        { x: 1234.56, y: 2999 },
      ]) {
        expect(distance(toImage(v, toScreen(v, p)), p)).toBeLessThan(0.01);
        expect(distance(toScreen(v, toImage(v, p)), p)).toBeLessThan(0.01);
      }
    }
  });

  it('screen is image times zoom plus the offset', () => {
    expect(toScreen({ zoom: 2, x: 10, y: -20 }, { x: 5, y: 30 })).toEqual({ x: 20, y: 40 });
    expect(toImage({ zoom: 2, x: 10, y: -20 }, { x: 20, y: 40 })).toEqual({ x: 5, y: 30 });
  });
});

describe('fitViewport', () => {
  it('shows the full image centred at the largest zoom up to one', () => {
    expect(fitViewport(image, { width: 2000, height: 3000 })).toEqual({ zoom: 0.5, x: 0, y: 750 });
    expect(fitViewport(image, { width: 4000, height: 750 })).toEqual({
      zoom: 0.25,
      x: 1500,
      y: 0,
    });
    expect(fitViewport(image, { width: 5000, height: 5000 })).toEqual({
      zoom: 1,
      x: 500,
      y: 1000,
    });
  });

  it('shows an image that is too large for the smallest step', () => {
    const { zoom } = fitViewport({ width: 16_000, height: 100 }, { width: 800, height: 600 });
    expect(zoom).toBe(0.05);
  });

  it('gives a usable zoom while the view has no size', () => {
    for (const size of [
      { width: 0, height: 0 },
      { width: 800, height: 0 },
    ]) {
      expect(fitViewport(image, size).zoom).toBe(1);
    }
  });
});

describe('zoomAt', () => {
  it('keeps the point under the cursor', () => {
    const anchor = { x: 700, y: 300 };
    let v = fitViewport(image, view);
    for (const zoom of [0.5, 1, 4, 8, 2, 0.3]) {
      const before = toImage(v, anchor);
      v = zoomAt(v, zoom, anchor, image, view);
      expect(v.zoom).toBe(zoom);
      expect(distance(toScreen(v, before), anchor)).toBeLessThan(1);
    }
  });

  it('stays between the smallest step and the largest, or at fit for a huge image', () => {
    const v = { zoom: 1, x: 0, y: 0 };
    const anchor = { x: 100, y: 100 };
    expect(zoomAt(v, 100, anchor, image, view).zoom).toBe(8);
    expect(zoomAt(v, 0.001, anchor, image, view).zoom).toBe(0.1);
    const huge = { width: 16_000, height: 16_000 };
    expect(zoomAt(v, 0.001, anchor, huge, view).zoom).toBe(0.05);
  });

  it('keeps a part of the image in view', () => {
    const v = { zoom: 1, x: -3900, y: -2900 };
    const zoomed = zoomAt(v, 8, { x: 1200, y: 800 }, image, view);
    expect(zoomed.zoom).toBe(8);
    expect(visible(zoomed, image, view)).toEqual({ x: 32, y: 32 });
  });
});

describe('zoomStep', () => {
  it('walks the steps and stops at both ends', () => {
    expect(ZOOM_STEPS).toEqual([0.1, 0.25, 0.5, 1, 2, 4, 8]);
    let zoom = 0.1;
    for (const step of ZOOM_STEPS.slice(1)) {
      zoom = zoomStep(zoom, 1);
      expect(zoom).toBe(step);
    }
    expect(zoomStep(8, 1)).toBe(8);
    expect(zoomStep(0.1, -1)).toBe(0.1);
  });

  it('goes to the next step from a zoom between two', () => {
    expect(zoomStep(0.37, 1)).toBe(0.5);
    expect(zoomStep(0.37, -1)).toBe(0.25);
    expect(zoomStep(0.999999, 1)).toBe(2);
    expect(zoomStep(1.000001, -1)).toBe(0.5);
  });

  it('never goes against its direction below the smallest step', () => {
    expect(zoomStep(0.05, -1)).toBe(0.05);
    expect(zoomStep(0.05, 1)).toBe(0.1);
  });
});

describe('panBy', () => {
  it('moves the image by the given distance', () => {
    const v = { zoom: 1, x: -100, y: -200 };
    expect(panBy(v, 30, -40, image, view)).toEqual({ zoom: 1, x: -70, y: -240 });
  });

  it('keeps at least 32 pixels of the image in view on every side', () => {
    const v = { zoom: 1, x: -100, y: -200 };
    expect(panBy(v, 9000, 9000, image, view)).toEqual({ zoom: 1, x: 1168, y: 768 });
    expect(panBy(v, -9000, -9000, image, view)).toEqual({ zoom: 1, x: -3968, y: -2968 });
  });

  it('keeps the whole of an image in view that is smaller than that', () => {
    const tiny = { width: 10, height: 20 };
    const v = { zoom: 1, x: 100, y: 100 };
    expect(panBy(v, 9000, -9000, tiny, view)).toEqual({ zoom: 1, x: 1190, y: 0 });
  });

  it('fills a view that is smaller than that', () => {
    const narrow = { width: 20, height: 10 };
    const v = { zoom: 1, x: -100, y: -200 };
    expect(panBy(v, 9000, -9000, image, narrow)).toEqual({ zoom: 1, x: 0, y: -2990 });
  });
});

describe('drawing through a viewport', () => {
  it('stores the same image coordinates at 400 % and at 100 %', () => {
    const [from, to] = [
      { x: 50, y: 60 },
      { x: 150, y: 130 },
    ];
    const drawnThrough = (v: Viewport) => {
      const engine = engineWith('rect');
      const pointer = (p: Pt) => {
        const { x, y } = toScreen(v, p);
        return toImage(v, { x: Math.round(x), y: Math.round(y) });
      };
      drag(engine, pointer(from), pointer(to));
      const [shape] = engine.doc.shapes;
      return shape?.kind === 'rect' ? Object.values(shape.box) : [];
    };
    const atFour = drawnThrough({ zoom: 4, x: -33.3, y: 12.6 });
    const atOne = drawnThrough({ zoom: 1, x: 0, y: 0 });
    expect(atOne).toEqual([50, 60, 100, 70]);
    for (const [i, value] of atFour.entries()) {
      expect(Math.abs(value - (atOne[i] as number))).toBeLessThanOrEqual(0.5);
    }
  });
});
