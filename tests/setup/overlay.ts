import { mockConvertFileSrc } from '@tauri-apps/api/mocks';
import { vi } from 'vitest';
import { GlintError } from '../../src/ipc/errors';
import type { CaptureBeginEvent, ToolDefaultsView } from '../../src/ipc/types';
import { OverlaySession, type OverlayBridge } from '../../src/windows/overlay/session';

export const TEXT_LABEL = 'Text label';

export function beginEvent(
  over: Partial<CaptureBeginEvent> & { scale?: number; toolState?: Partial<ToolDefaultsView> } = {},
): CaptureBeginEvent {
  const { scale = 2, toolState = {}, ...rest } = over;
  const logical = { x: 0, y: 0, width: 80, height: 60 };
  const width = Math.round(logical.width * scale);
  const height = Math.round(logical.height * scale);
  return {
    captureId: 4,
    monitor: { id: 1, logical, physicalWidth: width, physicalHeight: height, scale },
    frame: { width, height, encoding: 'rgba8' },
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
      ...toolState,
    },
    platform: 'macos',
    cursorHere: true,
    mode: 'area',
    intent: 'capture',
    windows: [],
    ...rest,
  };
}

export function fakeBridge() {
  return {
    painted: vi.fn<OverlayBridge['painted']>().mockResolvedValue(undefined),
    cancel: vi.fn<OverlayBridge['cancel']>().mockResolvedValue(undefined),
    finish: vi.fn<OverlayBridge['finish']>().mockResolvedValue({ kind: 'shot', shotId: 9 }),
    pickImage: vi
      .fn<OverlayBridge['pickImage']>()
      .mockRejectedValue(new GlintError('dialog-cancelled', 'error.dialog-cancelled', {})),
    claim: vi.fn<OverlayBridge['claim']>().mockResolvedValue(undefined),
    rememberTool: vi.fn<OverlayBridge['rememberTool']>().mockResolvedValue(undefined),
    report: vi.fn<OverlayBridge['report']>(),
  };
}

export function stubFrames() {
  mockConvertFileSrc('macos');
  const close = vi.fn();
  const fetchFrame = vi.fn((url: string) => {
    void url;
    return Promise.resolve(new Response(new Uint8Array(160 * 120 * 4)));
  });
  vi.stubGlobal('fetch', fetchFrame);
  vi.stubGlobal('createImageBitmap', (image: ImageData) => {
    const canvas = document.createElement('canvas');
    canvas.width = image.width;
    canvas.height = image.height;
    return Promise.resolve(Object.assign(canvas, { close }));
  });
  return { close, fetchFrame };
}

export function makeSession() {
  const bridge = fakeBridge();
  const root = document.createElement('div');
  document.body.appendChild(root);
  return { bridge, session: new OverlaySession(root, bridge, () => TEXT_LABEL) };
}
