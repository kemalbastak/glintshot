import { clearMocks } from '@tauri-apps/api/mocks';
import Konva from 'konva';
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { GlintError } from '../../../src/ipc/errors';
import type { CaptureBeginEvent, FinishOutcomeView } from '../../../src/ipc/types';
import type { OverlaySession, PointerInput } from '../../../src/windows/overlay/session';
import { installKonvaStub } from '../../setup/konva-stub';
import { TEXT_LABEL, beginEvent, makeSession, stubFrames } from '../../setup/overlay';

let restoreKonva: () => void;
let frames: ReturnType<typeof stubFrames>;

beforeAll(() => {
  restoreKonva = installKonvaStub();
});

afterAll(() => {
  restoreKonva();
});

beforeEach(() => {
  frames = stubFrames();
});

afterEach(() => {
  for (const stage of [...Konva.stages]) stage.destroy();
  document.body.replaceChildren();
  vi.unstubAllGlobals();
  clearMocks();
});

const at = (clientX: number, clientY: number, over: Partial<PointerInput> = {}): PointerInput => ({
  clientX,
  clientY,
  shiftKey: false,
  altKey: false,
  metaKey: false,
  ctrlKey: false,
  ...over,
});

function drag(session: OverlaySession, from: [number, number], to: [number, number]): void {
  session.pointerDown(at(...from));
  session.pointerMove(at(...to));
  session.pointerUp(at(...to));
}

function press(
  session: OverlaySession,
  key: string,
  init: KeyboardEventInit = {},
  target?: Element,
) {
  const event = new KeyboardEvent('keydown', { key, cancelable: true, bubbles: true, ...init });
  if (target) {
    target.addEventListener('keydown', (e) => session.keyDown(e as KeyboardEvent), { once: true });
    target.dispatchEvent(event);
  } else {
    session.keyDown(event);
  }
  return event;
}

const selection = { x: 20, y: 20, width: 100, height: 60 };
const front = { x: 20, y: 10, width: 60, height: 40 };
const back = { x: 0, y: 0, width: 120, height: 100 };
const windows = [
  { id: 9, ...front },
  { id: 3, ...back },
];
const windowMode = (): CaptureBeginEvent => beginEvent({ mode: 'window', windows });

function click(session: OverlaySession, at: [number, number]): void {
  drag(session, at, at);
}

function frameOf(width: number, height: number): void {
  frames.fetchFrame.mockResolvedValueOnce(new Response(new Uint8Array(width * height * 4)));
}

async function started(event = beginEvent()) {
  const made = makeSession();
  await made.session.begin(event);
  return made;
}

async function withSelection(event = beginEvent()) {
  const made = await started(event);
  drag(made.session, [10, 10], [60, 40]);
  expect(made.session.view.selection.rect).toEqual(selection);
  return made;
}

describe('overlay session', () => {
  it('acknowledges the paint two animation frames after the frame is on the stage', async () => {
    const ticks: FrameRequestCallback[] = [];
    vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) =>
      ticks.push(callback),
    );
    const { session, bridge } = makeSession();
    const done = session.begin(beginEvent());
    await vi.waitFor(() => expect(session.view.capture).not.toBeNull());
    expect(frames.fetchFrame).toHaveBeenCalledWith('glintshot://localhost/frame/4/1');
    const canvas = session.root.querySelector('canvas');
    expect([canvas?.width, canvas?.height]).toEqual([160, 120]);
    expect(canvas?.style.width).toBe('80px');
    ticks.splice(0).forEach((tick) => tick(0));
    await Promise.resolve();
    expect(bridge.painted).not.toHaveBeenCalled();
    ticks.splice(0).forEach((tick) => tick(16));
    await done;
    expect(bridge.painted).toHaveBeenCalledExactlyOnceWith(4, 1);
  });

  it('drops a frame that arrives after a newer capture began', async () => {
    const { session, bridge } = makeSession();
    let deliver: (response: Response) => void = () => undefined;
    frames.fetchFrame.mockImplementationOnce(
      () => new Promise<Response>((resolve) => (deliver = resolve)),
    );
    const stale = session.begin(beginEvent({ captureId: 4 }));
    await session.begin(beginEvent({ captureId: 5 }));
    deliver(new Response(new Uint8Array(160 * 120 * 4)));
    await stale;
    expect(frames.close).toHaveBeenCalledTimes(1);
    expect(bridge.painted.mock.calls).toEqual([[5, 1]]);
    expect(bridge.cancel).not.toHaveBeenCalled();
  });

  it('reports a failed frame and closes the overlay', async () => {
    frames.fetchFrame.mockResolvedValueOnce(new Response(null, { status: 404 }));
    const { bridge } = await started();
    expect(bridge.report.mock.calls[0]?.[0].code).toBe('not-found');
    expect(bridge.cancel).toHaveBeenCalledExactlyOnceWith(4);
    expect(bridge.painted).not.toHaveBeenCalled();
  });

  it('single-selection-across-monitors', async () => {
    const left = await started();
    const right = await started(beginEvent({ monitor: { ...beginEvent().monitor, id: 2 } }));
    const broadcast = (captureId: number, monitorId: number): Promise<void> => {
      for (const { session } of [left, right]) session.selectionClaimed({ captureId, monitorId });
      return Promise.resolve();
    };
    left.bridge.claim.mockImplementation(broadcast);
    right.bridge.claim.mockImplementation(broadcast);

    drag(left.session, [10, 10], [60, 40]);
    drag(left.session, [70, 50], [79, 59]);
    expect(left.bridge.claim.mock.calls).toEqual([[4, 1]]);
    drag(right.session, [10, 10], [60, 40]);
    expect(right.bridge.claim.mock.calls).toEqual([[4, 2]]);
    expect(left.session.view.selection.rect).toBeNull();
    expect(right.session.view.selection.rect).toEqual(selection);
    drag(left.session, [10, 10], [60, 40]);
    expect(left.bridge.claim).toHaveBeenCalledTimes(2);
    expect(right.session.view.selection.rect).toBeNull();

    left.session.selectionClaimed({ captureId: 3, monitorId: 2 });
    expect(left.session.view.selection.rect).toEqual(selection);
  });

  it('drops an open text edit when another monitor claims the selection', async () => {
    const { session } = await withSelection(beginEvent({ toolState: { tool: 'text' } }));
    drag(session, [20, 25], [20, 25]);
    expect(session.root.querySelector('textarea')).not.toBeNull();
    session.selectionClaimed({ captureId: 4, monitorId: 2 });
    expect(session.root.querySelector('textarea')).toBeNull();
    expect(session.view.snapshot.shapeCount).toBe(0);
  });

  it('cancels the overlay on a click where no window is', async () => {
    for (const event of [beginEvent(), beginEvent({ windows }), windowMode()]) {
      const { session, bridge } = await started(event);
      click(session, [70, 55]);
      expect(session.view.selection.rect).toBeNull();
      expect(bridge.cancel).toHaveBeenCalledExactlyOnceWith(4);
    }
  });

  it('sends one cancel while the first is pending and allows another after a rejection', async () => {
    const { session, bridge } = await started();
    bridge.cancel.mockRejectedValueOnce(new GlintError('internal', 'error.internal', {}));
    await Promise.all([session.cancel(), session.cancel()]);
    expect(bridge.cancel).toHaveBeenCalledTimes(1);
    expect(session.view.error?.code).toBe('internal');
    await session.cancel();
    expect(bridge.cancel).toHaveBeenCalledTimes(2);
    expect(session.view.capture).toBeNull();
  });

  it('maps the pointer to whole image pixels inside the frame', async () => {
    frames.fetchFrame.mockResolvedValueOnce(new Response(new Uint8Array(120 * 90 * 4)));
    const { session } = await started(beginEvent({ scale: 1.5 }));
    session.pointerDown(at(11, 7));
    expect(session.view.pointer).toEqual({ x: 17, y: 11 });
    session.pointerMove(at(500, -20));
    expect(session.view.pointer).toEqual({ x: 120, y: 0 });
    expect(session.view.selection.rect).toEqual({ x: 17, y: 0, width: 103, height: 11 });
  });

  it('grabs a handle in a target of 36 css pixels at the monitor scale', async () => {
    const { session } = await withSelection();
    for (const x of [50, 79]) {
      session.pointerDown(at(x, 40));
      expect(session.view.selection, `${x}`).toMatchObject({ phase: 'resizing', handle: 'se' });
      session.pointerCancel();
    }
    session.pointerDown(at(79.5, 40));
    expect(session.view.selection.phase).toBe('creating');
  });

  it('keeps the area for drawing: handles reach 9 css pixels inside while a tool is active', async () => {
    const { session } = await withSelection();
    session.pointerDown(at(20, 25));
    expect(session.view.selection).toMatchObject({ phase: 'resizing', handle: 'w' });
    session.pointerCancel();
    session.toggleTool('rect');
    session.pointerDown(at(18.5, 25));
    expect(session.view.selection).toMatchObject({ phase: 'resizing', handle: 'w' });
    session.pointerCancel();
    drag(session, [19, 25], [40, 30]);
    expect(session.view.selection.rect).toEqual(selection);
    expect(session.view.snapshot.shapeCount).toBe(1);
  });

  it('draws with an active tool, resizes on a handle and moves without a tool', async () => {
    const { session } = await withSelection(beginEvent({ toolState: { tool: 'rect' } }));
    drag(session, [35, 25], [45, 30]);
    expect(session.view.snapshot.shapeCount).toBe(1);
    expect(session.view.selection.rect).toEqual(selection);
    drag(session, [60, 40], [70, 50]);
    expect(session.view.selection.rect).toEqual({ ...selection, width: 120, height: 80 });
    session.toggleTool('rect');
    drag(session, [40, 30], [45, 30]);
    expect(session.view.selection.rect).toEqual({ x: 30, y: 20, width: 120, height: 80 });
    session.undo();
    expect(session.view.snapshot.shapeCount).toBe(0);
  });

  it('restores the selection when the system cancels the pointer', async () => {
    const { session } = await withSelection();
    session.pointerDown(at(60, 40));
    session.pointerMove(at(70, 50));
    session.pointerCancel();
    expect(session.view.selection).toMatchObject({ phase: 'selected', rect: selection });
  });

  it('walks Escape through tool, selection and overlay', async () => {
    const { session, bridge } = await withSelection();
    session.toggleTool('arrow');
    expect(press(session, 'Escape').defaultPrevented).toBe(true);
    expect(session.view.snapshot.tool).toBeNull();
    press(session, 'Escape');
    expect(session.view.selection.rect).toBeNull();
    expect(bridge.cancel).not.toHaveBeenCalled();
    press(session, 'Escape');
    expect(bridge.cancel).toHaveBeenCalledExactlyOnceWith(4);
  });

  it('closes on the first Escape when only a remembered tool is set', async () => {
    const { session, bridge } = await started(beginEvent({ toolState: { tool: 'pen' } }));
    press(session, 'Escape');
    expect(bridge.cancel).toHaveBeenCalledTimes(1);
  });

  it('swallows select-all outside text fields only', async () => {
    const { session } = await withSelection();
    expect(press(session, 'a', { metaKey: true }).defaultPrevented).toBe(true);
    const input = document.createElement('input');
    document.body.appendChild(input);
    expect(press(session, 'a', { metaKey: true }, input).defaultPrevented).toBe(false);
    expect(press(session, 'z', { metaKey: true }, input).defaultPrevented).toBe(false);
  });

  it('leaves Enter to a focused button', async () => {
    const { session, bridge } = await withSelection();
    const button = document.createElement('button');
    document.body.appendChild(button);
    expect(press(session, 'Enter', {}, button).defaultPrevented).toBe(false);
    expect(bridge.finish).not.toHaveBeenCalled();
  });

  it('sends one finish with the export size and duration however often it is confirmed', async () => {
    const { session, bridge } = await withSelection();
    press(session, 'Enter');
    press(session, 'Enter');
    press(session, 'c', { metaKey: true, code: 'KeyC' });
    await session.finish('save');
    await vi.waitFor(() => expect(bridge.finish).toHaveBeenCalled());
    expect(bridge.finish).toHaveBeenCalledTimes(1);
    const [meta, rgba, exportMs] = bridge.finish.mock.calls[0] ?? [];
    expect(meta).toEqual({
      capture: 4,
      monitor: 1,
      width: 100,
      height: 60,
      action: 'done',
      rect: selection,
      source: 'area',
    });
    expect(rgba).toHaveLength(100 * 60 * 4);
    expect(exportMs).toBeGreaterThanOrEqual(0);
  });

  it('exports at logical size when the retina setting is off', async () => {
    const { session, bridge } = await withSelection(
      beginEvent({ toolState: { saveRetina2x: false } }),
    );
    await session.finish('save');
    expect(bridge.finish.mock.calls[0]?.[0]).toMatchObject({
      width: 50,
      height: 30,
      rect: selection,
    });
  });

  it('shows a rejected finish, never resends it and can still be cancelled', async () => {
    const { session, bridge } = await withSelection();
    bridge.finish.mockRejectedValue(new GlintError('too-large', 'error.too-large', {}));
    await session.finish('done');
    expect(session.view.error?.code).toBe('too-large');
    expect(bridge.report.mock.calls[0]?.[0].code).toBe('too-large');
    await session.finish('done');
    expect(bridge.finish).toHaveBeenCalledTimes(1);
    await session.cancel();
    expect(bridge.cancel).toHaveBeenCalledExactlyOnceWith(4);
  });

  it('edits text in a named textarea and commits it before exporting', async () => {
    const { session, bridge } = await withSelection(beginEvent({ toolState: { tool: 'text' } }));
    session.pointerDown(at(20, 25));
    session.pointerUp(at(20, 25));
    const area = session.root.querySelector('textarea') as HTMLTextAreaElement;
    expect(area.getAttribute('aria-label')).toBe(TEXT_LABEL);
    expect([area.style.left, area.style.top, area.style.fontSize]).toEqual([
      '20px',
      '25px',
      '18px',
    ]);
    session.setColor('#FF5A5F');
    expect(area.style.color).toBe('#FF5A5F');
    area.value = 'Merhaba';
    let exportedShapes = 0;
    bridge.finish.mockImplementation(() => {
      exportedShapes = session.view.snapshot.shapeCount;
      return Promise.resolve({ kind: 'shot', shotId: 1 });
    });
    await session.finish('done');
    expect(exportedShapes).toBe(1);
    expect(session.root.querySelector('textarea')).toBeNull();
    expect(bridge.finish).toHaveBeenCalledTimes(1);
  });

  it('commits open text when the tool changes', async () => {
    const { session } = await withSelection(beginEvent({ toolState: { tool: 'text' } }));
    drag(session, [20, 25], [20, 25]);
    const area = session.root.querySelector('textarea') as HTMLTextAreaElement;
    area.value = 'Merhaba';
    session.toggleTool('rect');
    expect(session.view.snapshot).toMatchObject({ tool: 'rect', shapeCount: 1 });
    expect(session.root.querySelector('textarea')).toBeNull();
  });

  it('remembers the last used tool, colour and stroke when the setting is on', async () => {
    const { session, bridge } = await withSelection();
    expect(bridge.rememberTool).not.toHaveBeenCalled();
    session.toggleTool('arrow');
    session.setColor('#4C9AFF');
    session.setStroke('thick');
    session.toggleTool('arrow');
    expect(bridge.rememberTool.mock.calls.map(([state]) => state)).toEqual([
      { tool: 'arrow', color: '#F2B544', stroke: 'medium' },
      { tool: 'arrow', color: '#4C9AFF', stroke: 'medium' },
      { tool: 'arrow', color: '#4C9AFF', stroke: 'thick' },
    ]);
    const ignored = await withSelection(beginEvent({ toolState: { rememberLastTool: false } }));
    ignored.session.toggleTool('arrow');
    expect(ignored.bridge.rememberTool).not.toHaveBeenCalled();
  });

  it('starts from the tool, colour and stroke the capture announces', async () => {
    const { session } = await started(
      beginEvent({ toolState: { tool: 'pen', color: '#3DD68C', stroke: 'thin' } }),
    );
    expect(session.view.snapshot).toMatchObject({
      tool: 'pen',
      style: { color: '#3DD68C', stroke: 'thin' },
    });
  });

  it('frees the frame and the stage only when its own capture ends', async () => {
    const { session } = await withSelection();
    session.captureEnded({ captureId: 3, reason: 'finished' });
    expect(session.view.capture).not.toBeNull();
    const canvases = [...session.root.querySelectorAll('canvas')];
    const pixels = () => canvases.map((canvas) => canvas.width * canvas.height);
    expect(pixels()).toEqual([160 * 120]);
    session.captureEnded({ captureId: 4, reason: 'displayChanged' });
    expect(pixels()).toEqual([0]);
    expect(frames.close).toHaveBeenCalledTimes(1);
    expect(session.view.capture).toBeNull();
    expect(session.view.selection.rect).toBeNull();
    expect(session.root.querySelector('canvas')).toBeNull();
    expect(Konva.stages).toHaveLength(0);
  });

  it('claims again after a rejected claim', async () => {
    const { session, bridge } = await started();
    bridge.claim.mockRejectedValueOnce(new GlintError('internal', 'error.internal', {}));
    drag(session, [10, 10], [60, 40]);
    await vi.waitFor(() => expect(bridge.report).toHaveBeenCalledTimes(1));
    drag(session, [80, 50], [70, 59]);
    expect(bridge.claim).toHaveBeenCalledTimes(2);
  });

  it('reports a tool state that could not be remembered', async () => {
    const { session, bridge } = await withSelection();
    bridge.rememberTool.mockRejectedValueOnce(new GlintError('internal', 'error.internal', {}));
    session.toggleTool('arrow');
    await vi.waitFor(() => expect(bridge.report.mock.calls[0]?.[0].code).toBe('internal'));
  });

  it('sends nothing when the capture ends during the export', async () => {
    const { session, bridge } = await withSelection();
    const done = session.finish('done');
    session.captureEnded({ captureId: 4, reason: 'displayChanged' });
    await done;
    expect(bridge.finish).not.toHaveBeenCalled();
  });

  it('can retry after a failed export', async () => {
    const { session, bridge } = await withSelection();
    const render = vi.spyOn(Konva.Stage.prototype, 'toCanvas').mockImplementationOnce(() => {
      throw new Error('no canvas memory');
    });
    await session.finish('done');
    expect(session.view.error?.code).toBe('internal');
    expect(bridge.finish).not.toHaveBeenCalled();
    await session.finish('done');
    expect(bridge.finish).toHaveBeenCalledTimes(1);
    render.mockRestore();
  });

  it('ignores commands during a drag and keys of an input method', async () => {
    const { session, bridge } = await withSelection();
    expect(press(session, 'Enter', { isComposing: true }).defaultPrevented).toBe(false);
    session.pointerDown(at(60, 40));
    press(session, 'ArrowRight');
    press(session, 'Enter');
    expect(session.view.selection).toMatchObject({ phase: 'resizing', rect: selection });
    session.pointerUp(at(60, 40));
    await session.finish('copy');
    expect(bridge.finish.mock.calls.map(([meta]) => meta.action)).toEqual(['copy']);
  });

  it('removes the preview of a drawing the system cancels', async () => {
    const { session } = await withSelection(beginEvent({ toolState: { tool: 'rect' } }));
    const nodes = () => Konva.stages[0]?.find('Shape').length;
    const before = nodes();
    session.pointerDown(at(25, 20));
    session.pointerMove(at(45, 30));
    expect(nodes()).toBeGreaterThan(before ?? Number.NaN);
    session.pointerCancel();
    expect(nodes()).toBe(before);
    expect(session.view.snapshot).toMatchObject({ tool: 'rect', shapeCount: 0 });
  });

  it('tells subscribers only about visible changes while drawing', async () => {
    const { session } = await withSelection();
    session.toggleTool('pen');
    const listener = vi.fn();
    const stop = session.subscribe(listener);
    session.pointerDown(at(35, 25));
    for (let x = 36; x < 60; x += 1) session.pointerMove(at(x, 20));
    expect(listener).not.toHaveBeenCalled();
    session.pointerUp(at(60, 20));
    expect(listener).toHaveBeenCalledTimes(1);
    stop();
    session.undo();
    expect(listener).toHaveBeenCalledTimes(1);
  });
});

describe('overlay windows', () => {
  it('selects the topmost window under a click in both modes', async () => {
    for (const mode of ['area', 'window'] as const) {
      for (const [point, rect] of [
        [[20, 10], front],
        [[59, 49], back],
      ] as const) {
        const { session, bridge } = await started(beginEvent({ mode, windows }));
        click(session, [...point]);
        expect(session.view.selection, mode).toMatchObject({ phase: 'selected', rect });
        expect(bridge.claim.mock.calls).toEqual([[4, 1]]);
        expect(bridge.cancel).not.toHaveBeenCalled();
      }
    }
  });

  it('selects another window with a click outside the selection', async () => {
    const first = { x: 0, y: 0, width: 10, height: 10 };
    const second = { x: 130, y: 100, width: 20, height: 15 };
    const { session } = await started(
      beginEvent({
        windows: [
          { id: 1, ...first },
          { id: 2, ...second },
        ],
      }),
    );
    click(session, [2, 2]);
    expect(session.view.selection.rect).toEqual(first);
    click(session, [68, 53]);
    expect(session.view.selection.rect).toEqual(second);
  });

  it('takes a drag under 2 px for a click and a drag of 2 px for an area', async () => {
    for (const scale of [1, 1.5, 1.75, 2]) {
      const dragBy = async (px: number) => {
        frameOf(Math.round(80 * scale), Math.round(60 * scale));
        const { session } = await started(beginEvent({ scale, windows }));
        const from = 29;
        drag(session, [from / scale, from / scale], [(from + px) / scale, (from + px) / scale]);
        return session.view.selection.rect;
      };
      expect(await dragBy(1.9), `1.9 px at ${scale}`).toEqual(front);
      expect(await dragBy(2), `2 px at ${scale}`).toEqual({ x: 29, y: 29, width: 2, height: 2 });
    }
  });

  it('picks no window after a drag that passed the click distance', async () => {
    for (const event of [beginEvent({ windows }), windowMode()]) {
      for (const path of [[at(20, 10)], [at(30, 20), at(2, 10)]]) {
        const { session, bridge } = await started(event);
        session.pointerDown(at(2, 10));
        for (const point of path) session.pointerMove(point);
        expect(session.view.hoveredWindow).toBeNull();
        session.pointerUp(path.at(-1) ?? at(2, 10));
        expect(session.view.selection.rect).toBeNull();
        expect(bridge.cancel).toHaveBeenCalledExactlyOnceWith(4);
      }
    }
  });

  it('keeps the selection when a handle drag collapses it', async () => {
    for (const mode of ['area', 'window'] as const) {
      const { session, bridge } = await withSelection(beginEvent({ mode, windows }));
      const collapses = [
        { handle: at(60, 40), release: at(10, 10) },
        { handle: at(60, 40), release: at(10.5, 30) },
        { handle: at(60, 40), release: at(40, 10) },
        { handle: at(35, 40), release: at(35, 10) },
      ];
      for (const { handle, release } of collapses) {
        session.pointerDown(handle);
        session.pointerMove(release);
        session.pointerUp(release);
        const kept = { phase: 'selected', rect: selection };
        expect(session.view.selection, mode).toMatchObject(kept);
      }
      expect(bridge.cancel).not.toHaveBeenCalled();
    }
  });

  it('picks windows in monitor pixels whatever the origin and scale of the monitor', async () => {
    for (const scale of [1, 1.5, 2]) {
      const width = 80 * scale;
      const height = 60 * scale;
      frameOf(width, height);
      const target = { x: 10 * scale, y: 8 * scale, width: 20 * scale, height: 12 * scale };
      const { monitor } = beginEvent({ scale });
      const { session } = await started(
        beginEvent({
          scale,
          monitor: { ...monitor, logical: { ...monitor.logical, x: -80, y: -60 } },
          windows: [{ id: 1, ...target }],
        }),
      );
      click(session, [10, 8]);
      expect(session.view.selection.rect, `${scale}`).toEqual(target);
    }
  });

  it('picks a window that fills the monitor from its last pixel', async () => {
    const full = { x: 0, y: 0, width: 160, height: 120 };
    const { session } = await started(beginEvent({ windows: [{ id: 1, ...full }] }));
    click(session, [79.9, 59.9]);
    expect(session.view.selection.rect).toEqual(full);
  });

  it('highlights the window under the pointer in window mode only', async () => {
    const area = await started(beginEvent({ windows }));
    area.session.pointerMove(at(20, 10));
    expect(area.session.view).toMatchObject({ mode: 'area', hoveredWindow: null });

    const { session } = await started(windowMode());
    expect(session.view).toMatchObject({ mode: 'window', hoveredWindow: null });
    const listener = vi.fn();
    session.subscribe(listener);
    session.pointerMove(at(20, 10));
    expect(session.view.hoveredWindow).toEqual(front);
    session.pointerMove(at(21, 11));
    expect(listener).toHaveBeenCalledTimes(1);
    session.pointerMove(at(2, 2));
    expect(session.view.hoveredWindow).toEqual(back);
    session.pointerMove(at(70, 55));
    expect(session.view.hoveredWindow).toBeNull();
    session.pointerMove(at(2, 2));
    session.pointerLeave();
    expect(session.view.hoveredWindow).toBeNull();
  });

  it('keeps the highlight while the button is down and drops it for an area', async () => {
    const { session } = await started(windowMode());
    session.pointerMove(at(20, 10));
    session.pointerDown(at(20, 10));
    expect(session.view.hoveredWindow).toEqual(front);
    session.pointerMove(at(30, 20));
    expect(session.view.hoveredWindow).toBeNull();
    session.pointerUp(at(30, 20));
    expect(session.view.selection.rect).toEqual({ x: 40, y: 20, width: 20, height: 20 });
    expect(session.view).toMatchObject({ mode: 'window', hoveredWindow: null });
  });

  it('drops the highlight when the window is selected or another monitor claims', async () => {
    const { session } = await started(windowMode());
    session.pointerMove(at(20, 10));
    session.selectionClaimed({ captureId: 4, monitorId: 2 });
    expect(session.view.hoveredWindow).toBeNull();
    session.pointerMove(at(20, 10));
    click(session, [20, 10]);
    expect(session.view).toMatchObject({ hoveredWindow: null, selection: { rect: front } });
    session.pointerMove(at(2, 2));
    expect(session.view.hoveredWindow).toBeNull();
  });

  it('toggles the mode with Space and highlights without a new pointer move', async () => {
    const { session } = await started(beginEvent({ windows }));
    session.pointerMove(at(20, 10));
    expect(press(session, ' ').defaultPrevented).toBe(true);
    expect(session.view).toMatchObject({ mode: 'window', hoveredWindow: front });
    expect(press(session, ' ', { repeat: true }).defaultPrevented).toBe(true);
    expect(session.view.mode).toBe('window');
    press(session, ' ');
    expect(session.view).toMatchObject({ mode: 'area', hoveredWindow: null });
  });

  it('ignores Space during a drag, with a selection, in a text field and on a button', async () => {
    const { session } = await started(beginEvent({ windows }));
    session.pointerDown(at(10, 10));
    press(session, ' ');
    session.pointerMove(at(60, 40));
    press(session, ' ');
    session.pointerUp(at(60, 40));
    press(session, ' ');
    expect(session.view).toMatchObject({ mode: 'area', selection: { rect: selection } });
    press(session, 'Escape');
    for (const tag of ['textarea', 'input', 'button']) {
      const target = document.body.appendChild(document.createElement(tag));
      expect(press(session, ' ', {}, target).defaultPrevented, tag).toBe(false);
      expect(session.view.mode, tag).toBe('area');
    }
  });

  it('walks Escape through window mode, tool, selection and overlay', async () => {
    const { session, bridge } = await started(windowMode());
    click(session, [20, 10]);
    session.toggleTool('arrow');
    press(session, 'Escape');
    expect(session.view).toMatchObject({ mode: 'area', selection: { rect: front } });
    expect(session.view.snapshot.tool).toBe('arrow');
    press(session, 'Escape');
    expect(session.view.snapshot.tool).toBeNull();
    press(session, 'Escape');
    expect(session.view.selection.rect).toBeNull();
    expect(bridge.cancel).not.toHaveBeenCalled();
    press(session, 'Escape');
    expect(bridge.cancel).toHaveBeenCalledExactlyOnceWith(4);
  });

  it('edits text first when Escape is pressed in window mode', async () => {
    const { session } = await started(
      beginEvent({ mode: 'window', windows, toolState: { tool: 'text' } }),
    );
    click(session, [20, 10]);
    click(session, [25, 15]);
    const area = session.root.querySelector('textarea') as HTMLTextAreaElement;
    const escape = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true });
    area.addEventListener('keydown', (event) => session.keyDown(event), { once: true });
    area.dispatchEvent(escape);
    expect(session.root.querySelector('textarea')).toBeNull();
    expect(session.view).toMatchObject({ mode: 'window', selection: { rect: front } });
  });

  it('names the window as the source only while the selection equals it', async () => {
    const sourceAfter = async (change: (session: OverlaySession) => void) => {
      const { session, bridge } = await started(beginEvent({ windows }));
      click(session, [20, 10]);
      change(session);
      await session.finish('done');
      return bridge.finish.mock.calls[0]?.[0];
    };
    expect(await sourceAfter(() => undefined)).toMatchObject({ source: 'window', rect: front });
    expect(await sourceAfter((session) => press(session, 'ArrowRight'))).toMatchObject({
      source: 'area',
      rect: { ...front, x: 22 },
    });
    const movedBack = (session: OverlaySession): void => {
      press(session, 'ArrowRight');
      press(session, 'ArrowLeft');
    };
    expect(await sourceAfter(movedBack)).toMatchObject({ source: 'window' });
    const collapsed = (session: OverlaySession): void => drag(session, [40, 25], [10, 5]);
    expect(await sourceAfter(collapsed)).toMatchObject({ source: 'window', rect: front });
    const redrawn = (session: OverlaySession): void => {
      press(session, 'Escape');
      drag(session, [10, 5], [40, 25]);
    };
    expect(await sourceAfter(redrawn)).toMatchObject({ source: 'area', rect: front });
  });

  it('starts every capture in its own mode and forgets it at the end', async () => {
    const { session } = await started(windowMode());
    session.pointerMove(at(20, 10));
    session.captureEnded({ captureId: 4, reason: 'cancelled' });
    expect(session.view).toMatchObject({ mode: 'area', hoveredWindow: null });
    await session.begin(beginEvent({ captureId: 5, windows }));
    expect(session.view).toMatchObject({ mode: 'area', hoveredWindow: null });
  });
});

describe('text capture', () => {
  const textCapture = (over: Parameters<typeof beginEvent>[0] = {}) =>
    beginEvent({ intent: 'text', ...over });
  const otherMonitor = { ...beginEvent().monitor, id: 2 };
  const cleared = { phase: 'idle', rect: null };

  function pendingFinish(bridge: Awaited<ReturnType<typeof started>>['bridge']) {
    let settle: { resolve: (view: FinishOutcomeView) => void; reject: (error: unknown) => void } = {
      resolve: () => undefined,
      reject: () => undefined,
    };
    bridge.finish.mockImplementation(
      () => new Promise((resolve, reject) => (settle = { resolve, reject })),
    );
    return {
      resolve: (view: FinishOutcomeView) => settle.resolve(view),
      reject: (error: unknown) => settle.reject(error),
    };
  }

  async function reading() {
    const here = await withSelection(textCapture());
    const elsewhere = await started(textCapture({ monitor: otherMonitor }));
    const response = pendingFinish(here.bridge);
    press(here.session, 'Enter');
    await vi.waitFor(() => expect(here.bridge.finish).toHaveBeenCalledTimes(1));
    for (const { session } of [here, elsewhere]) session.captureReading({ captureId: 4 });
    return { here, elsewhere, response };
  }

  it('reads the selection on Enter and never draws a shape', async () => {
    const { session, bridge } = await started(textCapture({ toolState: { tool: 'pen' } }));
    press(session, 'Enter');
    expect(session.view).toMatchObject({ intent: 'text', snapshot: { tool: null } });
    drag(session, [10, 10], [60, 40]);
    press(session, 'r');
    drag(session, [35, 25], [40, 30]);
    expect(session.view.snapshot).toMatchObject({ tool: null, shapeCount: 0 });
    expect(session.view.selection.rect).toEqual({ ...selection, x: 30, y: 30 });
    expect(bridge.finish).not.toHaveBeenCalled();
    press(session, 'Enter');
    await vi.waitFor(() => expect(bridge.finish).toHaveBeenCalledTimes(1));
    expect(bridge.finish.mock.calls[0]?.[0]).toMatchObject({
      action: 'ocr',
      rect: { ...selection, x: 30, y: 30 },
    });
  });

  it('stops both pages while the text is read and keeps the selection on its own page', async () => {
    const { here, elsewhere } = await reading();
    expect(here.session.view).toMatchObject({ reading: 'here', selection: { rect: selection } });
    expect(elsewhere.session.view).toMatchObject({ reading: 'elsewhere', selection: cleared });
    for (const { session, bridge } of [here, elsewhere]) {
      const before = session.view;
      bridge.claim.mockClear();
      drag(session, [70, 50], [79, 59]);
      drag(session, [20, 20], [30, 30]);
      for (const key of ['ArrowRight', 'Enter', ' ', 'r', 'Delete']) press(session, key);
      session.toggleTool('rect');
      await session.finish('done');
      expect(session.view).toEqual(before);
      expect(bridge.claim).not.toHaveBeenCalled();
      expect(bridge.cancel).not.toHaveBeenCalled();
    }
    expect(here.bridge.finish).toHaveBeenCalledTimes(1);
    expect(elsewhere.bridge.finish).not.toHaveBeenCalled();
  });

  it.each(['here', 'elsewhere'] as const)('cancels once with Escape %s', async (page) => {
    const { session, bridge } = (await reading())[page];
    expect(press(session, 'Escape').defaultPrevented).toBe(true);
    expect(bridge.cancel).toHaveBeenCalledExactlyOnceWith(4);
    press(session, 'Escape');
    expect(bridge.cancel).toHaveBeenCalledTimes(1);
  });

  it('can be cancelled again with Escape after a cancel that failed', async () => {
    const { session, bridge } = (await reading()).here;
    bridge.cancel.mockRejectedValueOnce(new GlintError('internal', 'error.internal', {}));
    press(session, 'Escape');
    await vi.waitFor(() => expect(session.view.error?.code).toBe('internal'));
    press(session, 'Escape');
    expect(bridge.cancel).toHaveBeenCalledTimes(2);
  });

  it('ignores a selection claim that arrives after the reading began', async () => {
    const { here } = await reading();
    here.session.selectionClaimed({ captureId: 4, monitorId: 2 });
    expect(here.session.view).toMatchObject({ reading: 'here', selection: { rect: selection } });
  });

  it('keeps the sent selection when a new drag began before the reading', async () => {
    const { session, bridge } = await withSelection();
    pendingFinish(bridge);
    void session.finish('ocr');
    await vi.waitFor(() => expect(bridge.finish).toHaveBeenCalledTimes(1));
    session.pointerDown(at(70, 50));
    session.captureReading({ captureId: 4 });
    session.pointerMove(at(79, 59));
    expect(session.view).toMatchObject({
      reading: 'here',
      pointer: null,
      selection: { phase: 'selected', rect: selection },
    });
  });

  it('closes an open text field so that Escape reaches the reading', async () => {
    const { session } = await withSelection(beginEvent({ toolState: { tool: 'text' } }));
    drag(session, [20, 25], [20, 25]);
    expect(session.root.querySelector('textarea')).not.toBeNull();
    session.captureReading({ captureId: 4 });
    expect(session.root.querySelector('textarea')).toBeNull();
  });

  it('drops a half-drawn shape when the reading begins', async () => {
    const { session } = await withSelection(beginEvent({ toolState: { tool: 'rect' } }));
    const nodes = () => Konva.stages[0]?.find('Shape').length;
    const before = nodes();
    session.pointerDown(at(25, 20));
    session.pointerMove(at(45, 30));
    expect(nodes()).toBeGreaterThan(before ?? Number.NaN);
    session.captureReading({ captureId: 4 });
    expect(nodes()).toBe(before);
  });

  it('sends nothing when another page is read during the export', async () => {
    const { session, bridge } = await withSelection();
    const done = session.finish('done');
    session.captureReading({ captureId: 4 });
    await done;
    expect(bridge.finish).not.toHaveBeenCalled();
    expect(session.view).toMatchObject({ reading: 'elsewhere', selection: cleared });
  });

  it('stays inert when a capture begins that is already read', async () => {
    const { session, bridge } = makeSession();
    session.captureReading({ captureId: 4 });
    await session.begin(textCapture());
    drag(session, [10, 10], [60, 40]);
    expect(session.view).toMatchObject({ capture: null, selection: cleared });
    expect(frames.fetchFrame).not.toHaveBeenCalled();
    expect(bridge.painted).not.toHaveBeenCalled();
    await session.begin(textCapture({ captureId: 5 }));
    expect(bridge.painted).toHaveBeenCalledExactlyOnceWith(5, 1);
    expect(session.view.reading).toBeNull();
  });

  it('becomes inert when its claim tells that the capture is already read', async () => {
    const { session, bridge } = await started(textCapture());
    const inactive = new GlintError('capture-inactive', 'error.capture-inactive', {});
    bridge.claim.mockRejectedValueOnce(inactive);
    drag(session, [10, 10], [60, 40]);
    await vi.waitFor(() => expect(session.view.reading).toBe('elsewhere'));
    expect(session.view).toMatchObject({ selection: cleared, error: null });
  });

  it('keeps reading when the event belongs to another capture', async () => {
    const { session } = await withSelection(textCapture());
    session.captureReading({ captureId: 3 });
    expect(session.view).toMatchObject({ reading: null, selection: { rect: selection } });
  });

  it.each([
    'copied',
    'no-text',
    'too-large',
    'no-engine',
    'busy',
    'failed',
    'clipboard-failed',
    'timed-out',
    'cancelled',
  ] as const)('ends without an error when the answer is %s', async (status) => {
    const { here, response } = await reading();
    response.resolve({ kind: 'text', status, chars: 0 });
    await vi.waitFor(() => expect(here.session.view.capture).toBeNull());
    expect(here.session.view.error).toBeNull();
    expect(here.bridge.cancel).not.toHaveBeenCalled();
  });

  it('shows no error when the capture was already over', async () => {
    const { here, response } = await reading();
    response.reject(new GlintError('capture-inactive', 'error.capture-inactive', {}));
    await vi.waitFor(() => expect(here.bridge.report).toHaveBeenCalledTimes(1));
    expect(here.session.view).toMatchObject({ reading: 'here', error: null });
    expect(here.bridge.cancel).not.toHaveBeenCalled();
  });
});
