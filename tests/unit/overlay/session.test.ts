import { clearMocks } from '@tauri-apps/api/mocks';
import Konva from 'konva';
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { GlintError } from '../../../src/ipc/errors';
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

  it('cancels the overlay on a click without a drag', async () => {
    const { session, bridge } = await started();
    session.pointerDown(at(10, 10));
    session.pointerUp(at(10, 10));
    expect(bridge.cancel).toHaveBeenCalledExactlyOnceWith(4);
  });

  it('draws with an active tool, resizes on a handle and moves without a tool', async () => {
    const { session } = await withSelection(beginEvent({ toolState: { tool: 'rect' } }));
    drag(session, [35, 25], [45, 30]);
    expect(session.view.snapshot.shapeCount).toBe(1);
    expect(session.view.selection.rect).toEqual(selection);
    drag(session, [60, 40], [70, 50]);
    expect(session.view.selection.rect).toEqual({ ...selection, width: 120, height: 80 });
    session.toggleTool('rect');
    drag(session, [20, 20], [25, 20]);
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
    expect(meta).toEqual({ capture: 4, monitor: 1, width: 100, height: 60, action: 'done' });
    expect(rgba).toHaveLength(100 * 60 * 4);
    expect(exportMs).toBeGreaterThanOrEqual(0);
  });

  it('exports at logical size when the retina setting is off', async () => {
    const { session, bridge } = await withSelection(
      beginEvent({ toolState: { saveRetina2x: false } }),
    );
    await session.finish('save');
    expect(bridge.finish.mock.calls[0]?.[0]).toMatchObject({ width: 50, height: 30 });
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
      return Promise.resolve({ shotId: 1 });
    });
    await session.finish('done');
    expect(exportedShapes).toBe(1);
    expect(session.root.querySelector('textarea')).toBeNull();
    expect(bridge.finish).toHaveBeenCalledTimes(1);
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
    session.captureEnded({ captureId: 4, reason: 'displayChanged' });
    expect(frames.close).toHaveBeenCalledTimes(1);
    expect(session.view.capture).toBeNull();
    expect(session.view.selection.rect).toBeNull();
    expect(session.root.querySelector('canvas')).toBeNull();
    expect(Konva.stages).toHaveLength(0);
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
