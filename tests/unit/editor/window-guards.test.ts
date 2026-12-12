import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { guardWindow } from '../../../src/windows/editor/window-guards';

let release: () => void;
let button: HTMLButtonElement;
let input: HTMLInputElement;
let area: HTMLTextAreaElement;

beforeEach(() => {
  button = document.createElement('button');
  input = document.createElement('input');
  area = document.createElement('textarea');
  area.addEventListener('keydown', (event) => event.stopPropagation());
  document.body.append(button, input, area);
  release = guardWindow(window);
});

afterEach(() => {
  release();
  document.body.replaceChildren();
});

function prevented(target: Element, event: Event): boolean {
  target.dispatchEvent(event);
  return event.defaultPrevented;
}

const fired = (type: string) => new Event(type, { bubbles: true, cancelable: true });
const key = (init: KeyboardEventInit) =>
  new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init });

describe('editor window guards', () => {
  it.each(['dragover', 'drop'])('keeps the page when a file meets it: %s', (type) => {
    for (const target of [document.body, button, input]) {
      expect(prevented(target, fired(type))).toBe(true);
    }
  });

  it('opens no context menu outside text fields', () => {
    expect(prevented(button, fired('contextmenu'))).toBe(true);
    expect(prevented(document.body, fired('contextmenu'))).toBe(true);
    expect(prevented(input, fired('contextmenu'))).toBe(false);
    expect(prevented(area, fired('contextmenu'))).toBe(false);
  });

  it.each<[string, KeyboardEventInit]>([
    ['F5', { key: 'F5' }],
    ['Ctrl+F5', { key: 'F5', ctrlKey: true }],
    ['Cmd+R', { key: 'r', metaKey: true }],
    ['Cmd+Shift+R', { key: 'R', metaKey: true, shiftKey: true }],
    ['Ctrl+R', { key: 'r', ctrlKey: true }],
    ['Cmd+R on another layout', { key: 'к', code: 'KeyR', metaKey: true }],
  ])('does not reload on %s', (_name, init) => {
    for (const target of [document.body, input, area]) {
      expect(prevented(target, key(init))).toBe(true);
    }
  });

  it('leaves every other key alone', () => {
    for (const init of [{ key: 'r' }, { key: 'c', metaKey: true }, { key: 'R', shiftKey: true }]) {
      expect(prevented(document.body, key(init))).toBe(false);
    }
  });

  it('can be released', () => {
    release();
    for (const type of ['dragover', 'drop', 'contextmenu']) {
      expect(prevented(document.body, fired(type)), type).toBe(false);
    }
    expect(prevented(document.body, key({ key: 'F5' }))).toBe(false);
  });
});
