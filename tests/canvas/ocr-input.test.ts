import { clearMocks, mockConvertFileSrc } from '@tauri-apps/api/mocks';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { Box, Pt } from '../../src/annotation';
import { copyRows } from '../../src/annotation/mosaic';
import type { FinishAction } from '../../src/ipc/types';
import type { OverlaySession } from '../../src/windows/overlay/session';
import { frameCanvas, noiseFrame } from '../setup/canvas';
import { takeMosaicTool } from '../setup/engine';
import { beginEvent, makeSession } from '../setup/overlay';

const frame = noiseFrame(160, 120, 5);
const picture = noiseFrame(40, 30, 9);
const selection: Box = { x: 20, y: 20, width: 100, height: 60 };
const corner: Pt = { x: 120, y: 80 };

const at = ({ x, y }: Pt) => ({
  clientX: x / 2,
  clientY: y / 2,
  shiftKey: false,
  altKey: false,
  metaKey: false,
  ctrlKey: false,
});

function drag(session: OverlaySession, from: Pt, to: Pt): void {
  session.pointerDown(at(from));
  session.pointerMove(at(to));
  session.pointerUp(at(to));
}

function draw(session: OverlaySession, tool: 'rect' | 'mosaic' | 'highlighter'): void {
  session.toggleTool(tool);
  drag(session, { x: 70, y: 50 }, { x: 98, y: 58 });
}

type Edit = (session: OverlaySession) => void | Promise<void>;
const documents: [string, Edit][] = [
  ['no shapes', () => undefined],
  ['a rectangle', (session) => draw(session, 'rect')],
  ['a pixelate mosaic', (session) => draw(session, 'mosaic')],
  ...(['blur', 'solid'] as const).map((mode): [string, Edit] => [
    `a ${mode} mosaic`,
    (session) => {
      takeMosaicTool(mode, () => session.toggleTool('mosaic'));
      drag(session, { x: 70, y: 50 }, { x: 98, y: 58 });
    },
  ]),
  [
    'a mosaic over an image',
    async (session) => {
      await session.insertImage();
      draw(session, 'mosaic');
    },
  ],
  [
    'a selection cropped after drawing',
    (session) => {
      draw(session, 'rect');
      drag(session, corner, { x: 100, y: 60 });
    },
  ],
  ['a highlighter', (session) => draw(session, 'highlighter')],
  [
    'a text',
    (session) => {
      session.toggleTool('text');
      session.pointerDown(at({ x: 40, y: 40 }));
      const area = session.root.querySelector('textarea');
      if (!area) throw new Error('no text is open');
      area.value = 'Note';
    },
  ],
];

async function sent(edit: Edit, action: FinishAction) {
  const { session, bridge } = makeSession();
  const png = await new Promise<Blob | null>((resolve) => frameCanvas(picture).toBlob(resolve));
  if (!png) throw new Error('png encoding failed');
  bridge.pickImage.mockResolvedValueOnce(await png.arrayBuffer());
  await session.begin(beginEvent());
  drag(session, selection, corner);
  await edit(session);
  await session.finish(action);
  const [meta, data] = bridge.finish.mock.calls[0] ?? [];
  session.end();
  if (!meta || !data) throw new Error('nothing was exported');
  return { meta, data };
}

beforeEach(() => {
  mockConvertFileSrc('macos');
  vi.stubGlobal('fetch', () => Promise.resolve(new Response(new Uint8Array(frame.data))));
});

afterEach(() => {
  vi.unstubAllGlobals();
  clearMocks();
});

const otherActions: FinishAction[] = ['copy', 'save', 'pin', 'ocr'];

it.each(documents)('every action gets the pixels of Done: %s', async (name, edit) => {
  const done = await sent(edit, 'done');
  for (const action of otherActions) {
    const other = await sent(edit, action);
    expect(other.data, action).toEqual(done.data);
    expect(other.meta).toEqual({ ...done.meta, action });
  }
  const bare = new Uint8Array(copyRows(frame, done.meta.rect));
  expect(done.data.length).toBe(bare.length);
  expect(done.data.every((byte, i) => byte === bare[i])).toBe(name === 'no shapes');
});
