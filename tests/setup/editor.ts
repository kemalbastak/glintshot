import { mockConvertFileSrc } from '@tauri-apps/api/mocks';
import { vi } from 'vitest';
import { GlintError } from '../../src/ipc/errors';
import type {
  EditorExportView,
  EditorView,
  ErrorCode,
  ToolDefaultsView,
} from '../../src/ipc/types';
import {
  EditorSession,
  type CanvasPointer,
  type EditorBridge,
} from '../../src/windows/editor/session';
import { ENCODED_SIZE, encodedImages } from './images';

export const TEXT_LABEL = 'Text label';
export const IMAGE = { width: 160, height: 120 };
export const CANVAS = { width: 320, height: 240, pixelRatio: 2 };
export const ORIGIN = { x: 80, y: 60 };

export function editorView(
  over: Partial<Omit<EditorView, 'tools'>> & { tools?: Partial<ToolDefaultsView> } = {},
): EditorView {
  const { tools = {}, ...rest } = over;
  return {
    editorId: 2,
    shotId: 7,
    ...IMAGE,
    scale: 2,
    title: 'Shot.png',
    tools: {
      tool: null,
      color: '#F2B544',
      stroke: 'medium',
      fontSizePt: 18,
      mosaicIntensity: 6,
      mosaicMode: 'pixelate',
      arrowStyle: 'curved',
      toolKeys: {
        rect: 'R',
        ellipse: 'E',
        line: 'L',
        arrow: 'A',
        pen: 'P',
        highlighter: 'H',
        mosaic: 'M',
        text: 'T',
        step: 'N',
        select: 'V',
        image: 'I',
        crop: 'C',
      },
      rememberLastTool: true,
      saveRetina2x: true,
      ...tools,
    },
    platform: 'macos',
    ...rest,
  };
}

export const failure = (code: ErrorCode): GlintError => new GlintError(code, `error.${code}`, {});

export const savedAs = (
  fileName: string,
  over: { clean?: boolean; close?: boolean } = {},
): EditorExportView => ({ kind: 'saved', fileName, clean: true, close: false, ...over });

export function fakeEditorBridge(view: EditorView = editorView()) {
  return {
    open: vi.fn<EditorBridge['open']>().mockResolvedValue(view),
    painted: vi.fn<EditorBridge['painted']>().mockResolvedValue(undefined),
    dirty: vi.fn<EditorBridge['dirty']>().mockResolvedValue(undefined),
    exportImage: vi.fn<EditorBridge['exportImage']>().mockResolvedValue(savedAs('Shot.png')),
    close: vi.fn<EditorBridge['close']>().mockResolvedValue(undefined),
    pickImage: vi.fn<EditorBridge['pickImage']>().mockRejectedValue(failure('dialog-cancelled')),
    rememberTool: vi.fn<EditorBridge['rememberTool']>().mockResolvedValue(undefined),
    report: vi.fn<EditorBridge['report']>(),
  };
}

export function serveShot(data: ArrayLike<number>) {
  mockConvertFileSrc('macos');
  const fetchPixels = vi.fn((url: string) => {
    void url;
    return Promise.resolve(new Response(new Uint8Array(data)));
  });
  vi.stubGlobal('fetch', fetchPixels);
  return fetchPixels;
}

export function stubShot({ width, height }: { width: number; height: number } = IMAGE) {
  const close = vi.fn();
  const fetchPixels = serveShot(new Uint8Array(width * height * 4));
  vi.stubGlobal('createImageBitmap', (image: ImageData | Blob) => {
    const canvas = document.createElement('canvas');
    const size = image instanceof Blob ? ENCODED_SIZE : image;
    canvas.width = size.width;
    canvas.height = size.height;
    return Promise.resolve(Object.assign(canvas, { close }));
  });
  return { close, fetchPixels };
}

export function makeEditor(view: EditorView = editorView()) {
  const bridge = fakeEditorBridge(view);
  const root = document.createElement('div');
  document.body.appendChild(root);
  const session = new EditorSession(root, bridge, () => TEXT_LABEL);
  session.resize(CANVAS);
  return { bridge, session };
}

export async function openEditor(view: EditorView = editorView()) {
  const made = makeEditor(view);
  await made.session.start();
  return made;
}

export function onImage(x: number, y: number, over: Partial<CanvasPointer> = {}): CanvasPointer {
  return {
    x: ORIGIN.x + x,
    y: ORIGIN.y + y,
    button: 0,
    shiftKey: false,
    altKey: false,
    metaKey: false,
    ctrlKey: false,
    ...over,
  };
}

export function dragOnImage(
  session: EditorSession,
  from: [number, number],
  to: [number, number],
  over: Partial<CanvasPointer> = {},
): void {
  session.pointerDown(onImage(...from, over));
  session.pointerMove(onImage(...to, over));
  session.pointerUp(onImage(...to, over));
}

export function drawRect(session: EditorSession): void {
  session.selectTool('rect');
  dragOnImage(session, [20, 20], [60, 50]);
}

export function textArea(session: EditorSession): HTMLTextAreaElement {
  const area = session.root.querySelector('textarea');
  if (!area) throw new Error('no text edit is open');
  return area;
}

export function write(session: EditorSession, text: string): void {
  session.selectTool('text');
  dragOnImage(session, [10, 10], [10, 10]);
  const area = textArea(session);
  area.value = text;
  area.dispatchEvent(new Event('input'));
}

export const imageFile = (): File =>
  new File([encodedImages.png], 'logo.png', { type: 'image/png' });

export function heldFile() {
  const file = imageFile();
  let finish: () => void = () => undefined;
  const bytes = new Promise<ArrayBuffer>((resolve) => {
    finish = () => resolve(encodedImages.png.slice().buffer);
  });
  return { file: Object.assign(file, { arrayBuffer: () => bytes }), finish: () => finish() };
}

export const flush = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 0));
