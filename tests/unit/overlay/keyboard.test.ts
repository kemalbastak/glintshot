import { describe, expect, it } from 'vitest';
import type { Box, KeyLike } from '../../../src/annotation';
import {
  overlayKey,
  type OverlayKey,
  type OverlayKeyContext,
} from '../../../src/windows/overlay/selection/keyboard';

const rect: Box = { x: 100, y: 100, width: 200, height: 100 };
const ctx: OverlayKeyContext = {
  rect,
  corner: false,
  bounds: { x: 0, y: 0, width: 3456, height: 2234 },
  tool: null,
  textFocused: false,
  toolKeys: {
    rect: 'R',
    ellipse: 'E',
    line: 'L',
    arrow: 'A',
    pen: 'P',
    highlighter: 'H',
    mosaic: 'M',
    text: 'T',
    step: 'N',
  },
  platform: 'macos',
  scale: 2,
  intent: 'capture',
};

function key(name: string, mods: Partial<KeyLike> = {}): KeyLike {
  return {
    key: name,
    code: name.length === 1 ? `Key${name}` : name,
    shiftKey: false,
    altKey: false,
    metaKey: false,
    ctrlKey: false,
    ...mods,
  };
}

const press = (name: string, mods: Partial<KeyLike> = {}, over: Partial<OverlayKeyContext> = {}) =>
  overlayKey(key(name, mods), { ...ctx, ...over });

describe('overlay keyboard', () => {
  it('keyboard-nudge-alt-resize-esc-sequence', () => {
    const alt = { altKey: true };
    const shift = { shiftKey: true };
    const both = { altKey: true, shiftKey: true };
    const rects: Array<[string, Partial<KeyLike>, Partial<Box>]> = [
      ['ArrowRight', {}, { x: 102 }],
      ['ArrowLeft', {}, { x: 98 }],
      ['ArrowUp', {}, { y: 98 }],
      ['ArrowDown', {}, { y: 102 }],
      ['ArrowRight', shift, { x: 120 }],
      ['ArrowUp', shift, { y: 80 }],
      ['ArrowRight', alt, { width: 202 }],
      ['ArrowLeft', alt, { width: 198 }],
      ['ArrowDown', alt, { height: 102 }],
      ['ArrowUp', alt, { height: 98 }],
      ['ArrowRight', both, { width: 220 }],
      ['ArrowUp', both, { height: 80 }],
    ];
    for (const [name, mods, change] of rects) {
      expect(press(name, mods), `${name} ${JSON.stringify(mods)}`).toEqual({
        kind: 'rect',
        rect: { ...rect, ...change },
      });
    }

    expect(press('Escape', {}, { tool: 'pen' })).toEqual({ kind: 'deselect-tool' });
    expect(press('Escape')).toEqual({ kind: 'clear-selection' });
    expect(press('Escape', {}, { rect: null })).toEqual({ kind: 'close' });
  });

  it('clamps nudges and resizes at the monitor edges', () => {
    const bounds = { x: 0, y: 0, width: 400, height: 300 };
    const shift = { shiftKey: true };
    const both = { altKey: true, shiftKey: true };
    const at = (x: number, y: number, width: number, height: number) => ({
      bounds,
      rect: { x, y, width, height },
    });
    const cases: Array<[string, Partial<KeyLike>, ReturnType<typeof at>, Box]> = [
      ['ArrowRight', shift, at(195, 0, 200, 100), { x: 200, y: 0, width: 200, height: 100 }],
      ['ArrowUp', shift, at(0, 5, 200, 100), { x: 0, y: 0, width: 200, height: 100 }],
      ['ArrowDown', both, at(0, 195, 200, 100), { x: 0, y: 195, width: 200, height: 105 }],
      ['ArrowLeft', both, at(50, 0, 10, 100), { x: 50, y: 0, width: 2, height: 100 }],
    ];
    for (const [name, mods, over, expected] of cases) {
      expect(press(name, mods, over), name).toEqual({ kind: 'rect', rect: expected });
    }
  });

  it('keeps nudged rects on whole image pixels at 1.5x', () => {
    expect(press('ArrowRight', {}, { scale: 1.5 })).toEqual({
      kind: 'rect',
      rect: { ...rect, x: 102 },
    });
    expect(press('ArrowRight', { shiftKey: true }, { scale: 1.5 })).toEqual({
      kind: 'rect',
      rect: { ...rect, x: 115 },
    });
  });

  it('maps confirm, copy, undo, redo and tool keys per platform', () => {
    const meta = { metaKey: true };
    const ctrl = { ctrlKey: true };
    const win = { platform: 'windows' } as const;
    expect(press('Enter')).toEqual({ kind: 'confirm' });
    expect(press('c', { ...meta, code: 'KeyC' })).toEqual({ kind: 'copy' });
    expect(press('c', { ...ctrl, code: 'KeyC' }, win)).toEqual({ kind: 'copy' });
    expect(press('c', { ...ctrl, code: 'KeyC' })).toEqual({ kind: 'none' });
    expect(press('c', { ...meta, shiftKey: true, code: 'KeyC' })).toEqual({ kind: 'none' });
    expect(press('с', { ...meta, code: 'KeyC' })).toEqual({ kind: 'copy' });
    expect(press('z', meta)).toEqual({ kind: 'undo' });
    expect(press('z', { ...meta, shiftKey: true })).toEqual({ kind: 'redo' });
    expect(press('y', ctrl, win)).toEqual({ kind: 'redo' });
    expect(press('r')).toEqual({ kind: 'tool', tool: 'rect' });
    expect(press('a', meta)).toEqual({ kind: 'none' });
  });

  it('deletes with a bare Delete or Backspace and only with a selection', () => {
    for (const name of ['Delete', 'Backspace']) {
      expect(press(name)).toEqual({ kind: 'delete' });
      expect(press(name, {}, { rect: null })).toEqual({ kind: 'none' });
      expect(press(name, {}, { textFocused: true })).toEqual({ kind: 'none' });
      for (const mod of ['shiftKey', 'altKey', 'metaKey', 'ctrlKey']) {
        expect(press(name, { [mod]: true }), mod).toEqual({ kind: 'none' });
      }
    }
  });

  it('keeps only selection, confirm and Escape in a text capture', () => {
    const text = { intent: 'text' } as const;
    const ignored: Array<[string, Partial<KeyLike>]> = [
      ['r', {}],
      ['i', {}],
      ['Delete', {}],
      ['z', { metaKey: true }],
      ['z', { metaKey: true, shiftKey: true }],
      ['c', { metaKey: true, code: 'KeyC' }],
    ];
    for (const [name, mods] of ignored) {
      expect(press(name, mods, text), name).toEqual({ kind: 'none' });
    }
    expect(press('Enter', {}, text)).toEqual({ kind: 'confirm' });
    expect(press('ArrowRight', {}, text)).toEqual({ kind: 'rect', rect: { ...rect, x: 102 } });
    expect(press('Escape', {}, text)).toEqual({ kind: 'clear-selection' });
    expect(press('Escape', {}, { ...text, rect: null })).toEqual({ kind: 'close' });
  });

  it('starts a selection with the keyboard in both intents', () => {
    const shift = { shiftKey: true };
    const alt = { altKey: true };
    const anyCorner: Array<[string, Partial<KeyLike>, OverlayKey]> = [
      ['ArrowRight', {}, { kind: 'aim', dx: 20, dy: 0 }],
      ['ArrowLeft', shift, { kind: 'aim', dx: -200, dy: 0 }],
      ['ArrowDown', alt, { kind: 'aim', dx: 0, dy: 2 }],
      ['ArrowUp', {}, { kind: 'aim', dx: 0, dy: -20 }],
      [' ', {}, { kind: 'corner' }],
    ];
    const noCorner: typeof anyCorner = [
      ...anyCorner,
      ['Tab', {}, { kind: 'window', by: 1 }],
      ['Tab', shift, { kind: 'window', by: -1 }],
      ['Enter', {}, { kind: 'take-window' }],
      ['Escape', {}, { kind: 'close' }],
    ];
    const withCorner: typeof anyCorner = [
      ...anyCorner,
      ['Tab', {}, { kind: 'none' }],
      ['Tab', shift, { kind: 'none' }],
      ['Enter', {}, { kind: 'corner' }],
      ['Escape', {}, { kind: 'clear-selection' }],
    ];
    for (const intent of ['capture', 'text'] as const) {
      for (const [corner, table] of [
        [false, noCorner],
        [true, withCorner],
      ] as const) {
        for (const [name, mods, expected] of table) {
          const label = `${intent} ${corner} ${name} ${JSON.stringify(mods)}`;
          expect(press(name, mods, { rect: null, corner, intent }), label).toEqual(expected);
        }
      }
    }
    expect(press('ArrowRight', alt, { rect: null, scale: 0.4 })).toMatchObject({ dx: 1 });
  });

  it('starts nothing with Command or Control held, and no tool or copy without a selection', () => {
    for (const corner of [false, true]) {
      for (const name of ['ArrowUp', ' ', 'Tab', 'Enter']) {
        for (const mod of ['metaKey', 'ctrlKey']) {
          const label = `${name} ${mod} ${corner}`;
          expect(press(name, { [mod]: true }, { rect: null, corner }), label).toEqual({
            kind: 'none',
          });
        }
      }
      expect(press('r', {}, { rect: null, corner })).toEqual({ kind: 'none' });
      const copy = { metaKey: true, code: 'KeyC' };
      expect(press('c', copy, { rect: null, corner })).toEqual({ kind: 'none' });
    }
  });

  it('leaves Space and Tab to the page once a selection exists', () => {
    for (const name of [' ', 'Tab']) expect(press(name), name).toEqual({ kind: 'none' });
  });

  it('leaves every key to a focused text field', () => {
    for (const [name, mods] of [
      ['Enter', {}],
      ['Escape', {}],
      ['ArrowUp', {}],
      ['r', {}],
      ['z', { metaKey: true }],
    ] as Array<[string, Partial<KeyLike>]>) {
      expect(press(name, mods, { textFocused: true, tool: 'text' }), name).toEqual({
        kind: 'none',
      });
    }
  });
});
