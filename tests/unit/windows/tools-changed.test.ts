import { clearMocks } from '@tauri-apps/api/mocks';
import Konva from 'konva';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { KonvaRenderer } from '../../../src/annotation';
import type { EditorView, ToolDefaultsView } from '../../../src/ipc/types';
import { connectEditorEvents } from '../../../src/windows/editor/session';
import { connectOverlayEvents } from '../../../src/windows/overlay/session';
import {
  dragOnImage,
  drawRect,
  editorView,
  makeEditor,
  openEditor,
  stubShot,
  textArea,
  write,
} from '../../setup/editor';
import { installKonvaStub } from '../../setup/konva-stub';
import { beginEvent, makeSession, stubFrames } from '../../setup/overlay';
import { routeTauriEvents } from '../../setup/tauri-events';

const { tools } = editorView();

const changed = (over: Partial<ToolDefaultsView> = {}): ToolDefaultsView => ({
  ...tools,
  ...over,
});
const keys = (over: Partial<ToolDefaultsView['toolKeys']>) => ({ ...tools.toolKeys, ...over });
const at = (clientX: number, clientY: number) => ({
  clientX,
  clientY,
  shiftKey: false,
  altKey: false,
  metaKey: false,
  ctrlKey: false,
});
const letter = (key: string) => new KeyboardEvent('keydown', { key, cancelable: true });

let restoreKonva: () => void;

beforeEach(() => {
  restoreKonva = installKonvaStub();
});

afterEach(() => {
  for (const stage of [...Konva.stages]) stage.destroy();
  document.body.replaceChildren();
  restoreKonva();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  clearMocks();
});

describe('tool settings that change during a capture', () => {
  async function capturing(toolState: Partial<ToolDefaultsView> = {}) {
    stubFrames();
    const made = makeSession();
    await made.session.begin(beginEvent({ toolState }));
    made.session.pointerDown(at(5, 5));
    made.session.pointerMove(at(75, 55));
    made.session.pointerUp(at(75, 55));
    return made;
  }

  it('arrive through the event of the overlay', async () => {
    stubFrames();
    const { session } = makeSession();
    const route = routeTauriEvents('overlay-1');
    const disconnect = await connectOverlayEvents(session, 1);
    route.emitTo('overlay-1', 'tools:changed', changed());
    await session.begin(beginEvent());
    route.emitTo('overlay-1', 'tools:changed', changed({ toolKeys: keys({ rect: 'Q' }) }));
    session.pointerDown(at(5, 5));
    session.pointerMove(at(75, 55));
    session.pointerUp(at(75, 55));
    session.keyDown(letter('q'));
    expect(session.view.snapshot.tool).toBe('rect');
    disconnect();
    await vi.waitFor(() => expect(route.listening('tools:changed')).toBe(false));
  });

  it('a new key replaces the old one and stays text inside a text', async () => {
    const { session } = await capturing();
    session.toolsChanged(changed({ toolKeys: keys({ rect: 'Q' }) }));
    session.keyDown(letter('r'));
    expect(session.view.snapshot.tool).toBeNull();
    session.keyDown(letter('q'));
    expect(session.view.snapshot.tool).toBe('rect');

    session.toggleTool('text');
    session.pointerDown(at(30, 25));
    session.pointerUp(at(30, 25));
    const area = session.root.querySelector('textarea') as HTMLTextAreaElement;
    const typed = letter('q');
    area.addEventListener('keydown', (event) => session.keyDown(event));
    area.dispatchEvent(typed);
    expect(typed.defaultPrevented).toBe(false);
    expect(session.view.snapshot.tool).toBe('text');
  });

  it('keep the text that is being typed, the annotations and the selection', async () => {
    const { session, bridge } = await capturing({ tool: 'text', rememberLastTool: false });
    session.pointerDown(at(30, 25));
    session.pointerUp(at(30, 25));
    const area = session.root.querySelector('textarea') as HTMLTextAreaElement;
    area.value = 'note';
    area.dispatchEvent(new Event('input'));
    const before = session.view;
    const look = area.style.cssText;
    session.toolsChanged(
      changed({
        rememberLastTool: false,
        color: '#FF5A5F',
        stroke: 'thick',
        fontSizePt: 32,
        arrowStyle: 'double',
        mosaicMode: 'solid',
      }),
    );
    expect(session.view).toEqual(before);
    expect(session.root.querySelector('textarea')).toBe(area);
    expect(area.value).toBe('note');
    expect(area.style.cssText).toBe(look);
    expect(bridge.rememberTool).not.toHaveBeenCalled();
  });

  it('the next text and mosaic use the new size and intensity', async () => {
    const { session } = await capturing({ tool: 'text' });
    session.toolsChanged(changed({ fontSizePt: 32, mosaicIntensity: 9 }));
    session.pointerDown(at(30, 25));
    session.pointerUp(at(30, 25));
    expect(session.root.querySelector('textarea')?.style.fontSize).toBe('32px');
    session.setColor('#4C9AFF');
    expect(session.view.snapshot.style).toMatchObject({ fontSizePt: 32, mosaicIntensity: 9 });
  });

  it('draws the arrow and the mosaic of the settings, also when they change', async () => {
    const shapes = vi.spyOn(KonvaRenderer.prototype, 'render');
    const { session } = await capturing({ arrowStyle: 'double', mosaicMode: 'solid' });
    const draw = (tool: 'arrow' | 'mosaic') => {
      session.toggleTool(tool);
      session.pointerDown(at(20, 15));
      session.pointerMove(at(50, 40));
      session.pointerUp(at(50, 40));
      session.toggleTool(tool);
      return shapes.mock.lastCall?.[0].shapes.at(-1);
    };
    expect(draw('arrow')).toMatchObject({ style: 'double' });
    expect(draw('mosaic')).toMatchObject({ mode: 'solid' });
    session.toolsChanged(changed({ arrowStyle: 'curved', mosaicMode: 'blur' }));
    expect(draw('arrow')).toMatchObject({ style: 'curved', bend: 0.2 });
    expect(draw('mosaic')).toMatchObject({ mode: 'blur' });
  });

  it('the export follows the retina setting', async () => {
    const { session, bridge } = await capturing();
    session.toolsChanged(changed({ saveRetina2x: false }));
    await session.finish('save');
    expect(bridge.finish.mock.calls[0]?.[0]).toMatchObject({ width: 70, height: 50 });
  });

  it('remembering can be switched off and on', async () => {
    const { session, bridge } = await capturing();
    session.toolsChanged(changed({ rememberLastTool: false }));
    session.toggleTool('arrow');
    expect(bridge.rememberTool).not.toHaveBeenCalled();
    session.toolsChanged(changed({ rememberLastTool: true }));
    expect(bridge.rememberTool).not.toHaveBeenCalled();
    session.toggleTool('line');
    expect(bridge.rememberTool).toHaveBeenCalledExactlyOnceWith({
      tool: 'line',
      color: '#F2B544',
      stroke: 'medium',
    });
  });

  it.each([
    ['takes a new default color and stroke', {}, { color: '#4C9AFF', stroke: 'thick' }],
    [
      'keeps the last used color and stroke',
      { rememberLastTool: true },
      { color: '#F2B544', stroke: 'medium' },
    ],
  ] as const)('%s', async (_name, remember, style) => {
    const { session, bridge } = await capturing({ rememberLastTool: false, ...remember });
    const next = { rememberLastTool: false, ...remember, color: '#4C9AFF' };
    session.toolsChanged(changed({ ...next, stroke: 'thick' }));
    expect(session.view.snapshot.style).toMatchObject(style);
    expect(bridge.rememberTool).not.toHaveBeenCalled();
  });

  it('a color and stroke chosen in the overlay win over a new default', async () => {
    const { session } = await capturing({ rememberLastTool: false });
    session.setColor('#FF5A5F');
    session.setStroke('thin');
    session.toolsChanged(changed({ rememberLastTool: false, color: '#4C9AFF', stroke: 'thick' }));
    expect(session.view.snapshot.style).toMatchObject({ color: '#FF5A5F', stroke: 'thin' });
  });
});

describe('tool settings that change while an editor is open', () => {
  beforeEach(() => void stubShot());

  it('arrive through the event of the editor', async () => {
    const { session } = await openEditor();
    const route = routeTauriEvents('editor-2');
    const disconnect = await connectEditorEvents(session);
    route.emitTo('editor-2', 'tools:changed', changed({ toolKeys: keys({ rect: 'Q' }) }));
    session.keyDown(letter('r'));
    expect(session.view.snapshot.tool).toBe('select');
    session.keyDown(letter('q'));
    expect(session.view.snapshot.tool).toBe('rect');
    disconnect();
    await vi.waitFor(() => expect(route.listening('tools:changed')).toBe(false));
  });

  it('are not lost while the image is loading', async () => {
    const made = makeEditor();
    let answer: (view: EditorView) => void = () => undefined;
    made.bridge.open.mockReturnValue(new Promise((done) => (answer = done)));
    const started = made.session.start();
    made.session.toolsChanged(
      changed({ toolKeys: keys({ rect: 'Q' }), saveRetina2x: false, fontSizePt: 32 }),
    );
    answer(editorView());
    await started;
    made.session.keyDown(letter('q'));
    expect(made.session.view.snapshot.tool).toBe('rect');
    expect(made.session.view.snapshot.style.fontSizePt).toBe(32);
    await made.session.exportImage('copy');
    expect(made.bridge.exportImage.mock.calls[0]?.[0]).toMatchObject({ width: 80, height: 60 });
  });

  it('keep the annotations, the selection, the saved state and the typed text', async () => {
    const { session, bridge } = await openEditor(
      editorView({ tools: { rememberLastTool: false } }),
    );
    const next = {
      rememberLastTool: false,
      fontSizePt: 32,
      mosaicIntensity: 9,
      arrowStyle: 'straight',
      mosaicMode: 'blur',
    } as const;
    session.toolsChanged(changed(next));
    expect(bridge.dirty).not.toHaveBeenCalled();

    drawRect(session);
    write(session, 'note');
    const area = textArea(session);
    const before = session.view;
    const look = area.style.cssText;
    const reported = bridge.dirty.mock.calls.length;
    session.toolsChanged(changed({ ...next, fontSizePt: 14, color: '#FF5A5F', stroke: 'thick' }));
    expect(session.view).toEqual(before);
    expect(textArea(session)).toBe(area);
    expect(area.value).toBe('note');
    expect(area.style.cssText).toBe(look);
    expect(bridge.dirty).toHaveBeenCalledTimes(reported);
  });

  it('draw the arrow and the mosaic of the settings, also when they change', async () => {
    const shapes = vi.spyOn(KonvaRenderer.prototype, 'render');
    const { session } = await openEditor(
      editorView({ tools: { arrowStyle: 'double', mosaicMode: 'solid' } }),
    );
    const draw = (tool: 'arrow' | 'mosaic') => {
      session.selectTool(tool);
      dragOnImage(session, [20, 20], [60, 50]);
      return shapes.mock.lastCall?.[0].shapes.at(-1);
    };
    expect(draw('arrow')).toMatchObject({ style: 'double' });
    expect(draw('mosaic')).toMatchObject({ mode: 'solid' });
    session.toolsChanged(changed({ arrowStyle: 'curved', mosaicMode: 'blur' }));
    expect(draw('arrow')).toMatchObject({ style: 'curved', bend: 0.2 });
    expect(draw('mosaic')).toMatchObject({ mode: 'blur' });
  });

  it('the next text uses the new size', async () => {
    const { session } = await openEditor();
    write(session, 'small');
    const small = parseFloat(textArea(session).style.fontSize);
    session.toolsChanged(changed({ fontSizePt: 36 }));
    session.selectTool('select');
    write(session, 'large');
    expect(parseFloat(textArea(session).style.fontSize)).toBeCloseTo(small * 2);
  });

  it('the export follows the retina setting', async () => {
    const { session, bridge } = await openEditor();
    session.toolsChanged(changed({ saveRetina2x: false }));
    await session.exportImage('copy');
    expect(bridge.exportImage.mock.calls[0]?.[0]).toMatchObject({ width: 80, height: 60 });
  });

  it('remembering can be switched off', async () => {
    const { session, bridge } = await openEditor();
    session.toolsChanged(changed({ rememberLastTool: false }));
    session.setColor('#FF5A5F');
    expect(bridge.rememberTool).not.toHaveBeenCalled();
    expect(session.view.snapshot.style.color).toBe('#FF5A5F');
  });

  it('a new default color reaches an editor that still uses the old one', async () => {
    const { session, bridge } = await openEditor(
      editorView({ tools: { rememberLastTool: false } }),
    );
    session.toolsChanged(changed({ rememberLastTool: false, color: '#4C9AFF' }));
    expect(session.view.snapshot.style.color).toBe('#4C9AFF');
    session.setColor('#FF5A5F');
    session.toolsChanged(changed({ rememberLastTool: false, color: '#3DD68C' }));
    expect(session.view.snapshot.style.color).toBe('#FF5A5F');
    expect(bridge.dirty).not.toHaveBeenCalled();
    expect(bridge.rememberTool).not.toHaveBeenCalled();
  });

  it('mean nothing to a closed editor', async () => {
    const { session, bridge } = await openEditor();
    session.dispose();
    session.toolsChanged(changed({ fontSizePt: 32 }));
    expect(bridge.report).not.toHaveBeenCalled();
  });
});
