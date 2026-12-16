import { clearMocks } from '@tauri-apps/api/mocks';
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils';
import Konva from 'konva';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createAppI18n } from '../../../src/i18n';
import type { EditorExportView } from '../../../src/ipc/types';
import EditorApp from '../../../src/windows/editor/EditorApp.vue';
import EditorToolbar from '../../../src/windows/editor/components/EditorToolbar.vue';
import { accessibleName, missingAccessibleNames } from '../../setup/a11y';
import {
  ORIGIN,
  dragOnImage,
  drawRect,
  failure,
  imageFile,
  makeEditor,
  savedAs,
  stubShot,
  write,
} from '../../setup/editor';
import { installKonvaStub } from '../../setup/konva-stub';

let restoreKonva: () => void;

enableAutoUnmount(afterEach);

beforeEach(() => {
  restoreKonva = installKonvaStub();
  stubShot();
  HTMLElement.prototype.setPointerCapture = vi.fn();
});

afterEach(() => {
  for (const stage of [...Konva.stages]) stage.destroy();
  document.body.replaceChildren();
  restoreKonva();
  vi.unstubAllGlobals();
  clearMocks();
});

async function editor(
  prepare: (made: ReturnType<typeof makeEditor>) => void = () => undefined,
  opens = true,
) {
  const made = makeEditor();
  prepare(made);
  const wrapper = mount(EditorApp, {
    props: { session: made.session },
    global: { plugins: [createAppI18n('en')] },
    attachTo: document.body,
  });
  const started = made.session.start();
  if (opens) await started;
  await flushPromises();
  const canvas = () => wrapper.get('[aria-label="Image"]');
  const pointer = (type: string, clientX: number, clientY: number) =>
    canvas().trigger(type, { clientX, clientY, button: 0, pointerId: 3 });
  return { ...made, wrapper, canvas, pointer };
}

function dragEvent(type: string, files: File[], types: string[] = ['Files']): Event {
  const event = new Event(type, { bubbles: true, cancelable: true });
  return Object.assign(event, { dataTransfer: { files, types, dropEffect: 'none' } });
}

function pasteEvent(files: File[]): Event {
  const event = new Event('paste', { bubbles: true, cancelable: true });
  const items = files.map((file) => ({ kind: 'file', type: file.type, getAsFile: () => file }));
  return Object.assign(event, { clipboardData: { files, items } });
}

const textFile = () => new File(['text'], 'notes.txt', { type: 'text/plain' });

function key(target: EventTarget, name: string, over: KeyboardEventInit = {}): KeyboardEvent {
  const event = new KeyboardEvent('keydown', {
    key: name,
    bubbles: true,
    cancelable: true,
    ...over,
  });
  target.dispatchEvent(event);
  return event;
}

describe('editor window', () => {
  it('connects the toolbar, the canvas and the bottom bar to the session', async () => {
    const { wrapper, session, bridge, pointer } = await editor();
    const click = (name: string) => wrapper.get(`[aria-label="${name}"]`).trigger('click');
    await click('Rectangle');
    await click('Red');
    await wrapper.get('.toolbar input[type="range"]').setValue('12');
    await pointer('pointerdown', ORIGIN.x + 10, ORIGIN.y + 10);
    await pointer('pointermove', ORIGIN.x + 40, ORIGIN.y + 40);
    await pointer('pointerup', ORIGIN.x + 40, ORIGIN.y + 40);
    expect(session.view.snapshot).toMatchObject({
      tool: 'rect',
      style: { color: '#FF5A5F', stroke: 12 },
      shapeCount: 1,
    });
    await click('Undo');
    expect(session.view.snapshot.shapeCount).toBe(0);
    await click('Redo');
    await wrapper.get('.btn--primary').trigger('click');
    await flushPromises();
    expect(bridge.exportImage.mock.calls[0]?.[0]).toMatchObject({ action: 'save', revision: 3 });
    await vi.waitFor(() => expect(wrapper.text()).toContain('Saved: Shot.png'));
    await click('Dismiss');
    expect(wrapper.text()).not.toContain('Saved: Shot.png');
  });

  it('switches the style of the selected arrow and back', async () => {
    const { wrapper, session, bridge, pointer } = await editor();
    const click = (name: string) => wrapper.get(`[aria-label="${name}"]`).trigger('click');
    const pressed = () =>
      wrapper
        .findAll('[aria-label="Arrow style"] [aria-pressed="true"]')
        .map((button) => button.attributes('aria-label'));
    await click('Arrow');
    await pointer('pointerdown', ORIGIN.x + 10, ORIGIN.y + 60);
    await pointer('pointermove', ORIGIN.x + 90, ORIGIN.y + 60);
    await pointer('pointerup', ORIGIN.x + 90, ORIGIN.y + 60);
    await click('Select');
    expect(pressed()).toEqual([]);
    await pointer('pointerdown', ORIGIN.x + 89, ORIGIN.y + 60);
    await pointer('pointerup', ORIGIN.x + 89, ORIGIN.y + 60);
    expect(pressed()).toEqual(['Curved']);
    const reported = bridge.dirty.mock.calls.length;
    for (const style of ['Straight', 'Double-headed', 'Curved']) {
      await click(style);
      expect(pressed()).toEqual([style]);
    }
    expect(session.view.snapshot.style.arrowStyle).toBe('curved');
    await click('Undo');
    expect(pressed()).toEqual(['Double-headed']);
    await vi.waitFor(() => expect(bridge.dirty.mock.calls.length).toBeGreaterThan(reported));
  });

  it('a thickness drag repaints the selected shape and Escape takes it back', async () => {
    const { wrapper, session, pointer } = await editor();
    const click = (name: string) => wrapper.get(`[aria-label="${name}"]`).trigger('click');
    await click('Line');
    await pointer('pointerdown', ORIGIN.x + 10, ORIGIN.y + 60);
    await pointer('pointermove', ORIGIN.x + 90, ORIGIN.y + 60);
    await pointer('pointerup', ORIGIN.x + 90, ORIGIN.y + 60);
    await click('Select');
    await pointer('pointerdown', ORIGIN.x + 50, ORIGIN.y + 60);
    await pointer('pointerup', ORIGIN.x + 50, ORIGIN.y + 60);
    const slider = wrapper.get<HTMLInputElement>('.toolbar input[type="range"]');
    const line = () => Konva.stages[0]?.findOne<Konva.Line>('Line')?.strokeWidth();
    const before = line();
    slider.element.value = '30';
    await slider.trigger('input');
    expect([before, line()]).toEqual([8, 60]);
    key(slider.element, 'Escape');
    await wrapper.vm.$nextTick();
    expect(line()).toBe(8);
    await slider.trigger('change');
    expect(line()).toBe(8);
    expect(session.view.snapshot).toMatchObject({ selected: null, style: { stroke: 30 } });
  });

  it('names every control and walks from the tools over the image to the actions', async () => {
    const { wrapper, session } = await editor();
    session.selectTool('crop');
    await wrapper.vm.$nextTick();
    const root = wrapper.element as Element;
    expect(missingAccessibleNames(root)).toEqual([]);
    const stops = [...root.querySelectorAll<HTMLElement>('button:not(:disabled), [tabindex]')]
      .filter((node) => node.tabIndex === 0 && !(node as HTMLButtonElement).disabled)
      .map(accessibleName);
    expect(stops[0]).toBe('Select');
    const tail = stops.slice(stops.indexOf('Thickness') + 1);
    expect(tail).toEqual([
      ...['Image', 'Cancel', 'Apply', 'Zoom out', 'Fit to window', 'Zoom in'],
      ...['Copy ⌘C', 'Save as… ⇧⌘S', 'Save ⌘S'],
    ]);
    expect(root.querySelectorAll('[tabindex]:not([tabindex="0"])')).toHaveLength(0);
  });

  it('shows the crop bar only while cropping', async () => {
    const { wrapper, session } = await editor();
    expect(wrapper.text()).not.toContain('Apply');
    session.selectTool('crop');
    await wrapper.vm.$nextTick();
    expect(wrapper.text()).toContain('160 × 120 px');
    key(window, 'Escape');
    await wrapper.vm.$nextTick();
    expect(wrapper.text()).not.toContain('Apply');
  });

  it('connects the zoom and crop buttons to the session', async () => {
    const { wrapper, session } = await editor();
    const click = (name: string) =>
      wrapper
        .findAll('button')
        .find(({ element }) => accessibleName(element) === name)
        ?.trigger('click');
    await click('Zoom in');
    await vi.waitFor(() => expect(wrapper.text()).toContain('200%'));
    await click('Zoom out');
    await click('Zoom out');
    await vi.waitFor(() => expect(wrapper.text()).toContain('50%'));
    await click('Fit to window');
    await vi.waitFor(() => expect(wrapper.text()).toContain('100%'));
    for (const [button, width] of [
      ['Cancel', 160],
      ['Apply', 60],
    ] as const) {
      session.selectTool('crop');
      dragOnImage(session, [40, 30], [100, 70]);
      await wrapper.vm.$nextTick();
      await click(button);
      expect(session.view).toMatchObject({ crop: null, size: { width } });
    }
  });

  it('offers no export before the image is there and while another one runs', async () => {
    const { wrapper, session, bridge } = await editor((made) => {
      made.bridge.open.mockReturnValueOnce(new Promise(() => undefined));
    }, false);
    const blocked = () => wrapper.findAll('.bottom-bar button:disabled').length;
    expect(session.view.phase).toBe('loading');
    expect(blocked()).toBe(3);
    const ready = await editor();
    const running = () => ready.wrapper.findAll('.bottom-bar button:disabled').length;
    expect(running()).toBe(0);
    let finish: (view: EditorExportView) => void = () => undefined;
    ready.bridge.exportImage.mockReturnValueOnce(new Promise((resolve) => (finish = resolve)));
    const saved = ready.session.exportImage('save');
    await ready.wrapper.vm.$nextTick();
    expect(running()).toBe(3);
    finish(savedAs('New.png'));
    await saved;
    await ready.wrapper.vm.$nextTick();
    expect(running()).toBe(0);
    expect(bridge.exportImage).not.toHaveBeenCalled();
  });

  it('keeps the focus where it is when a control is pressed, except in a field', async () => {
    const { wrapper, session } = await editor();
    write(session, 'note');
    const press = (target: Element): boolean => {
      const event = new MouseEvent('mousedown', { bubbles: true, cancelable: true });
      target.dispatchEvent(event);
      return event.defaultPrevented;
    };
    expect(press(wrapper.get('[aria-label="Red"]').element)).toBe(true);
    expect(press(session.root.querySelector('textarea') as Element)).toBe(false);
    expect(press(wrapper.get('input[type="range"]').element)).toBe(false);
  });

  it('the stroke slider keeps its own keys and leaves the shortcuts to the editor', async () => {
    const { wrapper, session } = await editor();
    const slider = wrapper.get<HTMLInputElement>('.toolbar input[type="range"]').element;
    slider.focus();
    for (const name of ['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Home', 'End']) {
      expect(key(slider, name).defaultPrevented, name).toBe(false);
    }
    expect(document.activeElement).toBe(slider);
    key(slider, 'r');
    expect(session.view.snapshot.tool).toBe('rect');
  });

  it('follows the size of the window and the pixel density of its display', async () => {
    const queries: EventTarget[] = [];
    vi.stubGlobal('matchMedia', () => {
      queries.push(new EventTarget());
      return queries.at(-1);
    });
    const { wrapper, session, canvas } = await editor();
    Object.defineProperties(canvas().element, {
      clientWidth: { value: 400 },
      clientHeight: { value: 300 },
    });
    const resize = vi.spyOn(session, 'resize');
    for (const pixelRatio of [1.5, 3]) {
      vi.stubGlobal('devicePixelRatio', pixelRatio);
      queries.at(-1)?.dispatchEvent(new Event('change'));
      expect(resize).toHaveBeenLastCalledWith({ width: 400, height: 300, pixelRatio });
    }
    vi.stubGlobal('innerWidth', 777);
    window.dispatchEvent(new Event('resize'));
    await wrapper.vm.$nextTick();
    expect(wrapper.getComponent(EditorToolbar).props('windowBox')).toMatchObject({ width: 777 });
  });

  it('shows why the image did not open, with a way to close', async () => {
    const { wrapper, bridge } = await editor((made) => {
      made.bridge.open.mockRejectedValueOnce(failure('not-found'));
    });
    expect(wrapper.get('[role="alert"]').text()).toContain('This item is no longer available.');
    expect(wrapper.find('[role="toolbar"]').exists()).toBe(false);
    const buttons = wrapper.findAll('button');
    expect(buttons.map((button) => button.text())).toEqual(['Close']);
    await buttons[0]?.trigger('click');
    expect(bridge.close).toHaveBeenCalledTimes(1);
  });
});

describe('editor window keys', () => {
  it('reach the session from the window but not twice', async () => {
    const { session } = await editor();
    drawRect(session);
    drawRect(session);
    key(document.body, 'z', { metaKey: true });
    expect(session.view.snapshot.shapeCount).toBe(1);
    key(document.body, 'a');
    expect(session.view.snapshot.tool).toBe('arrow');
  });

  it('save and close from an open text, whose other keys stay with it', async () => {
    const { session, bridge } = await editor();
    write(session, 'note');
    const area = session.root.querySelector('textarea') as HTMLTextAreaElement;
    expect(key(area, 'z', { metaKey: true }).defaultPrevented).toBe(false);
    expect(key(area, ' ').defaultPrevented).toBe(false);
    expect(session.view.snapshot.editingText).not.toBeNull();
    expect(key(area, 's', { metaKey: true }).defaultPrevented).toBe(true);
    await vi.waitFor(() => expect(bridge.exportImage).toHaveBeenCalledTimes(1));
    expect(session.view.snapshot).toMatchObject({ editingText: null, shapeCount: 1 });
  });

  it('stop panning when Space is released or the window loses the focus', async () => {
    const { session } = await editor();
    for (const end of [new KeyboardEvent('keyup', { key: ' ' }), new Event('blur')]) {
      key(document.body, ' ');
      expect(session.root.style.cursor).toBe('grab');
      window.dispatchEvent(end);
      expect(session.root.style.cursor).not.toBe('grab');
    }
  });

  it('are released when the window goes away', async () => {
    const { wrapper, session } = await editor();
    wrapper.unmount();
    expect(key(document.body, 'a').defaultPrevented).toBe(false);
    expect(session.view.snapshot.tool).toBe('select');
  });
});

describe('editor window pointer input', () => {
  const at = { clientX: 110, clientY: 96 };

  async function placed() {
    const made = await editor();
    const element = made.canvas().element as HTMLElement;
    element.getBoundingClientRect = () => new DOMRect(10, 56, 320, 240);
    const send = (type: string, over: object = {}): Event => {
      const event = Object.assign(new Event(type, { bubbles: true, cancelable: true }), at, over);
      element.dispatchEvent(event);
      return event;
    };
    return { ...made, element, send };
  }

  it('counts from the corner of the canvas and keeps a drag that leaves it', async () => {
    const { session, pointer } = await placed();
    const down = vi.spyOn(session, 'pointerDown');
    await pointer('pointerdown', at.clientX, at.clientY);
    expect(down).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ x: 100, y: 40 }));
    expect(HTMLElement.prototype.setPointerCapture).toHaveBeenCalledExactlyOnceWith(3);
  });

  it('drops the drag that the system takes away', async () => {
    const { session, pointer } = await placed();
    session.selectTool('rect');
    await pointer('pointerdown', at.clientX, at.clientY);
    await pointer('pointercancel', 0, 0);
    await pointer('pointerup', at.clientX + 40, at.clientY + 40);
    expect(session.view.snapshot.shapeCount).toBe(0);
  });

  it('leaves a press into an open text to the text', async () => {
    const { session } = await placed();
    write(session, 'note');
    const area = session.root.querySelector('textarea') as HTMLTextAreaElement;
    const press = new Event('pointerdown', { bubbles: true, cancelable: true });
    area.dispatchEvent(Object.assign(press, at, { button: 0, pointerId: 3 }));
    expect(session.root.querySelector('textarea')).toBe(area);
    expect(session.view.snapshot.shapeCount).toBe(0);
  });

  it('zooms with Ctrl or Cmd and the wheel, and never scrolls or zooms the page', async () => {
    const { session, send } = await placed();
    const wheel = vi.spyOn(session, 'wheel');
    const turn = { deltaX: 1, deltaY: 2, deltaMode: 0, ctrlKey: false, metaKey: false };
    for (const [over, zooms] of [
      [{}, false],
      [{ ctrlKey: true }, true],
      [{ metaKey: true }, true],
    ] as const) {
      expect(send('wheel', { ...turn, ...over }).defaultPrevented).toBe(true);
      expect(wheel).toHaveBeenLastCalledWith({
        ...{ x: 100, y: 40, deltaX: 1, deltaY: 2, deltaMode: 0 },
        zooms,
      });
    }
  });

  it('follows a pinch by its change and ignores the wheel events that come with it', async () => {
    const { session, send } = await placed();
    const pinch = vi.spyOn(session, 'pinch');
    const wheel = vi.spyOn(session, 'wheel');
    const zooming = { deltaX: 0, deltaY: 2, deltaMode: 0, ctrlKey: true, metaKey: false };
    send('gesturechange', { scale: 3 });
    expect(pinch).not.toHaveBeenCalled();
    expect(send('gesturestart', { scale: 1 }).defaultPrevented).toBe(true);
    for (const scale of [2, 3, 0]) {
      expect(send('gesturechange', { scale }).defaultPrevented).toBe(true);
    }
    expect(pinch.mock.calls).toEqual([
      [2, { x: 100, y: 40 }],
      [1.5, { x: 100, y: 40 }],
    ]);
    send('wheel', zooming);
    expect(wheel).not.toHaveBeenCalled();
    expect(send('gestureend', { scale: 3 }).defaultPrevented).toBe(true);
    send('wheel', zooming);
    expect(wheel).toHaveBeenCalledTimes(1);
  });
});

describe('editor window drop and paste', () => {
  it('takes no paste after the window went away', async () => {
    const { wrapper, session } = await editor();
    const insert = vi.spyOn(session, 'insertFile');
    wrapper.unmount();
    document.body.dispatchEvent(pasteEvent([imageFile()]));
    expect(insert).not.toHaveBeenCalled();
  });

  it('inserts the first image of a drop on the canvas and shows where to drop', async () => {
    const { wrapper, session, canvas } = await editor();
    const hint = () => wrapper.text().includes('Drop an image to insert it');
    const over = dragEvent('dragover', []);
    canvas().element.dispatchEvent(over);
    await wrapper.vm.$nextTick();
    expect(over.defaultPrevented).toBe(true);
    expect(hint()).toBe(true);
    const drop = dragEvent('drop', [textFile(), imageFile(), imageFile()]);
    canvas().element.dispatchEvent(drop);
    await vi.waitFor(() => expect(session.view.snapshot.shapeCount).toBe(1));
    expect(drop.defaultPrevented).toBe(true);
    expect(hint()).toBe(false);
  });

  it('shows no hint for dragged text and hides it when the drag leaves', async () => {
    const { wrapper, canvas } = await editor();
    canvas().element.dispatchEvent(dragEvent('dragover', [], ['text/plain']));
    await wrapper.vm.$nextTick();
    expect(wrapper.find('[data-test="drop-hint"]').exists()).toBe(false);
    canvas().element.dispatchEvent(dragEvent('dragover', []));
    await wrapper.vm.$nextTick();
    await wrapper.get('[data-test="drop-hint"]').trigger('dragleave');
    expect(wrapper.find('[data-test="drop-hint"]').exists()).toBe(false);
  });

  it('ignores a drop outside the canvas', async () => {
    const { wrapper, session } = await editor();
    const insert = vi.spyOn(session, 'insertFile');
    wrapper.get('[role="toolbar"]').element.dispatchEvent(dragEvent('drop', [imageFile()]));
    await flushPromises();
    expect(insert).not.toHaveBeenCalled();
    expect(session.view).toMatchObject({ notice: null, snapshot: { shapeCount: 0 } });
  });

  it('refuses a dropped file that is not an image and keeps the document', async () => {
    const { wrapper, session, canvas } = await editor();
    canvas().element.dispatchEvent(dragEvent('drop', [textFile()]));
    await flushPromises();
    expect(wrapper.get('[role="alert"]').text()).toContain("This image can't be inserted.");
    expect(session.view.snapshot.shapeCount).toBe(0);
    canvas().element.dispatchEvent(dragEvent('drop', [], ['text/plain']));
    expect(session.view.snapshot.shapeCount).toBe(0);
  });

  it('inserts a pasted image, but leaves a paste into a text field alone', async () => {
    const { session } = await editor();
    const paste = pasteEvent([imageFile()]);
    document.body.dispatchEvent(paste);
    await vi.waitFor(() => expect(session.view.snapshot.shapeCount).toBe(1));
    expect(paste.defaultPrevented).toBe(true);
    write(session, 'note');
    const area = session.root.querySelector('textarea') as HTMLTextAreaElement;
    const intoText = pasteEvent([imageFile()]);
    area.dispatchEvent(intoText);
    const text = pasteEvent([textFile()]);
    document.body.dispatchEvent(text);
    await flushPromises();
    expect([intoText.defaultPrevented, text.defaultPrevented]).toEqual([false, false]);
    expect(session.view.snapshot).toMatchObject({ shapeCount: 1 });
    expect(session.view.notice).toBeNull();
  });
});
