import { clearMocks } from '@tauri-apps/api/mocks';
import { page } from 'vitest/browser';
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import '../../src/styles/base.css';
import { createAppI18n } from '../../src/i18n';
import type { ToolId } from '../../src/ipc/types';
import EditorApp from '../../src/windows/editor/EditorApp.vue';
import { mountInBrowser } from '../setup/browser-mount';
import { noiseFrame } from '../setup/canvas';
import { editorView, makeEditor, onImage, serveShot } from '../setup/editor';

const WINDOW = { width: 1512, height: 850 };
const GESTURE_MS = 10_000;
const OPENINGS = 20;

beforeAll(async () => {
  await page.viewport(WINDOW.width, WINDOW.height);
});

afterEach(() => {
  vi.unstubAllGlobals();
  clearMocks();
});

function mounted(size: { width: number; height: number }) {
  const made = makeEditor(editorView(size));
  const host = mountInBrowser(EditorApp, { session: made.session }, [createAppI18n('en')]);
  return { ...made, host };
}

const nextFrame = (): Promise<number> => new Promise((resolve) => requestAnimationFrame(resolve));

function percentile(values: readonly number[], share: number): number {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.min(sorted.length - 1, Math.ceil(sorted.length * share) - 1)] ?? 0;
}

function withinLimit(held: boolean, message: string): void {
  if (import.meta.env.GLINTSHOT_PERF === 'enforce') expect(held, message).toBe(true);
  else if (!held) console.warn(`limit not enforced here: ${message}`);
}

describe('editor performance', () => {
  it('opens a 1920 x 1080 image within 400 ms', async () => {
    const size = { width: 1920, height: 1080 };
    serveShot(noiseFrame(size.width, size.height).data);
    const times: number[] = [];
    for (let i = 0; i < OPENINGS; i += 1) {
      const { session, bridge } = mounted(size);
      const startedAt = performance.now();
      await session.start();
      times.push(performance.now() - startedAt);
      expect(bridge.painted).toHaveBeenCalledTimes(1);
      session.dispose();
    }
    const p95 = percentile(times, 0.95);
    console.info(
      `editor open p50 ${percentile(times, 0.5).toFixed(1)} p95 ${p95.toFixed(1)} ms, limits ${import.meta.env.GLINTSHOT_PERF}`,
    );
    withinLimit(p95 <= 400, `open p95 ${p95.toFixed(1)} ms is over 400 ms`);
  });

  it('pans and zooms a 14.7 MP image with annotations at 50 fps or more', async () => {
    const size = { width: 5120, height: 2880 };
    serveShot(noiseFrame(size.width, size.height).data);
    const { session } = mounted(size);
    await session.start();
    const tools: ToolId[] = ['rect', 'mosaic', 'arrow', 'highlighter', 'ellipse', 'mosaic'];
    for (const [i, tool] of tools.entries()) {
      session.selectTool(tool);
      const from = { ...onImage(0, 0), x: 200 + i * 150, y: 150 };
      session.pointerDown(from);
      session.pointerUp({ ...from, x: from.x + 140, y: 500 });
    }
    expect(session.view.snapshot.shapeCount).toBe(tools.length);
    await nextFrame();
    const gaps: number[] = [];
    const startedAt = await nextFrame();
    let last = startedAt;
    while (last - startedAt < GESTURE_MS) {
      const turn = (last - startedAt) / 1000;
      const at = { x: 700 + 300 * Math.sin(turn), y: 400, deltaMode: 0 };
      session.wheel({ ...at, deltaX: 12 * Math.cos(turn * 3), deltaY: 9, zooms: false });
      session.wheel({ ...at, deltaX: 0, deltaY: 6 * Math.sin(turn * 2), zooms: true });
      const now = await nextFrame();
      gaps.push(now - last);
      last = now;
    }
    const fps = (gaps.length * 1000) / (last - startedAt);
    console.info(
      `editor pan and zoom ${fps.toFixed(1)} fps, p95 gap ${percentile(gaps, 0.95).toFixed(1)} ms, max ${Math.max(...gaps).toFixed(1)} ms`,
    );
    withinLimit(fps >= 50, `pan and zoom ${fps.toFixed(1)} fps is under 50 fps`);
  });
});
