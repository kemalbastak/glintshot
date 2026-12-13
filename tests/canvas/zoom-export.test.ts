import Konva from 'konva';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { AssetStore, KonvaRenderer } from '../../src/annotation';
import type {
  AnnotationDoc,
  AnnotationEngine,
  Box,
  FramePixels,
  MosaicMode,
  Viewport,
} from '../../src/annotation';
import { composeBase } from '../../src/annotation/base-layer';
import {
  frameBitmap,
  frameCanvas,
  noiseFrame,
  pixel,
  samePixels,
  stageFactory,
} from '../setup/canvas';
import { drag, editing, editorExport, place, wholeOf } from '../setup/export';
import {
  differing,
  drawInSoftware,
  drawnSources,
  reportScreens,
  screenDifference,
  sourceDifference,
  type Comparison,
} from '../setup/screen';
import { MODES } from '../setup/redaction';
import { boxOf, noMods } from '../setup/shapes';

const frame = noiseFrame(300, 200, 29);
const picture = noiseFrame(120, 90, 31);

let store: AssetStore;

beforeEach(() => {
  store = new AssetStore();
});

afterEach(() => {
  store.dispose();
});

async function redacted(mode: MosaicMode): Promise<AnnotationEngine> {
  const engine = editing(frame, store, mode);
  engine.insertImage(store.add(await frameBitmap(picture)), wholeOf(frame));
  expect(engine.doc.shapes[0]).toMatchObject({ box: boxOf(90, 55, 120, 90) });
  place(engine, 'mosaic', { x: 131, y: 77 }, { x: 204, y: 138 });
  place(engine, 'rect', { x: 20, y: 20 }, { x: 80, y: 60 });
  return engine;
}

function screenOf(pixels: FramePixels, pixelRatio = 1) {
  const layer = new Konva.Layer({ listening: false });
  layer.getCanvas().setPixelRatio(pixelRatio);
  stageFactory(300, 200).add(layer);
  const renderer = new KonvaRenderer(layer, { scale: 2, assets: store });
  renderer.setFrame(frameCanvas(pixels), pixels);
  const shown = (): ImageData => {
    layer.draw();
    const ctx = layer.getCanvas()._canvas.getContext('2d');
    if (!ctx) throw new Error('2d canvas context unavailable');
    return ctx.getImageData(0, 0, 300 * pixelRatio, 200 * pixelRatio);
  };
  return { layer, renderer, shown };
}

type Screen = ReturnType<typeof screenOf>;

function onScreen(view: Viewport, box: Box): Box {
  const left = Math.max(0, Math.ceil(box.x * view.zoom + view.x));
  const top = Math.max(0, Math.ceil(box.y * view.zoom + view.y));
  const right = Math.min(300, Math.floor((box.x + box.width) * view.zoom + view.x));
  const bottom = Math.min(200, Math.floor((box.y + box.height) * view.zoom + view.y));
  return boxOf(left, top, right - left, bottom - top);
}

function worstDelta(a: ImageData, b: ImageData, box: Box): number {
  let delta = 0;
  for (let y = box.y; y < box.y + box.height; y += 1) {
    for (let x = box.x; x < box.x + box.width; x += 1) {
      const [p, q] = [pixel(a, x, y), pixel(b, x, y)];
      p.forEach((value, i) => (delta = Math.max(delta, Math.abs(value - (q[i] as number)))));
    }
  }
  return delta;
}

function maxDelta(a: ArrayLike<number>, b: ArrayLike<number>): number {
  let delta = a.length === b.length ? 0 : 255;
  for (let i = 0; i < a.length; i += 1) {
    delta = Math.max(delta, Math.abs((a[i] as number) - (b[i] as number)));
  }
  return delta;
}

function reversedCells(source: FramePixels, box: Box, block: number): FramePixels {
  const data = new Uint8ClampedArray(source.data);
  const last = block * block - 1;
  const at = (x: number, y: number, n: number): number =>
    ((y + Math.floor(n / block)) * source.width + x + (n % block)) * 4;
  for (let y = box.y; y < box.y + box.height; y += block) {
    for (let x = box.x; x < box.x + box.width; x += block) {
      for (let n = 0; n <= last; n += 1) {
        const from = at(x, y, last - n);
        data.set(source.data.subarray(from, from + 4), at(x, y, n));
      }
    }
  }
  return { ...source, data };
}

const views: Viewport[] = [
  { zoom: 0.5, x: 0, y: 0 },
  { zoom: 0.5, x: 3.3, y: 1.7 },
  { zoom: 0.37, x: 11.4, y: 6.2 },
  { zoom: 0.1, x: 20, y: 20 },
  { zoom: 2, x: -150.5, y: -99.25 },
  { zoom: 8, x: -1100, y: -700 },
];

describe.each(MODES)('zoom with a %s mosaic', (mode) => {
  it('exports the same pixels at every zoom as at 100 %', async () => {
    const engine = await redacted(mode);
    const { renderer, shown } = screenOf(frame);
    engine.subscribe((_snapshot, doc, preview) => renderer.render(doc, preview));
    renderer.render(engine.doc, null);
    const atFull = await editorExport(frame, engine.doc, store);
    for (const view of views) {
      renderer.setViewport(view);
      shown();
      const out = await editorExport(frame, engine.doc, store);
      expect(out.data, `zoom ${view.zoom}`).toEqual(atFull.data);
    }
    engine.pointerDown({ x: 100, y: 60 }, noMods);
    engine.pointerMove({ x: 120, y: 90 }, noMods);
    shown();
    expect((await editorExport(frame, engine.doc, store)).data).toEqual(atFull.data);
  });

  it('shows at 100 % what the export holds', async () => {
    drawInSoftware();
    const engine = await redacted(mode);
    const { renderer, shown } = screenOf(frame);
    renderer.render(engine.doc, null);
    const out = await editorExport(frame, engine.doc, store);
    expect(maxDelta(shown().data, out.data)).toBe(0);
    place(engine, 'rect', { x: 200, y: 100 }, { x: 290, y: 190 });
    engine.crop(boxOf(100, 60, 150, 100));
    expect(engine.doc.shapes).toHaveLength(3);
    renderer.render(engine.doc, null);
    const cropped = await editorExport(frame, engine.doc, store);
    const visible = new Uint8Array(150 * 100 * 4);
    const screen = shown();
    for (let y = 0; y < 100; y += 1) {
      visible.set(screen.data.subarray(y * 300 * 4, (y * 300 + 150) * 4), y * 150 * 4);
    }
    expect(maxDelta(visible, cropped.data)).toBe(0);
    expect(pixel(screen, 120, 40)).toEqual([255, 90, 95, 255]);
    expect([pixel(screen, 190, 80), pixel(screen, 120, 130)]).toEqual([
      [0, 0, 0, 0],
      [0, 0, 0, 0],
    ]);
    renderer.setViewport({ zoom: 0.5, x: 10, y: 20 });
    const zoomed = shown();
    expect(pixel(zoomed, 70, 40)).toEqual([255, 90, 95, 255]);
    expect([pixel(zoomed, 105, 60), pixel(zoomed, 70, 85)]).toEqual([
      [0, 0, 0, 0],
      [0, 0, 0, 0],
    ]);
  });

  it('shows the whole frame again after a crop is undone', async () => {
    const engine = await redacted(mode);
    const { renderer, shown } = screenOf(frame);
    renderer.render(engine.doc, null);
    const before = shown();
    expect(pixel(before, 250, 180)).toEqual(pixel(frame, 250, 180));
    engine.crop(boxOf(100, 60, 150, 100));
    renderer.render(engine.doc, null);
    expect(pixel(shown(), 250, 180)).toEqual([0, 0, 0, 0]);
    engine.undo();
    renderer.render(engine.doc, null);
    expect(maxDelta(shown().data, before.data)).toBe(0);
  });

  describe('two frames that differ only under a mosaic at the frame edge and at the crop edge', () => {
    const hidden = boxOf(0, 0, 48, 48);
    const others = [frame, reversedCells(frame, hidden, 24), frame];
    const between: Viewport[] = [
      { zoom: 1, x: 0.5, y: 0.5 },
      { zoom: 1, x: 10.3, y: 20.7 },
      { zoom: 8, x: 4.5, y: 4.5 },
      { zoom: 8, x: 4.2, y: 4.9 },
      { zoom: 0.37, x: 11.4, y: 6.2 },
    ];

    function covering(): AnnotationEngine {
      const engine = editing(frame, undefined, mode);
      place(engine, 'mosaic', { x: 0, y: 0 }, { x: 48, y: 48 });
      expect(engine.doc.shapes[0]).toMatchObject({ box: hidden, block: 24 });
      return engine;
    }

    function compare(screens: readonly Screen[], area: Box, name: string): Comparison[] {
      const [first, other, again] = screens as [Screen, Screen, Screen];
      const at = {
        layer: first.layer,
        mosaic: { ...hidden, x: -area.x, y: -area.y },
        image: wholeOf(area),
      };
      return between.map((view) => {
        for (const { renderer } of screens) renderer.setViewport(view);
        const reference = first.shown();
        return {
          at: `${name}, zoom ${view.zoom} at ${view.x},${view.y}`,
          sameFrame: screenDifference(reference, again.shown(), at),
          hiddenPixels: screenDifference(reference, other.shown(), at),
        };
      });
    }

    function compareCrops(
      ratio: number,
      check?: (first: Screen, other: Screen) => void,
    ): Comparison[] {
      const engine = covering();
      const screens = others.map((pixels) => screenOf(pixels, ratio));
      const crops = [null, boxOf(24, 24, 150, 100), boxOf(0, 0, 11, 11)];
      return crops.flatMap((crop) => {
        if (crop) expect(engine.crop(crop)).toBe(true);
        for (const { renderer } of screens) renderer.render(engine.doc, null);
        const area = engine.doc.region ?? wholeOf(frame);
        const seen = compare(screens, area, crop ? `crop ${crop.width}x${crop.height}` : 'whole');
        check?.(screens[0] as Screen, screens[1] as Screen);
        return seen;
      });
    }

    it.each([1, 2])('show the same screen at pixel ratio %i', (ratio) => {
      drawInSoftware();
      const seen = compareCrops(ratio, (first, other) => {
        expect(sourceDifference(drawnSources(first.layer), drawnSources(other.layer))).toBe('');
      });
      expect(seen).toHaveLength(15);
      expect(differing(seen)).toEqual([]);
    });

    it.each([1, 2])('show it on the canvas of the browser too, at pixel ratio %i', (ratio) => {
      const seen = compareCrops(ratio);
      expect(reportScreens(`covered ${mode} frame at ratio ${ratio}`, seen)).toEqual([]);
    });

    it.each([1, 2])('are told apart from an unstable canvas at pixel ratio %i', (ratio) => {
      const { doc } = covering();
      const size = boxOf(0, 0, 112, 112);
      const patch = { ...size, data: composeBase(frame, doc, undefined, size) };
      const screens = others.map((pixels) => {
        const screen = screenOf(pixels, ratio);
        screen.renderer.render({ ...doc, shapes: [] }, null);
        screen.layer.add(new Konva.Image({ image: frameCanvas(patch), perfectDrawEnabled: false }));
        return screen;
      });
      const seen = compare(screens, wholeOf(frame), 'whole');
      reportScreens(`${mode} patch over an uncovered frame at ratio ${ratio}`, seen);
      expect(seen).toHaveLength(between.length);
    });
  });

  it('draws only pixels that the mosaics have already covered, after every change', async () => {
    const engine = await redacted(mode);
    place(engine, 'mosaic', { x: 210, y: 90 }, { x: 260, y: 150 });
    const { layer, renderer } = screenOf(frame);
    const steps: [string, () => unknown][] = [
      ['drawn', () => undefined],
      ['mosaic moved', () => drag(engine, { x: 235, y: 120 }, { x: 251, y: 111 })],
      ['undone', () => engine.undo()],
      ['redone', () => engine.redo()],
      ['mosaic deleted', () => engine.deleteSelected()],
      ['deletion undone', () => engine.undo()],
      ['image moved', () => drag(engine, { x: 95, y: 60 }, { x: 83, y: 49 })],
      ['cropped', () => engine.crop(boxOf(140, 80, 100, 60))],
      ['crop undone', () => engine.undo()],
    ];
    for (const [name, step] of steps) {
      const before = engine.doc;
      step();
      expect(engine.doc === before, name).toBe(name === 'drawn');
      renderer.render(engine.doc, null);
      const area = engine.doc.region ?? wholeOf(frame);
      const covered = new ImageData(
        composeBase(frame, engine.doc, store, area),
        area.width,
        area.height,
      );
      expect(sourceDifference(drawnSources(layer), [covered]), name).toBe('');
    }
  });

  it('lets no pixel under a mosaic through at its edges at any zoom', async () => {
    drawInSoftware();
    const engine = await redacted(mode);
    const base = (doc: AnnotationDoc): FramePixels => ({
      ...wholeOf(frame),
      data: composeBase(frame, doc, store, wholeOf(frame)),
    });
    const onlyBase = { ...engine.doc, shapes: engine.doc.shapes.slice(0, 2) };
    const live = screenOf(frame);
    live.renderer.render(onlyBase, null);
    const flat = screenOf(base(onlyBase));
    flat.renderer.render({ ...onlyBase, shapes: [] }, null);
    const around = boxOf(131 - 24, 77 - 24, 73 + 48, 61 + 48);
    for (const view of views) {
      live.renderer.setViewport(view);
      flat.renderer.setViewport(view);
      const seen = onScreen(view, around);
      expect(seen.width * seen.height, `zoom ${view.zoom}`).toBeGreaterThan(0);
      const delta = worstDelta(live.shown(), flat.shown(), seen);
      expect(delta, `zoom ${view.zoom}`).toBe(0);
    }
    const bare = screenOf(base({ ...onlyBase, shapes: onlyBase.shapes.slice(0, 1) }));
    bare.renderer.render({ ...onlyBase, shapes: [] }, null);
    live.renderer.setViewport(null);
    expect(samePixels(live.shown(), bare.shown(), boxOf(131, 77, 73, 61))).toEqual([]);
  });
});

describe('zoom', () => {
  it('keeps every whole screen pixel of the frame and draws nothing on a cut one', () => {
    const { renderer, shown } = screenOf(frame);
    const engine = editing(frame);
    renderer.render(engine.doc, null);
    const alphas = (y: number, ...xs: number[]): number[] =>
      xs.map((x) => pixel(shown(), x, y)[3] as number);
    renderer.setViewport({ zoom: 0.5, x: 10, y: 20 });
    expect(alphas(50, 9, 10, 159, 160)).toEqual([0, 255, 255, 0]);
    renderer.setViewport({ zoom: 0.5, x: 10.5, y: 20.5 });
    expect(alphas(50, 10, 11, 159, 160)).toEqual([0, 255, 255, 0]);
    renderer.setViewport({ zoom: 0.1, x: 0.3, y: 0.7 });
    expect(alphas(10, 0, 1, 29, 30)).toEqual([0, 255, 255, 0]);
    for (const x of [10.000001, 9.999999]) {
      renderer.setViewport({ zoom: 0.5, x, y: 20 });
      expect(alphas(50, 9, 10, 159, 160), `offset ${x}`).toEqual([0, 255, 255, 0]);
    }
  });

  it('draws nothing when the frame covers no whole screen pixel', () => {
    const { renderer, shown } = screenOf(frame);
    renderer.render(editing(frame).doc, null);
    const drawn = (): boolean => shown().data.some((value) => value !== 0);
    expect(drawn()).toBe(true);
    renderer.setViewport({ zoom: 0.001, x: 5.5, y: 5.5 });
    expect(drawn()).toBe(false);
  });
});
