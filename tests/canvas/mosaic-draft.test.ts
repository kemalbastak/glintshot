import Konva from 'konva';
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from 'vitest';
import { AssetStore, KonvaRenderer, MAX_SHAPES, composeBase, emptyDoc } from '../../src/annotation';
import type {
  AnnotationDoc,
  Box,
  FramePixels,
  MosaicMode,
  Shape,
  ShapeDraft,
  Viewport,
} from '../../src/annotation';
import { copyRows } from '../../src/annotation/mosaic';
import {
  MosaicDraft,
  draftCover,
  type ComposeBand,
  type DraftPicture,
} from '../../src/annotation/renderer/mosaic-draft';
import { frameBitmap, frameCanvas, noiseFrame, pixel, stageFactory } from '../setup/canvas';
import { editing, editorExport, wholeOf } from '../setup/export';
import { randomIn } from '../setup/pixels';
import { shuffledInCells } from '../setup/redaction';
import {
  differing,
  drawInSoftware,
  drawnSources,
  screenDifference,
  sourceDifference,
  type Comparison,
} from '../setup/screen';
import { boxOf, docOf, draft, noMods } from '../setup/shapes';

const VIEW = { width: 300, height: 200 };
const BLOCK = 24;
const box = boxOf(61, 43, 96, 72);
const neutral = [128, 128, 128, 255];
const SMOOTHED: MosaicMode[] = ['pixelate', 'blur'];
const RATIOS = [1, 1.25, 2];
const ZOOMS = [1 / 64, 0.1, 0.25, 0.33, 0.5, 0.67, 1, 1.1, 1.5, 4, 8];

function painted(source: FramePixels, at: Box, color: (x: number, y: number) => number) {
  const data = new Uint8ClampedArray(source.data);
  for (let y = at.y; y < at.y + at.height; y += 1) {
    for (let x = at.x; x < at.x + at.width; x += 1) {
      const value = color(x, y);
      data.set([value, value, value, 255], (y * source.width + x) * 4);
    }
  }
  return { ...source, data };
}

const checkerboard = (source: FramePixels, at: Box): FramePixels =>
  painted(source, at, (x, y) => ((x + y) % 2) * 200);

const frame = checkerboard(noiseFrame(VIEW.width, VIEW.height, 29), box);
const otherPixels = painted(frame, box, (x) => (x % 3 === 0 ? 255 : 20));
const sameMeans = shuffledInCells(frame, box, BLOCK, randomIn(5));

let store: AssetStore;

beforeEach(() => {
  store = new AssetStore();
});

afterEach(() => {
  store.dispose();
  vi.unstubAllGlobals();
});

class StuckDraft extends MosaicDraft {
  private at: Box = box;

  override want(next: Box): void {
    this.at = next;
  }

  override step(): DraftPicture {
    return { box: this.at, patch: null, done: false };
  }
}

class FirstBoxDraft extends MosaicDraft {
  private first = true;

  override want(next: Box, block?: number): void {
    if (this.first) super.want(next, block);
    this.first = false;
  }
}

type MakeDraft = (compose: ComposeBand) => MosaicDraft;

const stuck: MakeDraft = (compose) => new StuckDraft(compose);
const bandPerDraw: MakeDraft = (compose) => new MosaicDraft(compose, 0);

const mosaicOf = (at: Box, mode?: MosaicMode) => ({ ...draft.mosaic(at, mode), block: BLOCK });

function screenOf(
  pixels: FramePixels,
  {
    ratio = 1,
    makeDraft,
    assets = store,
  }: { ratio?: number; makeDraft?: MakeDraft; assets?: AssetStore } = {},
) {
  const layer = new Konva.Layer({ listening: false });
  layer.getCanvas().setPixelRatio(ratio);
  stageFactory(VIEW.width, VIEW.height).add(layer);
  const renderer = new KonvaRenderer(layer, {
    scale: 1,
    assets,
    ...(makeDraft && { draft: makeDraft }),
  });
  renderer.setFrame(frameCanvas(pixels), pixels);
  const context = (): CanvasRenderingContext2D => {
    const ctx = layer.getCanvas()._canvas.getContext('2d');
    if (!ctx) throw new Error('2d canvas context unavailable');
    return ctx;
  };
  const shown = (): ImageData => {
    layer.draw();
    const { width, height } = layer.getCanvas()._canvas;
    return context().getImageData(0, 0, width, height);
  };
  return { layer, renderer, context, shown };
}

type Screen = ReturnType<typeof screenOf>;

const viewsAt = (zoom: number): Viewport[] => [
  { zoom, x: 20.3 - box.x * zoom, y: 15.7 - box.y * zoom },
  { zoom, x: 280.3 - (box.x + box.width) * zoom, y: 180.7 - (box.y + box.height) * zoom },
];
const VIEWS = ZOOMS.flatMap(viewsAt);

function compare(screens: readonly Screen[], views = VIEWS, at = box): Comparison[] {
  const [first, other, again] = screens as [Screen, Screen, Screen];
  const where = { layer: first.layer, mosaic: at, image: wholeOf(frame) };
  return views.map((view) => {
    for (const { renderer } of screens) renderer.setViewport(view);
    const reference = first.shown();
    return {
      at: `zoom ${view.zoom} at ${view.x},${view.y}`,
      sameFrame: screenDifference(reference, again.shown(), where),
      hiddenPixels: screenDifference(reference, other.shown(), where),
    };
  });
}

function drafting(
  frames: readonly FramePixels[],
  mosaic: ShapeDraft,
  opts: { ratio?: number; makeDraft?: MakeDraft } = {},
  doc: AnnotationDoc = emptyDoc,
): Screen[] {
  return frames.map((pixels) => {
    const screen = screenOf(pixels, opts);
    screen.renderer.render(doc, null);
    screen.renderer.render(doc, mosaic);
    return screen;
  });
}

function coverOn({ layer }: Screen, at: Box): Box {
  return draftCover(at, layer.scaleX(), layer.position(), layer.getCanvas().getPixelRatio());
}

function outside(a: ImageData, b: ArrayLike<number>, cover: Box): number {
  let count = 0;
  for (let i = 0; i < a.data.length; i += 1) {
    const [x, y] = [(i >> 2) % a.width, Math.floor(i / 4 / a.width)];
    const covered =
      x >= cover.x && y >= cover.y && x < cover.x + cover.width && y < cover.y + cover.height;
    if (!covered && a.data[i] !== b[i]) count += 1;
  }
  return count;
}

function middle(screen: Screen, at = box): number[] {
  const { x, y, width, height } = coverOn(screen, at);
  return pixel(screen.shown(), Math.floor(x + width / 2), Math.floor(y + height / 2));
}

const NOWHERE = boxOf(0, 0, 0, 0);

const afterFrames = (count: number): Promise<void> =>
  new Promise((resolve) => {
    const wait = (left: number): void => {
      if (left === 0) resolve();
      else requestAnimationFrame(() => wait(left - 1));
    };
    wait(count);
  });

describe('a new mosaic while it is drawn', () => {
  it.each(RATIOS)('hides any pixels under an unfinished one at every zoom, ratio %d', (ratio) => {
    drawInSoftware();
    const screens = drafting([frame, otherPixels, frame], mosaicOf(box, 'blur'), {
      ratio,
      makeDraft: stuck,
    });
    expect(differing(compare(screens))).toEqual([]);
    const [first, other] = screens as [Screen, Screen];
    expect(sourceDifference(drawnSources(first.layer), drawnSources(other.layer))).toBe('');
    first.renderer.setViewport(null);
    expect(middle(first)).toEqual(neutral);
  });

  it.each(SMOOTHED.flatMap((mode) => RATIOS.map((ratio) => [mode, ratio] as const)))(
    'shows the same %s for pixels with the same means at every zoom, ratio %d',
    (mode, ratio) => {
      drawInSoftware();
      const screens = drafting([frame, sameMeans, frame], mosaicOf(box, mode), { ratio });
      expect(differing(compare(screens))).toEqual([]);
      const [first, other] = screens as [Screen, Screen];
      const sources = drawnSources(first.layer);
      expect(sources).toHaveLength(2);
      expect(sourceDifference(sources, drawnSources(other.layer))).toBe('');
    },
  );

  it('is caught by this check when its pixels are the ones of the frame', () => {
    drawInSoftware();
    const screens = [frame, sameMeans, frame].map((pixels) => {
      const makeDraft: MakeDraft = () => new MosaicDraft((band) => copyRows(pixels, band));
      const screen = screenOf(pixels, { makeDraft });
      screen.renderer.render(emptyDoc, mosaicOf(box, 'blur'));
      return screen;
    });
    expect(differing(compare(screens, viewsAt(1)))).toHaveLength(2);
  });

  it('fills a Solid one with its colour and computes no bands', () => {
    drawInSoftware();
    let made = 0;
    const makeDraft: MakeDraft = (compose) => {
      made += 1;
      return new MosaicDraft(compose);
    };
    const screens = drafting([frame, otherPixels, frame], mosaicOf(box, 'solid'), { makeDraft });
    expect(differing(compare(screens))).toEqual([]);
    const [first] = screens as [Screen];
    first.renderer.setViewport(null);
    expect(middle(first)).toEqual([255, 90, 95, 255]);
    expect(made).toBe(0);
  });

  it('changes nothing outside its cover when the box grows and shrinks', () => {
    drawInSoftware();
    const small = boxOf(70, 50, 31, 29);
    const large = boxOf(40, 30, 180, 120);
    const other = painted(frame, small, (x) => (x % 5) * 50);
    for (const opts of [{}, { makeDraft: stuck }]) {
      const screens = drafting([frame, other], mosaicOf(small, 'blur'), opts);
      const [first, second] = screens as [Screen, Screen];
      for (const at of [large, small, large]) {
        for (const { renderer } of screens) renderer.render(emptyDoc, mosaicOf(at, 'blur'));
        for (const zoom of [1, 0.33, 1.5]) {
          for (const { renderer } of screens) renderer.setViewport({ zoom, x: 0, y: 0 });
          const seen = first.shown();
          const cover = coverOn(first, at);
          expect(outside(seen, second.shown().data, cover)).toBe(0);
          if (zoom === 1) expect(outside(seen, frame.data, cover)).toBe(0);
        }
      }
    }
  });

  it('clips an older and larger picture to the box of now', () => {
    drawInSoftware();
    const large = boxOf(40, 30, 180, 120);
    const behind: MakeDraft = (compose) => new FirstBoxDraft(compose);
    const [screen] = drafting([frame], mosaicOf(large, 'blur'), { makeDraft: behind }) as [Screen];
    expect(middle(screen)).not.toEqual(neutral);
    screen.renderer.render(emptyDoc, mosaicOf(box, 'blur'));
    expect(middle(screen)).not.toEqual(neutral);
    const seen = screen.shown();
    expect(outside(seen, frame.data, coverOn(screen, box))).toBe(0);
  });

  it('finishes a large box without another pointer event and keeps it neutral until then', async () => {
    const tall = noiseFrame(60, 900, 4);
    const at = boxOf(5, 5, 50, 890);
    const screen = screenOf(tall, { makeDraft: bandPerDraw });
    screen.renderer.render(emptyDoc, { ...draft.mosaic(at, 'blur'), block: 20 });
    expect(pixel(screen.shown(), 30, 100)).toEqual(neutral);
    await afterFrames(8);
    const expected = composeBase(
      tall,
      docOf({ ...draft.mosaic(at, 'blur'), block: 20 }),
      undefined,
      wholeOf(tall),
    );
    const seen = screen.context().getImageData(0, 0, VIEW.width, VIEW.height);
    expect(pixel(seen, 30, 100)).toEqual(pixel({ data: expected, width: 60 }, 30, 100));
  });

  it('drops its picture and starts again when the document changes under it', () => {
    drawInSoftware();
    const below = docOf(mosaicOf(boxOf(80, 60, 120, 90), 'pixelate'));
    const mosaic = mosaicOf(box, 'blur');
    let blocked = false;
    const makeDraft: MakeDraft = (compose) =>
      blocked ? new StuckDraft(compose) : new MosaicDraft(compose);
    const [screen, plain] = drafting([frame, frame], mosaic, { makeDraft }, below) as [
      Screen,
      Screen,
    ];
    expect(middle(screen)).not.toEqual(neutral);
    blocked = true;
    screen.renderer.render(emptyDoc, mosaic);
    const seen = screen.shown();
    expect(middle(screen)).toEqual(neutral);
    expect(outside(seen, frame.data, coverOn(screen, box))).toBe(0);
    plain.renderer.render(below, null);
    screen.renderer.render(below, null);
    expect(screen.shown().data).toEqual(plain.shown().data);
  });

  it('gives the whole picture back when the drag is undone', () => {
    drawInSoftware();
    const engine = editing(frame, store, 'blur');
    const screen = screenOf(frame);
    engine.subscribe((_snapshot, doc, preview) => screen.renderer.render(doc, preview));
    engine.setTool('mosaic');
    engine.pointerDown({ x: 61, y: 43 }, noMods);
    engine.pointerMove({ x: 157, y: 115 }, noMods);
    expect(outside(screen.shown(), frame.data, NOWHERE)).toBeGreaterThan(0);
    engine.undo();
    expect(outside(screen.shown(), frame.data, NOWHERE)).toBe(0);
  });

  it.each<MosaicMode>(['pixelate', 'blur', 'solid'])(
    'is committed once as %s and then shown as the export holds it',
    async (mode) => {
      drawInSoftware();
      const engine = editing(frame, store, mode);
      const screen = screenOf(frame);
      engine.subscribe((_snapshot, doc, preview) => screen.renderer.render(doc, preview));
      engine.setTool('mosaic');
      engine.pointerDown({ x: 10, y: 10 }, noMods);
      engine.pointerUp({ x: 10, y: 10 }, noMods);
      expect(engine.snapshot.canUndo).toBe(false);
      engine.pointerDown({ x: 61, y: 43 }, noMods);
      for (const to of [200, 120, 157]) engine.pointerMove({ x: to, y: 115 }, noMods);
      const during = screen.shown();
      engine.pointerUp({ x: 157, y: 115 }, noMods);
      const out = await editorExport(frame, engine.doc, store);
      expect(outside(screen.shown(), out.data, NOWHERE)).toBe(0);
      const inside = boxOf(62, 44, 94, 70);
      const shown = copyRows({ ...wholeOf(frame), data: during.data }, inside);
      const exported = { ...wholeOf(frame), data: new Uint8ClampedArray(out.data) };
      expect(shown).toEqual(copyRows(exported, inside));
      engine.undo();
      expect(engine.doc.shapes).toEqual([]);
      expect(engine.snapshot.canUndo).toBe(false);
    },
  );

  it('hides an image above the last mosaic too', async () => {
    drawInSoftware();
    const picture = checkerboard(noiseFrame(200, 150, 7), wholeOf({ width: 200, height: 150 }));
    const at = { x: 30, y: 20, width: 200, height: 150 };
    const under = { ...box, x: box.x - at.x, y: box.y - at.y };
    const screens: Screen[] = [];
    for (const pixels of [picture, painted(picture, under, (x) => (x % 7) * 30), picture]) {
      const assets = new AssetStore();
      onTestFinished(() => assets.dispose());
      const { id } = assets.add(await frameBitmap(pixels));
      const doc = docOf(mosaicOf(boxOf(0, 0, 50, 50)), { kind: 'image', box: at, asset: id });
      const screen = screenOf(frame, { makeDraft: stuck, assets });
      screen.renderer.render(doc, null);
      screen.renderer.render(doc, mosaicOf(box, 'blur'));
      screens.push(screen);
    }
    expect(differing(compare(screens))).toEqual([]);
    const [first, other] = screens as [Screen, Screen];
    expect(sourceDifference(drawnSources(first.layer), drawnSources(other.layer))).toBe('');
  });

  it('is never shown with the pixels of the frame in a document that takes no more shapes', () => {
    drawInSoftware();
    const rect = draft.rect(boxOf(280, 180, 5, 5));
    const full: AnnotationDoc = {
      ...emptyDoc,
      nextId: MAX_SHAPES + 1,
      shapes: Array.from({ length: MAX_SHAPES }, (_, i) => ({ ...rect, id: i + 1 }) as Shape),
    };
    const [screen] = drafting([frame], mosaicOf(box, 'pixelate'), {}, full) as [Screen];
    const expected = composeBase(frame, docOf(mosaicOf(box, 'pixelate')), undefined, box);
    expect(middle(screen)).toEqual(
      pixel({ data: expected, width: box.width }, box.width / 2, box.height / 2),
    );
  });

  it('keeps the cover and does not try again when its picture cannot be computed', () => {
    const failure = new RangeError('image asset 4 is not in the store');
    const reported = vi.fn();
    vi.stubGlobal('reportError', reported);
    let tries = 0;
    const makeDraft: MakeDraft = () =>
      new MosaicDraft(() => {
        tries += 1;
        throw failure;
      });
    const screen = screenOf(frame, { makeDraft });
    screen.renderer.render(emptyDoc, mosaicOf(box, 'blur'));
    expect(middle(screen)).toEqual(neutral);
    screen.renderer.render(emptyDoc, mosaicOf({ ...box, width: 100 }, 'blur'));
    expect(middle(screen)).toEqual(neutral);
    expect(tries).toBe(1);
    expect(reported.mock.calls).toEqual([[failure]]);
  });

  it('is drawn without the wide filter of high smoothing', () => {
    const proto = CanvasRenderingContext2D.prototype;
    const [screen] = drafting([frame], mosaicOf(box, 'blur')) as [Screen];
    const original = Object.getOwnPropertyDescriptor(proto, 'drawImage');
    if (!original) throw new Error('drawImage is not on the context prototype');
    const seen: string[] = [];
    Object.defineProperty(proto, 'drawImage', {
      ...original,
      value(this: CanvasRenderingContext2D, ...args: unknown[]) {
        if (this === screen.context()) seen.push(this.imageSmoothingQuality);
        Reflect.apply(original.value as (...a: unknown[]) => void, this, args);
      },
    });
    try {
      screen.shown();
    } finally {
      Object.defineProperty(proto, 'drawImage', original);
    }
    expect(seen).toHaveLength(2);
    expect(seen).not.toContain('high');
  });
});
