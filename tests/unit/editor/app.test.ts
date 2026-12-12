import { clearMocks } from '@tauri-apps/api/mocks';
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils';
import Konva from 'konva';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createAppI18n } from '../../../src/i18n';
import EditorApp from '../../../src/windows/editor/EditorApp.vue';
import { accessibleName, missingAccessibleNames } from '../../setup/a11y';
import {
  ORIGIN,
  drawRect,
  failure,
  imageFile,
  makeEditor,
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

async function editor(prepare: (made: ReturnType<typeof makeEditor>) => void = () => undefined) {
  const made = makeEditor();
  prepare(made);
  const wrapper = mount(EditorApp, {
    props: { session: made.session },
    global: { plugins: [createAppI18n('en')] },
    attachTo: document.body,
  });
  await made.session.start();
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
    await click('Thick');
    await pointer('pointerdown', ORIGIN.x + 10, ORIGIN.y + 10);
    await pointer('pointermove', ORIGIN.x + 40, ORIGIN.y + 40);
    await pointer('pointerup', ORIGIN.x + 40, ORIGIN.y + 40);
    expect(session.view.snapshot).toMatchObject({
      tool: 'rect',
      style: { color: '#FF5A5F', stroke: 'thick' },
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
    const tail = stops.slice(stops.indexOf('Thick') + 1);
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

describe('editor window drop and paste', () => {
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
