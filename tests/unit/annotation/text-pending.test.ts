import { describe, expect, it, vi } from 'vitest';
import { TextEditorOverlay } from '../../../src/annotation/text-editor';
import type { MosaicMode } from '../../../src/annotation/types';
import { click, drag, engineWith } from '../../setup/engine';

const at = { x: 40, y: 30 };

function editing() {
  const engine = engineWith('text');
  click(engine, at);
  return engine;
}

describe('pending text', () => {
  it('starts with the first text typed and lasts until the edit ends', () => {
    for (const end of ['commitText', 'cancelText'] as const) {
      const engine = editing();
      expect(engine.snapshot.textPending).toBe(false);
      engine.textInput(false);
      expect(engine.snapshot.textPending).toBe(false);
      engine.textInput(true);
      expect(engine.snapshot.textPending).toBe(true);
      engine.textInput(false);
      expect(engine.snapshot.textPending).toBe(true);
      engine[end]('note');
      expect(engine.snapshot.textPending).toBe(false);
      click(engine, at);
      expect(engine.snapshot.textPending).toBe(false);
    }
  });

  it('notifies once and ignores input without an open edit', () => {
    const engine = engineWith('text');
    const listener = vi.fn();
    engine.subscribe(listener);
    engine.textInput(true);
    expect(engine.snapshot.textPending).toBe(false);
    expect(listener).not.toHaveBeenCalled();
    click(engine, at);
    listener.mockClear();
    engine.textInput(true);
    engine.textInput(true);
    expect(listener).toHaveBeenCalledTimes(1);
    expect(listener).toHaveBeenCalledWith(
      expect.objectContaining({ textPending: true }),
      engine.doc,
      null,
    );
  });

  it('endTextEdit keeps the typed text through the flush hook and does nothing without an edit', () => {
    const engine = editing();
    engine.setTextFlush(() => engine.commitText('kept'));
    engine.textInput(true);
    engine.endTextEdit();
    expect(engine.doc.shapes).toMatchObject([{ kind: 'text', text: 'kept', at }]);
    expect(engine.snapshot).toMatchObject({ editingText: null, textPending: false });
    const doc = engine.doc;
    engine.endTextEdit();
    expect(engine.doc).toBe(doc);
  });

  it('the text editor reports whether it holds text on every input', () => {
    const host = document.createElement('div');
    document.body.appendChild(host);
    const onInput = vi.fn();
    const area = new TextEditorOverlay(host).open({
      cssX: 0,
      cssY: 0,
      fontCssPx: 18,
      color: '#4C9AFF',
      onInput,
      onCommit: vi.fn(),
      onCancel: vi.fn(),
    });
    for (const value of ['a', '', ' ']) {
      area.value = value;
      area.dispatchEvent(new Event('input'));
    }
    expect(onInput.mock.calls).toEqual([[true], [false], [true]]);
    host.remove();
  });
});

describe('setDefaults', () => {
  it('applies to shapes created afterwards', () => {
    const engine = editing();
    engine.commitText('before');
    engine.setDefaults({ fontSizePt: 32, mosaicIntensity: 5 });
    click(engine, at);
    engine.commitText('after');
    engine.setTool('mosaic');
    engine.pointerDown({ x: 10, y: 10 }, { shift: false, alt: false, meta: false, ctrl: false });
    engine.pointerUp({ x: 60, y: 60 }, { shift: false, alt: false, meta: false, ctrl: false });
    expect(engine.doc.shapes).toMatchObject([{ fontPx: 20 }, { fontPx: 64 }, { block: 32 }]);
    expect(engine.snapshot.style).toMatchObject({ fontSizePt: 32, mosaicIntensity: 5 });
  });

  it('sets the mode of new mosaics and leaves it alone when none is given', () => {
    const engine = engineWith('mosaic');
    const draw = () => drag(engine, { x: 10, y: 10 }, { x: 60, y: 60 });
    engine.setDefaults({ fontSizePt: 18, mosaicIntensity: 6, mosaicMode: 'blur' });
    draw();
    const blurred = engine.doc;
    engine.setDefaults({ fontSizePt: 18, mosaicIntensity: 2 });
    draw();
    engine.setDefaults({ fontSizePt: 18, mosaicIntensity: 2, mosaicMode: 'solid' });
    draw();
    expect(engine.doc.shapes).toMatchObject([
      { mode: 'blur', block: 36 },
      { mode: 'blur', block: 24 },
      { mode: 'solid', color: '#FF5A5F' },
    ]);
    engine.undo();
    engine.undo();
    expect(engine.doc).toEqual(blurred);
  });

  it('keeps the font size an open text edit started with', () => {
    const engine = editing();
    engine.setDefaults({ fontSizePt: 32, mosaicIntensity: 5 });
    engine.commitText('typed at the old size');
    expect(engine.doc.shapes).toMatchObject([{ fontPx: 20 }]);
  });

  it('rejects the values the constructor rejects', () => {
    const engine = engineWith('text');
    for (const bad of [0, -1, Number.NaN, Number.POSITIVE_INFINITY]) {
      expect(() => engine.setDefaults({ fontSizePt: bad, mosaicIntensity: 5 })).toThrow(RangeError);
    }
    expect(() => engine.setDefaults({ fontSizePt: 18, mosaicIntensity: Number.NaN })).toThrow(
      RangeError,
    );
    const mosaicMode = 'frosted' as string as MosaicMode;
    expect(() => engine.setDefaults({ fontSizePt: 18, mosaicIntensity: 5, mosaicMode })).toThrow(
      RangeError,
    );
    expect(engine.snapshot.style).toMatchObject({ fontSizePt: 10, mosaicIntensity: 2 });
  });
});
