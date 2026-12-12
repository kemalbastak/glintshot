import { clearMocks } from '@tauri-apps/api/mocks';
import Konva from 'konva';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EditorSession } from '../../../src/windows/editor/session';
import {
  CANVAS,
  ORIGIN,
  TEXT_LABEL,
  dragOnImage,
  drawRect,
  editorView,
  imageFile,
  onImage,
  openEditor,
  stubShot,
  textArea,
  write,
} from '../../setup/editor';
import { installKonvaStub } from '../../setup/konva-stub';

let restoreKonva: () => void;

beforeEach(() => {
  restoreKonva = installKonvaStub();
  stubShot();
});

afterEach(() => {
  for (const stage of [...Konva.stages]) stage.destroy();
  document.body.replaceChildren();
  restoreKonva();
  vi.unstubAllGlobals();
  clearMocks();
});

const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));
const centre = { x: CANVAS.width / 2, y: CANVAS.height / 2 };

function press(
  session: EditorSession,
  key: string,
  over: KeyboardEventInit = {},
  target: Element = document.body,
): KeyboardEvent {
  const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...over });
  Object.defineProperty(event, 'target', { value: target });
  session.keyDown(event);
  return event;
}

function layers(): Konva.Layer[] {
  return Konva.stages.at(-1)?.getLayers() ?? [];
}

function drawn(): Konva.Rect {
  return layers()[0]?.find('Rect')[0] as Konva.Rect;
}

describe('zooming', () => {
  it('updates the view once per frame and shows the zoom', async () => {
    const { session } = await openEditor();
    const seen: number[] = [];
    session.subscribe((view) => seen.push(view.zoom));
    session.zoomIn();
    session.zoomIn();
    expect(seen).toEqual([]);
    await frame();
    expect(seen).toEqual([4]);
    for (const layer of layers()) expect(layer.scaleX()).toBe(4);
    session.zoomToFit();
    await frame();
    expect(layers()[0]?.position()).toEqual(ORIGIN);
  });

  it('stores the same image points at 400 % as at 100 %', async () => {
    const { session } = await openEditor();
    drawRect(session);
    const at100 = drawn().getAttrs();
    session.undo();
    session.zoomIn();
    session.zoomIn();
    await frame();
    const origin = layers()[0]?.position() ?? { x: 0, y: 0 };
    const at = (x: number, y: number) => ({
      ...onImage(0, 0),
      x: origin.x + x * 4,
      y: origin.y + y * 4,
    });
    session.pointerDown(at(20.25, 19.75));
    session.pointerUp(at(59.75, 50.25));
    const { x, y, width, height } = drawn().getAttrs();
    expect({ x, y, width, height }).toEqual({
      x: at100.x,
      y: at100.y,
      width: at100.width,
      height: at100.height,
    });
  });

  it('zooms with the wheel at the pointer and pans without the modifier', async () => {
    const { session } = await openEditor();
    session.wheel({ ...ORIGIN, deltaX: 0, deltaY: -10, deltaMode: 0, zooms: true });
    await frame();
    expect(session.view.zoom).toBeGreaterThan(1);
    expect(layers()[0]?.position()).toEqual(ORIGIN);
    session.wheel({ ...ORIGIN, deltaX: 10, deltaY: -6, deltaMode: 0, zooms: false });
    await frame();
    expect(layers()[0]?.position()).toEqual({ x: ORIGIN.x - 10, y: ORIGIN.y + 6 });
  });

  it('ends a text edit, while panning moves it along', async () => {
    const { session } = await openEditor();
    write(session, 'note');
    const area = textArea(session);
    const left = parseFloat(area.style.left);
    expect(parseFloat(area.style.fontSize)).toBe(36);
    session.wheel({ ...centre, deltaX: -12, deltaY: 0, deltaMode: 0, zooms: false });
    await frame();
    expect(parseFloat(area.style.left)).toBe(left + 12);
    session.zoomIn();
    expect(session.view.snapshot).toMatchObject({ editingText: null, shapeCount: 1 });
  });

  it('opens a named text field in the size of the zoom and in the current colour', async () => {
    const { session } = await openEditor();
    session.zoomIn();
    await frame();
    write(session, 'note');
    const area = textArea(session);
    expect(area.getAttribute('aria-label')).toBe(TEXT_LABEL);
    expect(area.style.pointerEvents).toBe('auto');
    expect(parseFloat(area.style.fontSize)).toBe(72);
    const before = area.style.color;
    session.setColor('#4C9AFF');
    expect(textArea(session)).toBe(area);
    expect(area.style.color).not.toBe(before);
    expect(area.style.caretColor).toBe(area.style.color);
  });

  it('reaches a shape from the same distance on the screen at every zoom', async () => {
    const { session } = await openEditor();
    drawRect(session);
    session.selectTool('select');
    session.zoomIn();
    session.zoomIn();
    await frame();
    const origin = layers()[0]?.position() ?? { x: 0, y: 0 };
    const tap = (x: number, y: number) => {
      const at = { ...onImage(0, 0), x: origin.x + x * 4, y: origin.y + y * 4 };
      session.pointerDown(at);
      session.pointerUp(at);
    };
    tap(14, 35);
    expect(session.view.snapshot.selected).toBeNull();
    tap(19, 35);
    expect(session.view.snapshot.selected).toBe(1);
  });

  it('follows the window size and its pixel density on whole device pixels', async () => {
    const { session } = await openEditor();
    session.resize({ width: 80, height: 240, pixelRatio: 1 });
    expect(session.view.zoom).toBe(0.5);
    expect(Konva.stages.at(-1)?.width()).toBe(80);
    for (const layer of layers()) expect(layer.getCanvas().getPixelRatio()).toBe(1);
    session.resize({ width: 161, height: 123, pixelRatio: 1 });
    expect(layers()[0]?.position()).toEqual({ x: 1, y: 2 });
  });
});

describe('panning', () => {
  it('drags the image with the middle button and draws nothing', async () => {
    const { session } = await openEditor();
    session.selectTool('rect');
    dragOnImage(session, [20, 20], [50, 35], { button: 1 });
    await frame();
    expect(layers()[0]?.position()).toEqual({ x: ORIGIN.x + 30, y: ORIGIN.y + 15 });
    expect(session.view.snapshot.shapeCount).toBe(0);
  });

  it('drags the image while Space is held', async () => {
    const { session } = await openEditor();
    session.selectTool('rect');
    expect(press(session, ' ').defaultPrevented).toBe(true);
    expect(session.root.style.cursor).toBe('grab');
    dragOnImage(session, [20, 20], [50, 35]);
    expect(session.view.snapshot.shapeCount).toBe(0);
    session.releaseSpace();
    dragOnImage(session, [20, 20], [50, 35]);
    expect(session.view.snapshot.shapeCount).toBe(1);
  });

  it('leaves Space to a text field and to a focused button', async () => {
    const { session } = await openEditor();
    for (const tag of ['textarea', 'input', 'button']) {
      const event = press(session, ' ', {}, document.createElement(tag));
      expect(event.defaultPrevented).toBe(false);
      expect(session.root.style.cursor).not.toBe('grab');
    }
  });
});

describe('drawing', () => {
  it('ignores a press beside the image for text and steps, and ends an open text', async () => {
    const { session } = await openEditor();
    session.selectTool('step');
    dragOnImage(session, [-20, 10], [-20, 10]);
    expect(session.view.snapshot.shapeCount).toBe(0);
    write(session, 'note');
    dragOnImage(session, [-20, 10], [-20, 10]);
    expect(session.view.snapshot).toMatchObject({ shapeCount: 1, editingText: null });
  });

  it('ignores the right button and drops a drag that is cancelled or ended with Esc', async () => {
    const { session } = await openEditor();
    session.selectTool('rect');
    dragOnImage(session, [20, 20], [60, 50], { button: 2 });
    expect(session.view.snapshot.shapeCount).toBe(0);
    for (const drop of [() => session.pointerCancel(), () => press(session, 'Escape')]) {
      session.pointerDown(onImage(20, 20));
      session.pointerMove(onImage(60, 50));
      expect(drawn()).toBeDefined();
      drop();
      expect(drawn()).toBeUndefined();
      session.pointerUp(onImage(60, 50));
      expect(session.view.snapshot).toMatchObject({ shapeCount: 0, tool: 'rect' });
    }
  });

  it('keeps the drag of the first pointer when another one is pressed', async () => {
    const { session } = await openEditor();
    session.selectTool('rect');
    session.pointerDown(onImage(20, 20));
    session.pointerMove(onImage(40, 40));
    session.pointerDown(onImage(90, 90));
    session.pointerDown(onImage(90, 90, { button: 1 }));
    session.pointerUp(onImage(60, 50));
    expect(drawn().getAttrs()).toMatchObject({ x: 20, y: 20, width: 40, height: 30 });
  });

  it('tells nobody about the moves of a drag', async () => {
    const { session } = await openEditor();
    session.selectTool('rect');
    session.pointerDown(onImage(20, 20));
    const listener = vi.fn();
    session.subscribe(listener);
    for (let x = 21; x < 60; x += 1) session.pointerMove(onImage(x, 50));
    expect(listener).not.toHaveBeenCalled();
    session.pointerUp(onImage(60, 50));
    expect(listener).toHaveBeenCalled();
  });

  it('shows the cursor of the tool, of a pan and of the crop handles', async () => {
    const { session } = await openEditor();
    const cursor = () => session.root.style.cursor;
    session.pointerMove(onImage(80, 60));
    expect(cursor()).toBe('default');
    session.selectTool('rect');
    session.pointerMove(onImage(80, 60));
    expect(cursor()).toBe('crosshair');
    session.pointerDown(onImage(80, 60, { button: 1 }));
    expect(cursor()).toBe('grabbing');
    session.pointerUp(onImage(80, 60, { button: 1 }));
    session.selectTool('crop');
    session.pointerMove(onImage(160, 120));
    expect(cursor()).toBe('nwse-resize');
  });

  it('deletes the selected shape and Esc only clears the selection', async () => {
    const { session, bridge } = await openEditor();
    drawRect(session);
    press(session, 'v');
    dragOnImage(session, [20, 35], [20, 35]);
    expect(session.view.snapshot.selected).toBe(1);
    press(session, 'Escape');
    expect(session.view.snapshot).toMatchObject({ selected: null, shapeCount: 1 });
    press(session, 'Escape');
    expect(bridge.close).not.toHaveBeenCalled();
    dragOnImage(session, [20, 35], [20, 35]);
    press(session, 'Delete');
    expect(session.view.snapshot.shapeCount).toBe(0);
  });
});

describe('tool memory', () => {
  it('remembers the chosen tool and style, never image or crop', async () => {
    const { session, bridge } = await openEditor();
    session.setColor('#4C9AFF');
    expect(bridge.rememberTool).toHaveBeenLastCalledWith({
      tool: null,
      color: '#4C9AFF',
      stroke: 'medium',
    });
    session.selectTool('pen');
    session.selectTool('crop');
    await session.insertFile(imageFile());
    expect(bridge.rememberTool).toHaveBeenCalledTimes(2);
    expect(bridge.rememberTool.mock.lastCall?.[0].tool).toBe('pen');
  });

  it('is left alone when the settings turn it off', async () => {
    const { session, bridge } = await openEditor(
      editorView({ tools: { rememberLastTool: false } }),
    );
    session.selectTool('pen');
    expect(bridge.rememberTool).not.toHaveBeenCalled();
  });
});

describe('cropping', () => {
  it('shows the live size, applies with Enter and returns to the last tool', async () => {
    const { session } = await openEditor();
    session.selectTool('rect');
    press(session, 'c');
    expect(session.view.crop).toMatchObject({ box: { width: 160, height: 120 }, tooSmall: false });
    session.pointerDown(onImage(40, 30));
    session.pointerMove(onImage(100, 70));
    press(session, 'c');
    expect(session.view.crop?.box).toEqual({ x: 40, y: 30, width: 60, height: 40 });
    session.pointerUp(onImage(120, 90));
    press(session, 'Enter');
    expect(session.view).toMatchObject({
      crop: null,
      size: { width: 80, height: 60 },
      snapshot: { tool: 'rect', canUndo: true },
    });
    expect(layers()[0]?.position()).toEqual({ x: 120, y: 90 });
    session.undo();
    expect(session.view.size).toEqual({ width: 160, height: 120 });
    expect(layers()[0]?.position()).toEqual(ORIGIN);
  });

  it('is cancelled with Esc and by another tool, without a change', async () => {
    const { session, bridge } = await openEditor();
    for (const leave of [
      () => press(session, 'Escape'),
      () => session.cancelCrop(),
      () => session.selectTool('select'),
    ]) {
      session.selectTool('crop');
      dragOnImage(session, [40, 30], [100, 70]);
      leave();
      expect(session.view).toMatchObject({ crop: null, size: { width: 160 } });
      expect(session.view.snapshot.tool).toBe('select');
    }
    expect(bridge.dirty).not.toHaveBeenCalled();
  });

  it('is drawn over the image only while the tool is active', async () => {
    const { session } = await openEditor();
    const chrome = () => layers()[1]?.getChildren().length;
    expect(chrome()).toBe(0);
    session.selectTool('crop');
    expect(chrome()).toBeGreaterThan(0);
    session.cancelCrop();
    expect(chrome()).toBe(0);
  });

  it('starts at the edge of the image when the drag starts beside it', async () => {
    const { session } = await openEditor();
    session.selectTool('crop');
    dragOnImage(session, [90, 70], [150, 110]);
    dragOnImage(session, [-70, -50], [30, 20]);
    expect(session.view.crop?.box).toEqual({ x: 0, y: 0, width: 30, height: 20 });
  });

  it('keeps its rectangle when a drag is cancelled', async () => {
    const { session } = await openEditor();
    session.selectTool('crop');
    dragOnImage(session, [40, 30], [100, 70]);
    session.pointerDown(onImage(120, 100));
    session.pointerMove(onImage(150, 110));
    session.pointerCancel();
    expect(session.view.crop?.box).toEqual({ x: 40, y: 30, width: 60, height: 40 });
  });

  it('starts anew when undo brings back another image size', async () => {
    const { session } = await openEditor();
    session.selectTool('crop');
    dragOnImage(session, [40, 30], [120, 90]);
    session.applyCrop();
    session.selectTool('crop');
    expect(session.view.crop?.box).toEqual({ x: 0, y: 0, width: 80, height: 60 });
    session.undo();
    expect(session.view.crop?.box).toEqual({ x: 0, y: 0, width: 160, height: 120 });
  });

  it('refuses a rectangle under 8 x 8 px', async () => {
    const { session } = await openEditor();
    session.selectTool('crop');
    dragOnImage(session, [40, 30], [47, 70]);
    expect(session.view.crop?.tooSmall).toBe(true);
    session.applyCrop();
    expect(session.view).toMatchObject({ crop: { tooSmall: true }, size: { width: 160 } });
  });

  it('exports only the cropped part', async () => {
    const { session, bridge } = await openEditor();
    session.selectTool('crop');
    dragOnImage(session, [40, 30], [120, 90]);
    session.applyCrop();
    await session.exportImage('save');
    expect(bridge.exportImage.mock.calls[0]?.[0]).toMatchObject({ width: 80, height: 60 });
  });
});

describe('editor shortcuts', () => {
  it('run once while the key is held, except undo, redo and zoom', async () => {
    const { session, bridge } = await openEditor();
    expect(press(session, 's', { metaKey: true, repeat: true }).defaultPrevented).toBe(true);
    expect(press(session, 'w', { metaKey: true, repeat: true }).defaultPrevented).toBe(true);
    expect(session.view.exporting).toBe(false);
    expect(bridge.close).not.toHaveBeenCalled();
    drawRect(session);
    drawRect(session);
    press(session, 'z', { metaKey: true });
    press(session, 'z', { metaKey: true, repeat: true });
    expect(session.view.snapshot.shapeCount).toBe(0);
  });

  it('wait for the end of an input method', async () => {
    const { session } = await openEditor();
    expect(press(session, 'r', { isComposing: true }).defaultPrevented).toBe(false);
    expect(session.view.snapshot.tool).toBe('select');
  });

  it('map to the export actions', async () => {
    const { session, bridge } = await openEditor();
    const actions = () => bridge.exportImage.mock.calls.map(([meta]) => meta.action);
    for (const [key, over] of [
      ['c', {}],
      ['s', {}],
      ['S', { shiftKey: true }],
    ] as const) {
      press(session, key, { metaKey: true, ...over });
      await vi.waitFor(() => expect(session.view.exporting).toBe(false));
    }
    expect(actions()).toEqual(['copy', 'save', 'saveAs']);
  });
});
