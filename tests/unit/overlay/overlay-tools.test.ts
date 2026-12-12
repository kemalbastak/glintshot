import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { clearMocks } from '@tauri-apps/api/mocks';
import type { ToolId } from '../../../src/annotation';
import { overlayKey } from '../../../src/windows/overlay/selection/keyboard';
import { installKonvaStub } from '../../setup/konva-stub';
import { beginEvent, makeSession, stubFrames } from '../../setup/overlay';

const { toolKeys } = beginEvent().tools;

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
      bounds: { x: 0, y: 0, width: 160, height: 120 },
      tool: null,
      textFocused: false,
      toolKeys: keys,
      platform: 'macos',
      scale: 2,
      mode: 'area',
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

  it('keys of tools the toolbar does not offer do nothing', () => {
    expect(pressed('R')).toEqual({ kind: 'tool', tool: 'rect' });
    for (const tool of ['select', 'image', 'crop'] as const) {
      expect(pressed(toolKeys[tool])).toEqual({ kind: 'none' });
    }
  });

  it('a tool the overlay does not offer cannot take the key of one it offers', () => {
    const asSentByRust = Object.fromEntries(
      Object.entries({ ...toolKeys, crop: 'R' }).sort(),
    ) as Record<ToolId, string>;
    expect(pressed('R', asSentByRust)).toEqual({ kind: 'tool', tool: 'rect' });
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
