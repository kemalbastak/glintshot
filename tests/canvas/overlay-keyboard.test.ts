import { userEvent } from 'vitest/browser';
import { afterEach, beforeEach, describe, expect, it, onTestFinished } from 'vitest';
import { clearMocks } from '@tauri-apps/api/mocks';
import '../../src/styles/base.css';
import { createAppI18n } from '../../src/i18n';
import OverlayApp from '../../src/windows/overlay/OverlayApp.vue';
import type { OverlaySession } from '../../src/windows/overlay/session';
import { accessibleName } from '../setup/a11y';
import { mountInBrowser } from '../setup/browser-mount';
import { beginEvent, makeSession, stubFrames } from '../setup/overlay';

const at = (clientX: number, clientY: number) => ({
  clientX,
  clientY,
  shiftKey: false,
  altKey: false,
  metaKey: false,
  ctrlKey: false,
});

const TOOL_NAMES = [
  'Select',
  'Rectangle',
  'Ellipse',
  'Line',
  'Arrow',
  'Pen',
  'Highlighter',
  'Mosaic',
  'Text',
  'Numbered step',
  'Insert image',
];

let session: OverlaySession;
let bridge: ReturnType<typeof makeSession>['bridge'];

const focusedName = (): string => accessibleName(document.activeElement ?? document.body);

async function tabTo(name: string): Promise<void> {
  for (let step = 0; step < 30 && focusedName() !== name; step += 1) await userEvent.tab();
  expect(focusedName()).toBe(name);
}

beforeEach(async () => {
  stubFrames();
  ({ session, bridge } = makeSession());
});

afterEach(() => {
  session.end();
  clearMocks();
});

describe('overlay keyboard start', () => {
  const windows = [
    { id: 9, x: 20, y: 10, width: 60, height: 40 },
    { id: 3, x: 0, y: 0, width: 120, height: 100 },
  ];
  const status = () => document.querySelector('[role="status"]')?.textContent;
  const crosshair = () => document.querySelector<HTMLElement>('.crosshair');
  const press = async (...keys: string[]): Promise<void> => {
    for (const key of keys) await userEvent.keyboard(key);
  };

  async function begin(locale: 'en' | 'tr' = 'en'): Promise<string[]> {
    const pointerEvents: string[] = [];
    const listening = new AbortController();
    onTestFinished(() => listening.abort());
    for (const type of ['pointerdown', 'pointermove', 'pointerup']) {
      const { signal } = listening;
      document.addEventListener(type, () => pointerEvents.push(type), { capture: true, signal });
    }
    mountInBrowser(OverlayApp, { session }, [createAppI18n(locale)]);
    await session.begin(beginEvent({ windows }));
    return pointerEvents;
  }

  it('captures an area without a pointer', async () => {
    const pointerEvents = await begin();
    await press(' ', '{ArrowRight}', '{Shift>}{ArrowDown}{/Shift}', ' ');
    await expect.poll(() => document.querySelector('[role="toolbar"]')).not.toBeNull();
    await press('{ArrowLeft}', '{Alt>}{ArrowRight}{/Alt}', '{Enter}');
    await expect.poll(() => bridge.finish.mock.calls.length).toBe(1);
    expect(bridge.finish.mock.calls[0]?.[0]).toMatchObject({
      action: 'done',
      rect: { x: 78, y: 60, width: 22, height: 60 },
      source: 'area',
    });
    expect(pointerEvents).toEqual([]);
  });

  it('captures a window without a pointer', async () => {
    const pointerEvents = await begin();
    await press('{Tab}', '{Tab}', '{Shift>}{Tab}{/Shift}', '{Enter}');
    await expect.poll(() => document.querySelector('[role="toolbar"]')).not.toBeNull();
    await press('{ArrowRight}', '{ArrowLeft}', '{Enter}');
    await expect.poll(() => bridge.finish.mock.calls.length).toBe(1);
    expect(bridge.finish.mock.calls[0]?.[0]).toMatchObject({
      rect: { x: 20, y: 10, width: 60, height: 40 },
      source: 'window',
    });
    expect(pointerEvents).toEqual([]);
  });

  it.each([
    ['en', 'Window 2 of 2, 120 × 100'],
    ['tr', 'Pencere 2 / 2, 120 × 100'],
  ] as const)('tells a screen reader the window or the size in %s', async (locale, text) => {
    await begin(locale);
    await expect.poll(status).toBe('');
    await press('{Tab}', '{Tab}');
    await expect.poll(status).toBe(text);
    await press(' ', '{ArrowRight}', '{ArrowDown}');
    await expect.poll(status).toBe('20 × 20');
    await press(' ');
    await expect.poll(() => document.querySelector('[role="toolbar"]')).not.toBeNull();
    expect(status()).toBe('20 × 20');
  });

  it('draws the crosshair only during a keyboard start, visible on any frame', async () => {
    await begin();
    await expect.poll(() => document.querySelector('[data-segment]')).not.toBeNull();
    expect(crosshair()).toBeNull();
    await press('{ArrowRight}');
    await expect.poll(crosshair).not.toBeNull();
    expect(crosshair()?.getAttribute('aria-hidden')).toBe('true');
    const lines = () => [...(crosshair()?.children ?? [])];
    const centres = () =>
      lines().map((line) => {
        const { x, y, width, height } = line.getBoundingClientRect();
        return width > height ? ['y', y] : ['x', x];
      });
    expect(centres()).toEqual([
      ['x', 50],
      ['y', 30],
    ]);
    for (const line of lines()) {
      const { backgroundColor, outlineColor, outlineStyle, outlineWidth } = getComputedStyle(line);
      expect(backgroundColor).toBe('rgb(255, 255, 255)');
      expect([outlineColor, outlineStyle, outlineWidth]).toEqual([
        'rgb(22, 23, 27)',
        'solid',
        '1px',
      ]);
    }
    await press('{Shift>}{ArrowRight}{ArrowDown}{/Shift}');
    await expect.poll(centres).toEqual([
      ['x', 79],
      ['y', 59],
    ]);
    session.pointerMove(at(5, 5));
    await expect.poll(crosshair).toBeNull();
  });
});

describe('overlay keyboard path', () => {
  beforeEach(async () => {
    mountInBrowser(OverlayApp, { session }, [createAppI18n('en')]);
    await session.begin(beginEvent());
    session.pointerDown(at(20, 20));
    session.pointerUp(at(50, 40));
    await expect.poll(() => document.querySelector('[role="toolbar"]')).not.toBeNull();
  });

  it('reaches every enabled toolbar control with Tab and shows the focus ring', async () => {
    const reached: string[] = [];
    const withoutRing: string[] = [];
    const tooSmall: string[] = [];
    for (let step = 0; step < 18; step += 1) {
      await userEvent.tab();
      reached.push(focusedName());
      const focused = document.activeElement as Element;
      const { outlineStyle, outlineWidth } = getComputedStyle(focused);
      if (outlineStyle !== 'solid' || outlineWidth !== '2px') withoutRing.push(focusedName());
      const { width, height } = focused.getBoundingClientRect();
      if (width < 36 || height < 36) tooSmall.push(focusedName());
    }
    expect(reached).toEqual([
      'Cancel',
      ...TOOL_NAMES,
      'Color and stroke',
      'Copy text',
      'Pin',
      'Save',
      'Copy',
      'Done',
    ]);
    expect(withoutRing).toEqual([]);
    expect(tooSmall).toEqual([]);
  });

  it('reaches every popover control with Tab and closes the popover behind the focus', async () => {
    await tabTo('Color and stroke');
    await userEvent.keyboard('{Enter}');
    const panel = document.querySelector('.panel') as HTMLElement;
    const names = [...panel.querySelectorAll('button, input')].map(accessibleName);
    expect(names).toHaveLength(7);
    const reached = [focusedName()];
    for (let step = 1; step < names.length; step += 1) {
      await userEvent.tab();
      reached.push(focusedName());
    }
    expect(reached).toEqual(names);
    const strokes: number[] = [];
    for (const key of ['ArrowRight', 'ArrowUp', 'ArrowLeft', 'ArrowDown', 'End', 'Home']) {
      await userEvent.keyboard(`{${key}}`);
      strokes.push(session.view.snapshot.style.stroke);
    }
    expect(strokes).toEqual([5, 6, 5, 4, 60, 1]);
    expect(focusedName()).toBe('Thickness');
    await userEvent.tab();
    expect(focusedName()).toBe('Copy text');
    expect(document.querySelector('.panel')).toBeNull();
    expect(session.view.selection.rect).not.toBeNull();
  });

  it('changes the style of the selected arrow with the keyboard alone', async () => {
    session.toggleTool('arrow');
    session.pointerDown(at(30, 30));
    session.pointerMove(at(40, 30));
    session.pointerUp(at(40, 30));
    session.toggleTool('select');
    session.pointerDown(at(38, 30));
    session.pointerUp(at(38, 30));
    expect(session.view.snapshot.selectedArrow).toBe('curved');
    for (const [name, key, style] of [
      ['Straight', '{Enter}', 'straight'],
      ['Double-headed', ' ', 'double'],
    ] as const) {
      await tabTo(name);
      await userEvent.keyboard(key);
      expect(session.view.snapshot.selectedArrow).toBe(style);
      expect(focusedName()).toBe(name);
    }
    expect(bridge.finish).not.toHaveBeenCalled();
  });

  it('keeps the overlay keys working while a toolbar button has the focus', async () => {
    const { rect } = session.view.selection;
    await tabTo('Arrow');
    expect(session.view.selection.rect).toEqual(rect);
    await userEvent.keyboard('{ArrowRight}');
    expect(session.view.selection.rect).toEqual({ ...rect, x: (rect?.x ?? 0) + 2 });
    await userEvent.keyboard('{Enter}');
    expect(session.view.snapshot.tool).toBe('arrow');
    expect(bridge.finish).not.toHaveBeenCalled();
    await userEvent.keyboard('r');
    expect(session.view.snapshot.tool).toBe('rect');
    await userEvent.keyboard('{Escape}');
    expect(session.view.snapshot.tool).toBeNull();
    expect(session.view.selection.rect).not.toBeNull();
    await userEvent.keyboard('{Escape}');
    expect(session.view.selection.rect).toBeNull();
    await userEvent.keyboard('{Escape}');
    await expect.poll(() => bridge.cancel.mock.calls).toEqual([[4]]);
  });

  it('copies text and stops the reading with the keyboard alone', async () => {
    const unusable = (): string[] => {
      const { width, height } = document.activeElement?.getBoundingClientRect() ?? new DOMRect();
      const { outlineStyle, outlineWidth } = getComputedStyle(document.activeElement as Element);
      const usable =
        width >= 36 && height >= 36 && `${outlineStyle} ${outlineWidth}` === 'solid 2px';
      return usable ? [] : [focusedName()];
    };
    session.end();
    await session.begin(beginEvent({ captureId: 5, intent: 'text' }));
    session.pointerDown(at(20, 20));
    session.pointerUp(at(50, 40));
    await expect.poll(() => document.querySelectorAll('[role="toolbar"] button').length).toBe(2);
    bridge.finish.mockReturnValue(new Promise(() => undefined));
    await tabTo('Cancel');
    expect(unusable()).toEqual([]);
    await tabTo('Copy text');
    expect(unusable()).toEqual([]);
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => bridge.finish.mock.calls.map(([meta]) => meta.action)).toEqual(['ocr']);
    session.captureReading({ captureId: 5 });
    await expect.poll(() => document.querySelector('[role="status"]')).not.toBeNull();
    await tabTo('Esc: cancel');
    expect(unusable()).toEqual([]);
    (document.activeElement as HTMLElement).blur();
    await userEvent.keyboard('{Escape}');
    await expect.poll(() => bridge.cancel.mock.calls).toEqual([[5]]);
  });

  it('keeps the typed text when Tab leaves the text field', async () => {
    await userEvent.keyboard('t');
    session.pointerDown(at(30, 30));
    session.pointerUp(at(30, 30));
    await expect.poll(() => document.activeElement?.tagName).toBe('TEXTAREA');
    await userEvent.keyboard('note');
    await userEvent.tab();
    expect(document.activeElement?.tagName).toBe('BUTTON');
    await userEvent.keyboard('r');
    expect(session.view.snapshot).toMatchObject({ tool: 'rect', shapeCount: 1 });
  });
});
