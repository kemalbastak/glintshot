import { afterEach, describe, expect, it, vi } from 'vitest';
import { AnnotationEngine } from '../../../src/annotation/engine';
import { TextEditorOverlay } from '../../../src/annotation/text-editor';
import type { TextEditOptions } from '../../../src/annotation/text-editor';

const noMods = { shift: false, alt: false, meta: false, ctrl: false };
const style = { color: '#4C9AFF', stroke: 'medium' as const, fontSizePt: 18, mosaicIntensity: 6 };

function host(): HTMLElement {
  const el = document.createElement('div');
  document.body.appendChild(el);
  return el;
}

function options(over: Partial<TextEditOptions> = {}): TextEditOptions {
  return {
    cssX: 10,
    cssY: 20,
    fontCssPx: 18,
    color: '#4C9AFF',
    onInput: vi.fn(),
    onCommit: vi.fn(),
    onCancel: vi.fn(),
    ...over,
  };
}

function press(el: HTMLElement, key: string, init: KeyboardEventInit = {}): KeyboardEvent {
  const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init });
  el.dispatchEvent(event);
  return event;
}

function type(el: HTMLTextAreaElement, value: string): void {
  el.value = value;
  el.dispatchEvent(new Event('input', { bubbles: true }));
}

function wire(engine: AnnotationEngine, overlay: TextEditorOverlay, scale: number): void {
  engine.subscribe((s) => {
    if (s.editingText && !overlay.isOpen) {
      overlay.open(
        options({
          cssX: s.editingText.x / scale,
          cssY: s.editingText.y / scale,
          onCommit: (text) => engine.commitText(text),
          onCancel: () => engine.cancelText(),
        }),
      );
    }
  });
  engine.setTextFlush(() => overlay.commit());
}

afterEach(() => {
  document.body.replaceChildren();
});

describe('TextEditorOverlay', () => {
  it('textarea-element', () => {
    const el = host();
    const overlay = new TextEditorOverlay(el);
    const area = overlay.open(options());
    expect(area).toBeInstanceOf(HTMLTextAreaElement);
    expect(area.parentElement).toBe(el);
    expect(document.activeElement).toBe(area);
    expect(area.style.left).toBe('10px');
    expect(area.style.top).toBe('20px');
    expect(area.style.fontSize).toBe('18px');
    expect(area.maxLength).toBe(2000);
    expect(overlay.isOpen).toBe(true);
  });

  it('no-commit-during-composition', () => {
    const o = options();
    const overlay = new TextEditorOverlay(host());
    const area = overlay.open(o);
    area.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }));
    expect(overlay.composing).toBe(true);
    type(area, 'にほん');
    expect(press(area, 'Enter').defaultPrevented).toBe(false);
    press(area, 'Escape');
    expect(o.onCommit).not.toHaveBeenCalled();
    expect(o.onCancel).not.toHaveBeenCalled();
    area.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true, data: '日本' }));
    expect(overlay.composing).toBe(false);
    press(area, 'Enter', { isComposing: true });
    expect(o.onCommit).not.toHaveBeenCalled();
    type(area, '日本 🙂');
    press(area, 'Enter');
    expect(o.onCommit).toHaveBeenCalledWith('日本 🙂');
    expect(overlay.isOpen).toBe(false);
  });

  it('commit-stores-image-coords', () => {
    const engine = new AnnotationEngine({
      scale: 2,
      bounds: { x: 0, y: 0, width: 800, height: 600 },
      style,
      tool: 'text',
    });
    const el = host();
    const overlay = new TextEditorOverlay(el);
    wire(engine, overlay, 2);
    engine.pointerDown({ x: 200, y: 100 }, noMods);
    const area = el.querySelector('textarea') as HTMLTextAreaElement;
    expect(area.style.left).toBe('100px');
    type(area, 'İ ı ş ğ');
    press(area, 'Enter');
    expect(engine.doc.shapes).toEqual([
      {
        id: 1,
        kind: 'text',
        at: { x: 200, y: 100 },
        text: 'İ ı ş ğ',
        color: '#4C9AFF',
        fontPx: 36,
      },
    ]);
    expect(el.querySelector('textarea')).toBeNull();
  });

  it('commit-on-tool-change', () => {
    const engine = new AnnotationEngine({
      scale: 1,
      bounds: { x: 0, y: 0, width: 800, height: 600 },
      style,
      tool: 'text',
    });
    const el = host();
    const overlay = new TextEditorOverlay(el);
    wire(engine, overlay, 1);
    engine.pointerDown({ x: 30, y: 40 }, noMods);
    type(el.querySelector('textarea') as HTMLTextAreaElement, 'note');
    engine.setTool('rect');
    expect(overlay.isOpen).toBe(false);
    expect(engine.doc.shapes).toMatchObject([{ kind: 'text', at: { x: 30, y: 40 }, text: 'note' }]);
    expect(engine.snapshot.tool).toBe('rect');
  });

  it('Escape cancels and Shift+Enter keeps a newline', () => {
    const o = options();
    const overlay = new TextEditorOverlay(host());
    const area = overlay.open(o);
    expect(press(area, 'Enter', { shiftKey: true }).defaultPrevented).toBe(false);
    expect(o.onCommit).not.toHaveBeenCalled();
    press(area, 'Escape');
    expect(o.onCancel).toHaveBeenCalledTimes(1);
    expect(overlay.isOpen).toBe(false);
  });

  it('keys typed into the editor do not reach the overlay shortcuts', () => {
    const el = host();
    const outer = vi.fn();
    el.addEventListener('keydown', outer);
    const overlay = new TextEditorOverlay(el);
    const area = overlay.open(options());
    press(area, 'r');
    expect(outer).not.toHaveBeenCalled();
  });

  it('grows with its content', () => {
    const overlay = new TextEditorOverlay(host());
    const area = overlay.open(options());
    type(area, 'ab\nlonger line');
    expect(Number(area.rows)).toBe(2);
    expect(Number(area.cols)).toBe(12);
  });

  it('opening again replaces the editor without callbacks; close and commit are idempotent', () => {
    const first = options();
    const el = host();
    const overlay = new TextEditorOverlay(el);
    overlay.open(first);
    overlay.open(options());
    expect(el.querySelectorAll('textarea')).toHaveLength(1);
    overlay.close();
    overlay.close();
    overlay.commit();
    expect(first.onCommit).not.toHaveBeenCalled();
    expect(first.onCancel).not.toHaveBeenCalled();
    expect(overlay.isOpen).toBe(false);
  });
});
