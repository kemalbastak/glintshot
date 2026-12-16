import Konva from 'konva';
import { clearMocks } from '@tauri-apps/api/mocks';
import { nextTick } from 'vue';
import { page } from 'vitest/browser';
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import '../../src/styles/base.css';
import { createAppI18n } from '../../src/i18n';
import type { ToolId } from '../../src/ipc/types';
import EditorApp from '../../src/windows/editor/EditorApp.vue';
import { mountInBrowser } from '../setup/browser-mount';
import { KonvaRenderer, fitViewport } from '../../src/annotation';
import type { Box, FramePixels, MosaicMode } from '../../src/annotation';
import { sameBox } from '../../src/annotation/geometry';
import {
  MosaicDraft,
  type ComposeBand,
  type DraftPicture,
} from '../../src/annotation/renderer/mosaic-draft';
import { frameBitmap, noiseFrame, stageFactory } from '../setup/canvas';
import { editing } from '../setup/export';
import { noMods } from '../setup/shapes';
import { editorView, makeEditor, onImage, serveShot } from '../setup/editor';

const WINDOW = { width: 1512, height: 850 };
const GESTURE_MS = 10_000;
const OPENINGS = 20;
const LARGE = { width: 5120, height: 2880 };
const STOPS = 12;
const THICKNESS_STEPS = 60;

beforeAll(async () => {
  await page.viewport(WINDOW.width, WINDOW.height);
});

afterEach(() => {
  vi.unstubAllGlobals();
  clearMocks();
});

class WatchedDraft extends MosaicDraft {
  shownBox: Box | null = null;

  override step(): DraftPicture {
    const picture = super.step();
    this.shownBox = picture.done ? (picture.patch?.box ?? null) : null;
    return picture;
  }
}

function drawing(mode: MosaicMode, frame: FramePixels, source: ImageBitmap) {
  const layer = new Konva.Layer({ listening: false });
  layer.getCanvas().setPixelRatio(2);
  stageFactory(WINDOW.width, WINDOW.height).add(layer);
  const drafts: WatchedDraft[] = [];
  const draft = (compose: ComposeBand): WatchedDraft => {
    const made = new WatchedDraft(compose);
    drafts.push(made);
    return made;
  };
  const renderer = new KonvaRenderer(layer, { scale: 2, draft });
  renderer.setFrame(source, frame);
  renderer.setViewport(fitViewport(frame, WINDOW));
  const engine = editing(frame, undefined, mode);
  engine.setDefaults({ fontSizePt: 18, mosaicIntensity: 6 });
  engine.subscribe((_snapshot, doc, preview) => renderer.render(doc, preview));
  engine.setTool('mosaic');
  engine.pointerDown({ x: 0, y: 0 }, noMods);
  const shows = (box: Box): boolean =>
    drafts.some(({ shownBox }) => shownBox !== null && sameBox(shownBox, box));
  return { moveTo: (x: number, y: number) => engine.pointerMove({ x, y }, noMods), shows };
}

async function dragCorner(moveTo: (x: number, y: number) => void, duration: number) {
  const gaps: number[] = [];
  const startedAt = await nextFrame();
  let last = startedAt;
  while (last - startedAt < duration) {
    const turn = Math.cos((last - startedAt) / 200);
    moveTo(LARGE.width - 60 + 60 * turn, LARGE.height - 40 + 40 * turn);
    const now = await nextFrame();
    gaps.push(now - last);
    last = now;
  }
  return { fps: (gaps.length * 1000) / (last - startedAt), gaps };
}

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
    serveShot(noiseFrame(LARGE.width, LARGE.height).data);
    const { session } = mounted(LARGE);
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

  it('restyles a selected 60 pt line among 100 shapes on a 14.7 MP image within 16 ms a frame', async () => {
    serveShot(noiseFrame(LARGE.width, LARGE.height).data);
    const { session, host } = mounted(LARGE);
    await session.start();
    const tools: ToolId[] = ['rect', 'ellipse', 'arrow', 'pen', 'highlighter'];
    const draw = (tool: ToolId, x: number, y: number, width: number): void => {
      session.selectTool(tool);
      const from = { ...onImage(0, 0), x, y };
      session.pointerDown(from);
      session.pointerMove({ ...from, x: x + width / 2, y: y + 20 });
      session.pointerUp({ ...from, x: x + width, y: y + 30 });
    };
    for (let i = 0; i < 99; i += 1) {
      draw(
        tools[i % tools.length] as ToolId,
        200 + (i % 11) * 100,
        120 + Math.floor(i / 11) * 60,
        80,
      );
    }
    session.setStroke(60);
    draw('line', 300, 400, 800);
    session.selectTool('select');
    const middle = { ...onImage(0, 0), x: 700, y: 415 };
    session.pointerDown(middle);
    session.pointerUp(middle);
    expect(session.view.snapshot).toMatchObject({ shapeCount: 100, selectedStroke: 60 });
    const slider = host.querySelector<HTMLInputElement>('.toolbar__row input[type="range"]');
    if (!slider) throw new Error('no thickness slider');
    await nextTick();
    await nextFrame();
    const work: number[] = [];
    const gaps: number[] = [];
    let last = await nextFrame();
    for (let step = 1; step <= THICKNESS_STEPS; step += 1) {
      let frameBegan = 0;
      requestAnimationFrame(() => (frameBegan = performance.now()));
      const inputAt = performance.now();
      slider.value = String(step % 2 ? 60 - step : step);
      slider.dispatchEvent(new Event('input'));
      await nextTick();
      const handled = performance.now() - inputAt;
      const now = await nextFrame();
      work.push(handled + performance.now() - frameBegan);
      gaps.push(now - last);
      last = now;
    }
    const p95 = percentile(work, 0.95);
    console.info(
      `thickness drag p50 ${percentile(work, 0.5).toFixed(1)} p95 ${p95.toFixed(1)} ms a frame, p95 gap ${percentile(gaps, 0.95).toFixed(1)} ms`,
    );
    expect(session.view.snapshot.selectedStroke).toBe(60);
    withinLimit(p95 <= 16, `a thickness step takes p95 ${p95.toFixed(1)} ms, over 16 ms`);
  });

  it('draws a new Blur over a whole 14.7 MP image at 50 fps or more and completes it within 250 ms', async () => {
    const frame = noiseFrame(LARGE.width, LARGE.height);
    const { moveTo, shows } = drawing('blur', frame, await frameBitmap(frame));
    const { fps, gaps } = await dragCorner(moveTo, GESTURE_MS);
    const completions: number[] = [];
    for (let stop = 1; stop <= STOPS; stop += 1) {
      for (let move = 0; move < 10 + stop; move += 1) {
        moveTo(LARGE.width - move, LARGE.height);
        await nextFrame();
      }
      const box = { x: 0, y: 0, width: LARGE.width - 100, height: LARGE.height - stop };
      const stoppedAt = performance.now();
      moveTo(box.width, box.height);
      do await nextFrame();
      while (!shows(box));
      completions.push(performance.now() - stoppedAt);
    }
    const slowest = Math.max(...completions);
    console.info(
      `new Blur ${fps.toFixed(1)} fps, p95 gap ${percentile(gaps, 0.95).toFixed(1)} ms, max ${Math.max(...gaps).toFixed(1)} ms, complete p50 ${percentile(completions, 0.5).toFixed(0)} ms, max ${slowest.toFixed(0)} ms after the pointer stops`,
    );
    withinLimit(fps >= 50, `a new Blur at ${fps.toFixed(1)} fps is under 50 fps`);
    withinLimit(slowest <= 250, `a new Blur is complete after ${slowest.toFixed(0)} ms`);
  });

  it('draws a new Pixelate over a whole 14.7 MP image at 50 fps or more', async () => {
    const frame = noiseFrame(LARGE.width, LARGE.height);
    const { moveTo } = drawing('pixelate', frame, await frameBitmap(frame));
    const { fps, gaps } = await dragCorner(moveTo, GESTURE_MS / 2);
    console.info(
      `new Pixelate ${fps.toFixed(1)} fps, p95 gap ${percentile(gaps, 0.95).toFixed(1)} ms, max ${Math.max(...gaps).toFixed(1)} ms`,
    );
    withinLimit(fps >= 50, `a new Pixelate at ${fps.toFixed(1)} fps is under 50 fps`);
  });
});
