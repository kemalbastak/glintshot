import { clearMocks } from '@tauri-apps/api/mocks';
import Konva from 'konva';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { editorView, stubShot } from '../../setup/editor';
import { installKonvaStub } from '../../setup/konva-stub';
import { routeTauriEvents } from '../../setup/tauri-events';

const LABEL = 'editor-2';
const appInfo = {
  version: '0.2.0',
  platform: 'macos',
  locale: 'tr',
  windowLabel: LABEL,
  license: null,
  links: false,
};
const command = vi.fn<(name: string, args: Record<string, unknown>) => unknown>();
const called = (name: string) => command.mock.calls.filter(([cmd]) => cmd === name);

let restoreKonva: () => void;

beforeEach(() => {
  restoreKonva = installKonvaStub();
  document.body.innerHTML = '<div id="app"></div>';
});

afterEach(() => {
  for (const stage of [...Konva.stages]) stage.destroy();
  document.body.replaceChildren();
  restoreKonva();
  vi.unstubAllGlobals();
  clearMocks();
});

describe('editor page', () => {
  it('guards the page, listens, opens its image once and follows Rust until it is left', async () => {
    let startUp: () => void = () => undefined;
    const started = new Promise<void>((resolve) => (startUp = resolve));
    let listenedBeforeOpening = false;
    const route = routeTauriEvents(LABEL, command);
    command.mockImplementation((name) => {
      if (name === 'app_info') return started.then(() => appInfo);
      if (name !== 'editor_open') return null;
      listenedBeforeOpening =
        route.listening('editor:save-requested') && route.listening('editor:saved');
      return editorView();
    });
    const shot = stubShot();
    await import('../../../src/windows/editor/main');

    const drop = new Event('drop', { cancelable: true });
    window.dispatchEvent(drop);
    expect(drop.defaultPrevented).toBe(true);
    expect(called('editor_open')).toHaveLength(0);

    startUp();
    await vi.waitFor(() => expect(called('editor_painted')).toHaveLength(1));
    expect(listenedBeforeOpening).toBe(true);
    expect(called('editor_open')).toHaveLength(1);
    expect(document.querySelector('[role="toolbar"]')?.getAttribute('aria-label')).toBe(
      'Düzenleyici araçları',
    );

    route.emitTo(LABEL, 'editor:save-requested', { thenClose: true });
    await vi.waitFor(() => expect(called('editor_close')).toHaveLength(1));

    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'r' }));
    await vi.waitFor(() => expect(called('remember_tool_state')).toHaveLength(1));
    expect(called('remember_tool_state')[0]?.[1]).toEqual({
      toolState: { tool: 'rect', color: '#F2B544', stroke: 'medium' },
    });

    window.dispatchEvent(new Event('pagehide'));
    expect(shot.close).toHaveBeenCalledTimes(1);
  });

  it('shows an error instead of an image that it could not save on request', async () => {
    vi.resetModules();
    command.mockReset();
    command.mockImplementation((name) => (name === 'app_info' ? appInfo : null));
    const refused = Promise.reject(new Error('no listeners'));
    await expect(refused).rejects.toThrow('no listeners');
    routeTauriEvents(LABEL, command, refused);
    stubShot();
    await import('../../../src/windows/editor/main');
    await vi.waitFor(() => expect(document.querySelector('[role="alert"]')).not.toBeNull());
    expect(called('editor_open')).toHaveLength(0);
  });
});
