import { describe, expect, it } from 'vitest';
import { toImage, toScreen } from '../../../src/annotation';
import { wheelPan, wheelZoomFactor } from '../../../src/annotation-ui/wheel';
import { EditorViewport, MIN_ZOOM } from '../../../src/windows/editor/editor-viewport';

const image = { width: 1600, height: 800 };
const view = { width: 800, height: 600 };
const centre = { x: 400, y: 300 };
const at = (x: number, y: number) => ({ x, y });

describe('editor viewport', () => {
  it('fits the image until the user zooms, also when the window changes its size', () => {
    const viewport = new EditorViewport(image, view);
    expect(viewport.current).toEqual({ zoom: 0.5, x: 0, y: 100 });
    viewport.resize({ width: 400, height: 600 });
    expect(viewport.current).toEqual({ zoom: 0.25, x: 0, y: 200 });
    viewport.actualSize();
    viewport.resize(view);
    expect(viewport.current.zoom).toBe(1);
    viewport.fit();
    viewport.resize({ width: 1600, height: 900 });
    expect(viewport.current).toEqual({ zoom: 1, x: 0, y: 50 });
  });

  it('keeps the image in view when the window gets smaller', () => {
    const viewport = new EditorViewport(image, view);
    viewport.actualSize();
    viewport.panBy(760, 0);
    viewport.resize({ width: 200, height: 600 });
    expect(viewport.current.x).toBeLessThanOrEqual(200 - 32);
  });

  it('steps through the zoom levels around the middle of the view', () => {
    const viewport = new EditorViewport(image, view);
    const middle = toImage(viewport.current, centre);
    viewport.step(1);
    expect(viewport.current.zoom).toBe(1);
    expect(toScreen(viewport.current, middle)).toEqual(centre);
    viewport.step(-1);
    viewport.step(-1);
    expect(viewport.current.zoom).toBe(0.25);
    for (let i = 0; i < 20; i += 1) viewport.step(1);
    expect(viewport.current.zoom).toBe(8);
  });

  it('keeps the image point under the pointer while zooming', () => {
    const viewport = new EditorViewport(image, view);
    const pointer = at(250, 310);
    const under = toImage(viewport.current, pointer);
    viewport.zoomBy(1.7, pointer);
    expect(viewport.current.zoom).toBeCloseTo(0.85, 10);
    const now = toScreen(viewport.current, under);
    expect(Math.hypot(now.x - pointer.x, now.y - pointer.y)).toBeLessThan(1);
  });

  it('never goes below 1/64, where a mosaic patch could let its surroundings through', () => {
    const huge = { width: 16_384, height: 16_384 };
    const small = { width: 100, height: 100 };
    const viewport = new EditorViewport(huge, small);
    expect(viewport.current.zoom).toBe(MIN_ZOOM);
    expect(viewport.current.x).toBe((100 - 16_384 * MIN_ZOOM) / 2);
    viewport.zoomBy(0.001, at(50, 50));
    expect(viewport.current.zoom).toBe(MIN_ZOOM);
    viewport.step(-1);
    expect(viewport.current.zoom).toBe(MIN_ZOOM);
  });

  it('shows a new image size as a whole', () => {
    const viewport = new EditorViewport(image, view);
    viewport.zoomBy(8, centre);
    viewport.showImage({ width: 400, height: 1200 });
    expect(viewport.current).toEqual({ zoom: 0.5, x: 300, y: 0 });
  });

  it('pans without changing the zoom', () => {
    const viewport = new EditorViewport(image, view);
    viewport.actualSize();
    const { x, y } = viewport.current;
    viewport.panBy(-30, 12);
    expect(viewport.current).toEqual({ zoom: 1, x: x - 30, y: y + 12 });
  });
});

describe('wheel input', () => {
  it('pans by the scrolled distance and counts a line as 16 px', () => {
    expect(wheelPan({ deltaX: 3, deltaY: -8, deltaMode: 0 })).toEqual({ x: -3, y: 8 });
    expect(wheelPan({ deltaX: 0, deltaY: 2, deltaMode: 1 })).toEqual({ x: 0, y: -32 });
  });

  it('zooms in and out by the same factor and limits one notch of a wheel', () => {
    const wheel = (deltaY: number) => wheelZoomFactor({ deltaX: 0, deltaY, deltaMode: 0 });
    expect(wheel(-4)).toBeGreaterThan(1);
    expect(wheel(-4) * wheel(4)).toBeCloseTo(1, 10);
    expect(wheel(-120)).toBe(wheel(-1000));
    expect(wheel(-120)).toBeLessThan(1.5);
  });
});
