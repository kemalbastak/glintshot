import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { clearMocks } from '@tauri-apps/api/mocks';
import Konva from 'konva';
import type { ToolId } from '../../../src/annotation';
import { overlayKey } from '../../../src/windows/overlay/selection/keyboard';
import { installKonvaStub } from '../../setup/konva-stub';
import { beginEvent, makeSession, stubFrames } from '../../setup/overlay';

const { toolKeys } = beginEvent().tools;

const at = (clientX: number, clientY: number) => ({
  clientX,
  clientY,
  shiftKey: false,
  altKey: false,
  metaKey: false,
  ctrlKey: false,
});

function pressed(letter: string, keys: Readonly<Record<ToolId, string>> = toolKeys) {
  return overlayKey(
    {
      key: letter,
      code: `Key${letter}`,
      shiftKey: false,
      altKey: false,
      metaKey: false,
      ctrlKey: false,
    },
    {
      rect: { x: 10, y: 10, width: 50, height: 40 },
      corner: false,
      bounds: { x: 0, y: 0, width: 160, height: 120 },
      tool: null,
      textFocused: false,
      toolKeys: keys,
      platform: 'macos',
      scale: 2,
      intent: 'capture',
    },
  );
}

describe('overlay tools', () => {
  let restoreKonva: () => void;

  beforeEach(() => {
    restoreKonva = installKonvaStub();
    stubFrames();
  });

  afterEach(() => {
    restoreKonva();
    vi.unstubAllGlobals();
    clearMocks();
  });

  it('keys choose the tools of the toolbar and nothing else', () => {
    for (const tool of ['select', 'rect', 'image'] as const) {
      expect(pressed(toolKeys[tool])).toEqual({ kind: 'tool', tool });
      expect(pressed('Q', { ...toolKeys, [tool]: 'Q' })).toEqual({ kind: 'tool', tool });
    }
    expect(pressed(toolKeys.crop)).toEqual({ kind: 'none' });
  });

  it('a tool the overlay does not offer cannot take the key of one it offers', () => {
    const asSentByRust = Object.fromEntries(
      Object.entries({ ...toolKeys, crop: 'R' }).sort(),
    ) as Record<ToolId, string>;
    expect(pressed('R', asSentByRust)).toEqual({ kind: 'tool', tool: 'rect' });
  });

  it('reports typed text as pending until the edit ends', async () => {
    const { session } = makeSession();
    await session.begin(beginEvent({ toolState: { tool: 'text' } }));
    session.pointerDown(at(10, 10));
    session.pointerUp(at(60, 40));
    session.pointerDown(at(30, 25));
    session.pointerUp(at(30, 25));
    expect(session.view.snapshot.textPending).toBe(false);
    const area = session.root.querySelector('textarea') as HTMLTextAreaElement;
    area.value = 'note';
    area.dispatchEvent(new Event('input'));
    expect(session.view.snapshot.textPending).toBe(true);
    session.toggleTool('rect');
    expect(session.view.snapshot).toMatchObject({ textPending: false, shapeCount: 1 });
    session.end();
  });

  async function withDrawnRect() {
    const made = makeSession();
    await made.session.begin(beginEvent({ toolState: { tool: 'rect' } }));
    const drag = (from: [number, number], to: [number, number]) => {
      made.session.pointerDown(at(...from));
      made.session.pointerMove(at(...to));
      made.session.pointerUp(at(...to));
    };
    const press = (key: string, code = key) =>
      made.session.keyDown(new KeyboardEvent('keydown', { key, code, cancelable: true }));
    const chrome = () => Konva.stages.at(-1)?.getLayers()[1]?.getChildren().length ?? 0;
    drag([5, 5], [75, 55]);
    drag([20, 20], [40, 35]);
    press('v', 'KeyV');
    return { ...made, drag, press, chrome };
  }

  it('selects, moves, deletes and restores an annotation', async () => {
    const { session, drag, press } = await withDrawnRect();
    const selection = session.view.selection.rect;
    expect(session.view.snapshot).toMatchObject({ tool: 'select', shapeCount: 1, selected: null });
    drag([30, 20], [32, 22]);
    expect(session.view.snapshot).toMatchObject({ canDelete: true, shapeCount: 1 });
    expect(session.view.selection.rect).toEqual(selection);
    press('Delete');
    expect(session.view.snapshot).toMatchObject({ canDelete: false, shapeCount: 0 });
    session.undo();
    expect(session.view.snapshot.shapeCount).toBe(1);
    drag([32, 22], [32, 22]);
    press('Backspace');
    expect(session.view.snapshot.shapeCount).toBe(0);
  });

  it('draws the handles on a layer of their own and only for a selected annotation', async () => {
    const { session, drag, press, chrome } = await withDrawnRect();
    const layers = () => Konva.stages.at(-1)?.getLayers() ?? [];
    expect(layers()).toHaveLength(1);
    const content = layers()[0]?.getChildren().length;
    drag([30, 20], [30, 20]);
    expect(layers()).toHaveLength(2);
    expect(layers()[0]?.getChildren()).toHaveLength(content ?? 0);
    expect(chrome()).toBe(9);
    press('Escape');
    expect(chrome()).toBe(0);
    session.end();
  });

  it('hides the handles while the selection is on another monitor', async () => {
    const { session, drag, chrome } = await withDrawnRect();
    drag([30, 20], [30, 20]);
    session.selectionClaimed({ captureId: 4, monitorId: 2 });
    expect(chrome()).toBe(0);
    drag([5, 5], [75, 55]);
    expect(chrome()).toBe(9);
  });

  it('shows an arrow cursor for the select tool', async () => {
    const { session } = await withDrawnRect();
    session.pointerMove(at(35, 30));
    expect(session.root.style.cursor).toBe('default');
    session.toggleTool('rect');
    session.pointerMove(at(35, 30));
    expect(session.root.style.cursor).toBe('crosshair');
  });

  it('never remembers image or crop as the last tool', async () => {
    const { session, bridge } = makeSession();
    await session.begin(beginEvent());
    session.toggleTool('arrow');
    session.toggleTool('image');
    session.setColor('#FF5A5F');
    expect(bridge.rememberTool.mock.calls.map(([state]) => state.tool)).toEqual(['arrow', 'arrow']);
    session.end();
  });
});
