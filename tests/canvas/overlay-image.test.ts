import { clearMocks, mockConvertFileSrc } from '@tauri-apps/api/mocks';
import Konva from 'konva';
import { nextTick } from 'vue';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Box, FramePixels, MosaicMode } from '../../src/annotation';
import { copyRows } from '../../src/annotation/mosaic';
import { createAppI18n } from '../../src/i18n';
import type { FinishAction } from '../../src/ipc/types';
import OverlayApp from '../../src/windows/overlay/OverlayApp.vue';
import type { OverlaySession } from '../../src/windows/overlay/session';
import { mountInBrowser } from '../setup/browser-mount';
import { frameCanvas, noiseFrame, pixel, samePixels } from '../setup/canvas';
import { takeMosaicTool } from '../setup/engine';
import { beginEvent, makeSession } from '../setup/overlay';
import { MODES } from '../setup/redaction';

const frame = noiseFrame(160, 120, 5);
const picture = noiseFrame(40, 30, 9);
const selection: Box = { x: 20, y: 20, width: 100, height: 60 };
const pictureBox: Box = { x: 50, y: 35, width: 40, height: 30 };
const mosaicBox: Box = { x: 70, y: 40, width: 40, height: 30 };

type Exported = { data: Uint8Array; width: number };

let session: OverlaySession;
let bridge: ReturnType<typeof makeSession>['bridge'];

const at = (x: number, y: number) => ({
  clientX: x / 2,
  clientY: y / 2,
  shiftKey: false,
  altKey: false,
  metaKey: false,
  ctrlKey: false,
});

function drag(box: Box): void {
  session.pointerDown(at(box.x, box.y));
  session.pointerMove(at(box.x + box.width, box.y + box.height));
  session.pointerUp(at(box.x + box.width, box.y + box.height));
}

async function encodedPicture(): Promise<ArrayBuffer> {
  const blob = await new Promise<Blob | null>((resolve) =>
    frameCanvas(picture).toBlob(resolve, 'image/png'),
  );
  if (!blob) throw new Error('png encoding failed');
  return blob.arrayBuffer();
}

async function exported(action: FinishAction = 'copy'): Promise<Exported> {
  await session.finish(action);
  const [meta, data] = bridge.finish.mock.calls[0] ?? [];
  if (!meta || !data) throw new Error('nothing was exported');
  expect(meta.action).toBe(action);
  return { data, width: meta.width };
}

function contentOnScreen(): Exported {
  for (const layer of Konva.stages.at(-1)?.getLayers() ?? []) layer.draw();
  const canvas = session.root.querySelector('canvas');
  const image = canvas?.getContext('2d')?.getImageData(0, 0, canvas.width, canvas.height);
  if (!image) throw new Error('nothing is on the screen');
  return { data: new Uint8Array(image.data), width: image.width };
}

function pictureOnFrame(): FramePixels {
  const data = new Uint8ClampedArray(frame.data);
  for (let y = 0; y < picture.height; y += 1) {
    for (let x = 0; x < picture.width; x += 1) {
      const to = (pictureBox.y + y) * frame.width + pictureBox.x + x;
      data.set(pixel(picture, x, y), to * 4);
    }
  }
  return { ...frame, data };
}

beforeEach(async () => {
  mockConvertFileSrc('macos');
  vi.stubGlobal('fetch', () => Promise.resolve(new Response(new Uint8Array(frame.data))));
  ({ session, bridge } = makeSession());
  await session.begin(beginEvent());
  drag(selection);
  bridge.pickImage.mockResolvedValueOnce(await encodedPicture());
  await session.insertImage();
  expect(session.view.snapshot).toMatchObject({ shapeCount: 1, tool: 'select' });
});

afterEach(() => {
  session.end();
  vi.unstubAllGlobals();
  clearMocks();
});

describe('an image in the overlay', () => {
  it('is exported pixel by pixel over the captured frame', async () => {
    const expected = new Uint8Array(copyRows(pictureOnFrame(), selection));
    expect((await exported()).data).toEqual(expected);
  });

  it('is shown while the handles stay out of the content', () => {
    expect(session.root.querySelectorAll('canvas')).toHaveLength(2);
    expect(contentOnScreen().data).toEqual(new Uint8Array(pictureOnFrame().data));
  });

  const exports: [MosaicMode, FinishAction][] = MODES.flatMap((mode) => [
    [mode, 'copy'],
    [mode, 'pin'],
  ]);
  it.each(exports)(
    'keeps no pixel under a %s mosaic, on screen and in a %s',
    async (mode, action) => {
      takeMosaicTool(mode, () => session.toggleTool('mosaic'));
      drag(mosaicBox);
      expect(session.view.snapshot.shapeCount).toBe(2);
      const screen = contentOnScreen();
      const image = await exported(action);
      for (const hidden of [pictureOnFrame(), frame]) {
        expect(samePixels(screen, hidden, mosaicBox)).toEqual([]);
        const cut = { data: copyRows(hidden, selection), width: selection.width };
        expect(samePixels(image, cut, mosaicBox, selection)).toEqual([]);
      }
    },
  );

  describe('in the loupe', () => {
    const corner = { x: selection.x + selection.width, y: selection.y + selection.height };
    const inMosaic = { x: 100, y: 60 };
    const sample: Box = { x: inMosaic.x - 7, y: inMosaic.y - 7, width: 15, height: 15 };

    async function magnified(host: HTMLElement): Promise<Exported> {
      await nextTick();
      const canvas = host.querySelector<HTMLCanvasElement>('.loupe__canvas');
      const image = canvas?.getContext('2d')?.getImageData(0, 0, canvas.width, canvas.height);
      if (!image) throw new Error('the loupe is closed');
      const data = new Uint8Array(sample.width * sample.height * 4);
      for (let i = 0; i < sample.width * sample.height; i += 1) {
        const x = (i % sample.width) * 8 + 4;
        const y = Math.floor(i / sample.width) * 8 + 4;
        data.set(pixel(image, x, y), i * 4);
      }
      return { data, width: sample.width };
    }

    const gestures: [string, () => void][] = [
      ['a handle is dragged', () => session.pointerDown(at(corner.x, corner.y))],
      [
        'a new selection is drawn',
        () => {
          session.selectionClaimed({ captureId: 4, monitorId: 2 });
          session.pointerDown(at(5, 5));
        },
      ],
    ];
    const cases = MODES.flatMap((mode) =>
      gestures.map(([name, start]): [MosaicMode, string, () => void] => [mode, name, start]),
    );
    it.each(cases)('keeps no pixel under a %s mosaic while %s', async (mode, _name, start) => {
      const host = mountInBrowser(OverlayApp, { session }, [createAppI18n('en')]);
      takeMosaicTool(mode, () => session.toggleTool('mosaic'));
      drag(mosaicBox);
      start();
      session.pointerMove(at(inMosaic.x, inMosaic.y));
      const seen = await magnified(host);
      const cut = { data: copyRows(frame, sample), width: sample.width };
      expect(samePixels(seen, cut, sample, sample)).toEqual([]);
      const screen = new Uint8ClampedArray(contentOnScreen().data);
      expect(seen.data).toEqual(new Uint8Array(copyRows({ ...frame, data: screen }, sample)));
    });

    it('shows the original again once the mosaic is undone', async () => {
      const host = mountInBrowser(OverlayApp, { session }, [createAppI18n('en')]);
      session.toggleTool('mosaic');
      drag(mosaicBox);
      session.undo();
      session.pointerDown(at(corner.x, corner.y));
      session.pointerMove(at(inMosaic.x, inMosaic.y));
      const seen = await magnified(host);
      expect(seen.data).toEqual(new Uint8Array(copyRows(frame, sample)));
    });
  });
});
