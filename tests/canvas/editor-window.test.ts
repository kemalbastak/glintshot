import { clearMocks } from '@tauri-apps/api/mocks';
import Konva from 'konva';
import { page, userEvent } from 'vitest/browser';
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import '../../src/styles/base.css';
import { mosaicBlock, type Box, type FramePixels, type Pt } from '../../src/annotation';
import { copyRows } from '../../src/annotation/mosaic';
import { createAppI18n } from '../../src/i18n';
import type { ToolId } from '../../src/ipc/types';
import EditorApp from '../../src/windows/editor/EditorApp.vue';
import type { EditorSession } from '../../src/windows/editor/session';
import { accessibleName } from '../setup/a11y';
import { mountInBrowser } from '../setup/browser-mount';
import { frameCanvas, noiseFrame, samePixels } from '../setup/canvas';
import { CANVAS, IMAGE, makeEditor, openEditor, onImage, serveShot } from '../setup/editor';
import { beginEvent, makeSession } from '../setup/overlay';
import {
  differing,
  drawInSoftware,
  drawnSources,
  reportScreens,
  screenDifference,
  sourceDifference,
  type Comparison,
} from '../setup/screen';
import { boxOf } from '../setup/shapes';

const frame = noiseFrame(IMAGE.width, IMAGE.height, 17);
const block = mosaicBlock(6, 2);
const hidden = boxOf(0, 0, block * 2, block * 2);

type Drag = [tool: ToolId, from: Pt, to: Pt];

const drawing: Drag[] = [
  ['rect', { x: 30, y: 25 }, { x: 90, y: 70 }],
  ['mosaic', { x: 60, y: 40 }, { x: 110, y: 90 }],
  ['highlighter', { x: 25, y: 80 }, { x: 130, y: 84 }],
  ['step', { x: 120, y: 40 }, { x: 120, y: 40 }],
  ['arrow', { x: 40, y: 95 }, { x: 100, y: 30 }],
];

beforeAll(async () => {
  await page.viewport(1000, 700);
});

afterEach(() => {
  vi.unstubAllGlobals();
  clearMocks();
});

const frames = (count: number): Promise<void> =>
  new Promise((resolve) => {
    const next = (left: number): void => {
      if (left === 0) resolve();
      else requestAnimationFrame(() => next(left - 1));
    };
    next(count);
  });

function reversedCells(source: FramePixels, box: Box): FramePixels {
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

async function opened(pixels: FramePixels): Promise<EditorSession> {
  serveShot(pixels.data);
  const { session } = await openEditor();
  return session;
}

function content(session: EditorSession): ImageData {
  const canvas = session.root.querySelector('canvas');
  const image = canvas?.getContext('2d')?.getImageData(0, 0, canvas.width, canvas.height);
  if (!image) throw new Error('nothing is on the screen');
  return image;
}

function contentLayer(session: EditorSession): Konva.Layer {
  const stage = Konva.stages.find((made) => session.root.contains(made.container()));
  const layer = stage?.getLayers()[0];
  if (!layer) throw new Error('the session has no content layer');
  return layer;
}

function drawOn(session: EditorSession, [tool, from, to]: Drag, zoom = 1): void {
  const left = (CANVAS.width - IMAGE.width * zoom) / 2;
  const top = (CANVAS.height - IMAGE.height * zoom) / 2;
  const at = ({ x, y }: Pt) => ({ ...onImage(0, 0), x: left + x * zoom, y: top + y * zoom });
  session.selectTool(tool);
  session.pointerDown(at(from));
  session.pointerMove(at(to));
  session.pointerUp(at(to));
}

async function exported({ bridge, session }: Awaited<ReturnType<typeof openEditor>>) {
  await session.exportImage('copy');
  const [meta, data] = bridge.exportImage.mock.calls[0] ?? [];
  if (!meta || !data) throw new Error('nothing was exported');
  return { data, width: meta.width, height: meta.height };
}

async function overlayExport(): Promise<Uint8Array> {
  serveShot(frame.data);
  const { session, bridge } = makeSession();
  await session.begin(beginEvent());
  const at = ({ x, y }: Pt) => ({
    clientX: x / 2,
    clientY: y / 2,
    shiftKey: false,
    altKey: false,
    metaKey: false,
    ctrlKey: false,
  });
  const drag = (from: Pt, to: Pt): void => {
    session.pointerDown(at(from));
    session.pointerMove(at(to));
    session.pointerUp(at(to));
  };
  drag({ x: 0, y: 0 }, { x: IMAGE.width, y: IMAGE.height });
  for (const [tool, from, to] of drawing) {
    session.toggleTool(tool);
    drag(from, to);
  }
  expect(session.view.snapshot.shapeCount).toBe(drawing.length);
  await session.finish('copy');
  return bridge.finish.mock.calls[0]?.[1] ?? new Uint8Array();
}

describe('the editor export', () => {
  it('has the bytes of the overlay export for the same drawing, at 100 % and at 400 %', async () => {
    drawInSoftware();
    const expected = await overlayExport();
    serveShot(frame.data);
    const atFull = await openEditor();
    for (const step of drawing) drawOn(atFull.session, step);
    const zoomed = await openEditor();
    zoomed.session.zoomIn();
    zoomed.session.zoomIn();
    await frames(2);
    expect(zoomed.session.view.zoom).toBe(4);
    for (const step of drawing) drawOn(zoomed.session, step, 4);
    for (const made of [atFull, zoomed]) {
      expect(made.session.view.snapshot.shapeCount).toBe(drawing.length);
      const out = await exported(made);
      expect([out.width, out.height]).toEqual([IMAGE.width, IMAGE.height]);
      expect(out.data).toEqual(expected);
    }
  });

  it('holds no pixel of the image under a mosaic, also after a crop through it', async () => {
    serveShot(frame.data);
    const made = await openEditor();
    drawOn(made.session, ['mosaic', { x: 40, y: 30 }, { x: 100, y: 80 }]);
    drawOn(made.session, ['crop', { x: 60, y: 50 }, { x: 150, y: 110 }]);
    made.session.applyCrop();
    const out = await exported(made);
    expect([out.width, out.height]).toEqual([90, 60]);
    const region = boxOf(60, 50, 90, 60);
    const cut = { data: copyRows(frame, region), width: region.width };
    expect(samePixels(out, cut, boxOf(60, 50, 40, 30), region)).toEqual([]);
    expect(samePixels(out, cut, boxOf(101, 81, 48, 28), region)).toHaveLength(48 * 28);
  });
});

describe('the editor screen', () => {
  it('shows the image pixel by pixel when it fits at one image pixel per device pixel', async () => {
    const session = await opened(frame);
    session.resize({ width: IMAGE.width / 2, height: IMAGE.height / 2, pixelRatio: 2 });
    await frames(2);
    expect(content(session).data).toEqual(frame.data);
  });

  it('is never empty after a change of the window size', async () => {
    const session = await opened(frame);
    await frames(2);
    for (const pixelRatio of [1, 2]) {
      session.resize({ width: IMAGE.width, height: IMAGE.height, pixelRatio });
      const { data } = content(session);
      expect(data).toHaveLength(frame.data.length * pixelRatio ** 2);
      expect([data[3], data.at(-1)]).toEqual([255, 255]);
    }
  });

  async function compareSteps(
    check?: (first: EditorSession, other: EditorSession) => void,
  ): Promise<Comparison[]> {
    const first = await opened(frame);
    const other = await opened(reversedCells(frame, hidden));
    const again = await opened(frame);
    const each = (run: (session: EditorSession) => void): void =>
      [first, other, again].forEach(run);
    const compare = (at: string): Comparison => {
      const reference = content(first);
      const place = { layer: contentLayer(first), mosaic: hidden, image: boxOf(0, 0, 160, 120) };
      return {
        at,
        sameFrame: screenDifference(reference, content(again), place),
        hiddenPixels: screenDifference(reference, content(other), place),
      };
    };
    expect(compare('without a mosaic').hiddenPixels).not.toBe('');
    const steps: Array<[string, (session: EditorSession) => void]> = [
      [
        'mosaic',
        (session) =>
          drawOn(session, ['mosaic', { x: 0, y: 0 }, { x: hidden.width, y: hidden.height }]),
      ],
      ['zoom in', (session) => session.zoomIn()],
      ['pinch', (session) => session.pinch(1.37, { x: 91, y: 73 })],
      [
        'pan',
        (session) =>
          session.wheel({ x: 9, y: 9, deltaX: 3.3, deltaY: -7.7, deltaMode: 0, zooms: false }),
      ],
      ['resize', (session) => session.resize({ width: 213, height: 171, pixelRatio: 1.5 })],
      ['fit', (session) => session.zoomToFit()],
      ['another shape', (session) => drawOn(session, ['rect', { x: 5, y: 5 }, { x: 30, y: 30 }])],
      ['crop tool', (session) => session.selectTool('crop')],
      ['crop', (session) => session.applyCrop()],
      ['undo', (session) => session.undo()],
      ['redo', (session) => session.redo()],
    ];
    const seen: Comparison[] = [];
    for (const [name, step] of steps) {
      each(step);
      if (name === 'mosaic') await frames(1);
      else seen.push(compare(`${name}, at once`));
      await frames(1);
      seen.push(compare(`${name}, next frame`));
      await frames(1);
      seen.push(compare(`${name}, settled`));
      check?.(first, other);
    }
    expect(seen).toHaveLength(3 * steps.length - 1);
    return seen;
  }

  it('never differs for two images that differ only under a mosaic', async () => {
    drawInSoftware();
    const seen = await compareSteps((first, other) => {
      const sources = [first, other].map((session) => drawnSources(contentLayer(session)));
      expect(sourceDifference(sources[0] ?? [], sources[1] ?? [])).toBe('');
    });
    expect(differing(seen)).toEqual([]);
  });

  it('never differs for them on the canvas of the browser either', async () => {
    expect(reportScreens('editor', await compareSteps())).toEqual([]);
  });
});

describe('the editor window', () => {
  async function editor(width: number, height = 480) {
    serveShot(frame.data);
    const host = document.createElement('div');
    document.body.append(host);
    await page.viewport(width, height);
    const made = makeEditor();
    mountInBrowser(EditorApp, { session: made.session }, [createAppI18n('en')], host);
    await made.session.start();
    await frames(2);
    const find = (selector: string): HTMLElement => {
      const node = host.querySelector<HTMLElement>(selector);
      if (!node) throw new Error(`no ${selector}`);
      return node;
    };
    return { ...made, host, find };
  }

  const height = (node: Element): number => node.getBoundingClientRect().height;

  it('has 56 px bars, 40 px tools and the image centred between them', async () => {
    const { host, find, session } = await editor(1000, 700);
    expect([height(find('.toolbar')), height(find('.bottom-bar'))]).toEqual([56, 56]);
    const canvas = find('[role="region"]').getBoundingClientRect();
    expect([canvas.top, canvas.width, canvas.height]).toEqual([56, 1000, 588]);
    expect(session.view.zoom).toBe(1);
    const tools = [...host.querySelectorAll('.toolbar .icon-button--lg')];
    expect(tools).toHaveLength(12);
    for (const tool of tools) {
      const { width } = tool.getBoundingClientRect();
      expect([width, height(tool)], accessibleName(tool)).toEqual([40, 40]);
    }
    for (const control of host.querySelectorAll('button')) {
      const box = control.getBoundingClientRect();
      expect(Math.min(box.width, box.height), accessibleName(control)).toBeGreaterThanOrEqual(36);
    }
    const row = find('.toolbar__row');
    expect(row.scrollWidth).toBe(row.clientWidth);
    await page.viewport(900, 480);
    expect([row.clientWidth, row.scrollWidth]).toEqual([900, 900]);
  });

  it('scrolls its tools in the smallest window without hiding the colour panel', async () => {
    const { find } = await editor(760);
    const row = find('.toolbar__row');
    expect(row.scrollWidth).toBeGreaterThan(row.clientWidth);
    expect(document.documentElement.scrollWidth).toBe(760);
    find('[aria-label="Color and stroke"]').click();
    await frames(1);
    const panel = find('.panel').getBoundingClientRect();
    expect(panel.top).toBeGreaterThanOrEqual(56);
    const shown = document.elementFromPoint(panel.left + 8, panel.bottom - 8);
    expect(shown?.closest('.panel')).not.toBeNull();
  });

  it.each([1100, 1000, 760])(
    'shows the thickness in real size under its slider only while it is used, %i px wide',
    async (width) => {
      const { find } = await editor(width);
      const slider = find('.toolbar__row input[type="range"]');
      const sample = find('[data-test="stroke-sample"]');
      expect(getComputedStyle(sample).visibility).toBe('hidden');
      find('[aria-label="Color and stroke"]').focus();
      await userEvent.tab();
      expect(document.activeElement).toBe(slider);
      expect(getComputedStyle(sample).visibility).toBe('visible');
      const resting = find('.toolbar').getBoundingClientRect().toJSON();
      await userEvent.keyboard('{End}');
      const line = (sample.firstElementChild as Element).getBoundingClientRect();
      expect([line.width, line.height]).toEqual([64, 60]);
      expect(line.top).toBeGreaterThanOrEqual(56);
      const under = slider.getBoundingClientRect();
      expect(line.left).toBeLessThan(under.right);
      expect(line.right).toBeGreaterThan(under.left);
      expect(line.right).toBeLessThanOrEqual(width);
      expect(find('.toolbar').getBoundingClientRect().toJSON()).toEqual(resting);
    },
  );

  it('follows the size of the window', async () => {
    const { session, find } = await editor(1000, 700);
    await page.viewport(760, 480);
    await frames(3);
    const canvas = session.root.querySelector('canvas');
    expect(canvas?.getBoundingClientRect()).toMatchObject({ width: 760, height: 368 });
    expect(find('.bottom-bar').getBoundingClientRect().bottom).toBe(480);
  });

  it('draws under the pointer and moves the focus to the canvas', async () => {
    const { session, find } = await editor(1000, 700);
    session.selectTool('rect');
    const region = find('[role="region"]');
    const { left, top } = region.getBoundingClientRect();
    const fire = (type: string, x: number, y: number): void => {
      const at = { clientX: left + 420 + x, clientY: top + 234 + y };
      region.dispatchEvent(new PointerEvent(type, { ...at, button: 0, bubbles: true }));
    };
    region.setPointerCapture = vi.fn();
    fire('pointerdown', 10, 10);
    fire('pointermove', 90, 60);
    fire('pointerup', 90, 60);
    expect(session.view.snapshot.shapeCount).toBe(1);
    expect(document.activeElement).toBe(region);
  });

  it('inserts an image from a paste event without a focused field', async () => {
    const { session, host } = await editor(1000, 700);
    const blob = await new Promise<Blob | null>((resolve) =>
      frameCanvas(noiseFrame(40, 30, 3)).toBlob(resolve, 'image/png'),
    );
    const clipboardData = new DataTransfer();
    clipboardData.items.add(new File([blob as Blob], 'image.png', { type: 'image/png' }));
    const paste = new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true });
    document.body.dispatchEvent(paste);
    await vi.waitFor(() => expect(session.view.snapshot.shapeCount).toBe(1));
    expect(paste.defaultPrevented).toBe(true);
    expect(session.view.snapshot.tool).toBe('select');
    expect(host.querySelector('[role="alert"]')).toBeNull();
  });
});
