import { clearMocks, mockConvertFileSrc, mockIPC } from '@tauri-apps/api/mocks';
import { page } from 'vitest/browser';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../../src/styles/base.css';
import { createAppI18n } from '../../src/i18n';
import type { PinView } from '../../src/ipc/types';
import PinApp from '../../src/windows/pin/PinApp.vue';
import { mountInBrowser } from '../setup/browser-mount';

const PIN = { width: 240, height: 160 };
const view: PinView = {
  shotId: 7,
  logicalWidth: PIN.width,
  logicalHeight: PIN.height,
  scale: 1,
  minScale: 0.1,
  maxScale: 8,
  title: 'Pinned screenshot',
};
const svg = encodeURIComponent(
  '<svg xmlns="http://www.w3.org/2000/svg" width="480" height="320"><rect width="480" height="320" fill="red"/></svg>',
);

const zoom = vi.fn((args: unknown) => args);
let opened = view;

async function pin(): Promise<HTMLImageElement> {
  const host = mountInBrowser(PinApp, {}, [createAppI18n('en')]);
  await expect.poll(() => host.querySelector('img')?.naturalWidth).toBe(480);
  return host.querySelector('img') as HTMLImageElement;
}

beforeEach(async () => {
  opened = view;
  await page.viewport(PIN.width, PIN.height);
  mockConvertFileSrc('macos');
  Object.assign(window.__TAURI_INTERNALS__, {
    convertFileSrc: () => `data:image/svg+xml,${svg}#`,
  });
  mockIPC((name, args) => {
    if (name === 'pin_open') return opened;
    return name === 'pin_zoom' ? { scale: (zoom(args) as { scale: number }).scale } : null;
  });
  zoom.mockClear();
});

afterEach(() => {
  clearMocks();
});

it('fills the window with the image on a transparent page that cannot scroll', async () => {
  const { left, top, width, height } = (await pin()).getBoundingClientRect();
  expect({ left, top, width, height }).toEqual({ left: 0, top: 0, ...PIN });
  for (const root of [document.documentElement, document.body]) {
    expect(getComputedStyle(root).backgroundColor).toBe('rgba(0, 0, 0, 0)');
    expect(root.scrollHeight).toBeLessThanOrEqual(PIN.height);
  }
});

it.each([
  [100.5, 50.5, 1],
  [150.75, 75.75, 1.5],
  [24.5, 8.5, 1],
])('keeps an image of %d × %d at its size in a window that was rounded up', async (...of) => {
  const [width, height, scale] = of;
  opened = { ...view, logicalWidth: width / scale, logicalHeight: height / scale, scale };
  await page.viewport(Math.ceil(width), Math.ceil(height));
  const image = await pin();
  expect(image.getBoundingClientRect()).toMatchObject({ left: 0, top: 0, width, height });
  for (let behind = image.parentElement; behind; behind = behind.parentElement) {
    const { backgroundColor, backgroundImage, borderWidth } = getComputedStyle(behind);
    expect([backgroundColor, backgroundImage, borderWidth]).toEqual([
      'rgba(0, 0, 0, 0)',
      'none',
      '0px',
    ]);
  }
});

it('sends the place of the pointer as a part of the window', async () => {
  const image = await pin();
  const turn = new WheelEvent('wheel', {
    ...{ deltaY: -10, clientX: PIN.width / 4, clientY: PIN.height / 2 },
    ...{ bubbles: true, cancelable: true },
  });
  image.dispatchEvent(turn);
  expect(turn.defaultPrevented).toBe(true);
  expect(zoom.mock.calls).toEqual([[{ scale: Math.exp(0.1), anchorX: 0.25, anchorY: 0.5 }]]);
});
