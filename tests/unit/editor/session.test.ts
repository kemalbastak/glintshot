import { clearMocks } from '@tauri-apps/api/mocks';
import Konva from 'konva';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AssetStore } from '../../../src/annotation';
import type { EditorExportView } from '../../../src/ipc/types';
import type { EditorSession } from '../../../src/windows/editor/session';
import {
  dragOnImage,
  drawRect,
  editorView,
  failure,
  flush,
  imageFile,
  makeEditor,
  onImage,
  openEditor,
  savedAs,
  stubShot,
  textArea,
  write,
} from '../../setup/editor';
import { installKonvaStub } from '../../setup/konva-stub';

let restoreKonva: () => void;
let shot: ReturnType<typeof stubShot>;

beforeEach(() => {
  restoreKonva = installKonvaStub();
  shot = stubShot();
});

afterEach(() => {
  for (const stage of [...Konva.stages]) stage.destroy();
  document.body.replaceChildren();
  restoreKonva();
  vi.unstubAllGlobals();
  clearMocks();
});

type Made = Awaited<ReturnType<typeof openEditor>>;

function heldDirty({ bridge }: Made) {
  const answers: Array<{ answer(): void; fail(): void }> = [];
  bridge.dirty.mockImplementation(
    () =>
      new Promise<void>((resolve, reject) => {
        answers.push({ answer: resolve, fail: () => reject(failure('internal')) });
      }),
  );
  return answers;
}

function heldExport({ bridge }: Made) {
  let resolve: (view: EditorExportView) => void = () => undefined;
  bridge.exportImage.mockImplementationOnce(
    () => new Promise<EditorExportView>((done) => (resolve = done)),
  );
  return { answer: (view: EditorExportView) => resolve(view) };
}

const reports = ({ bridge }: Made) => bridge.dirty.mock.calls;
const exportMeta = ({ bridge }: Made, call = 0) => bridge.exportImage.mock.calls[call]?.[0];

describe('opening an editor', () => {
  it('loads the pixels of its shot and acknowledges the paint two frames later', async () => {
    const ticks: FrameRequestCallback[] = [];
    vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) =>
      ticks.push(callback),
    );
    const { session, bridge } = makeEditor();
    const started = session.start();
    await vi.waitFor(() => expect(session.view.phase).toBe('ready'));
    expect(shot.fetchPixels).toHaveBeenCalledExactlyOnceWith('glintshot://localhost/shot/7/pixels');
    expect(session.view).toMatchObject({ size: { width: 160, height: 120 }, zoom: 1 });
    expect(session.root.querySelectorAll('canvas')).toHaveLength(2);
    ticks.splice(0).forEach((tick) => tick(0));
    await flush();
    expect(bridge.painted).not.toHaveBeenCalled();
    ticks.splice(0).forEach((tick) => tick(16));
    await started;
    expect(bridge.painted).toHaveBeenCalledTimes(1);
    expect(bridge.dirty).not.toHaveBeenCalled();
  });

  it('asks for its image exactly once', async () => {
    const { session, bridge } = await openEditor();
    await session.start();
    expect(bridge.open).toHaveBeenCalledTimes(1);
  });

  it.each([
    ['the editor is gone', 'open'],
    ['the pixels are gone', 'pixels'],
  ])('shows an error that can only be closed when %s', async (_name, step) => {
    const { session, bridge } = makeEditor();
    if (step === 'open') bridge.open.mockRejectedValueOnce(failure('not-found'));
    else shot.fetchPixels.mockResolvedValueOnce(new Response(null, { status: 404 }));
    await session.start();
    expect(session.view).toMatchObject({ phase: 'failed', failure: { code: 'not-found' } });
    expect(bridge.report).toHaveBeenCalledTimes(1);
    expect(bridge.painted).not.toHaveBeenCalled();
    expect(session.root.querySelector('canvas')).toBeNull();
    await session.close();
    expect(bridge.close).toHaveBeenCalledTimes(1);
  });

  it('stays usable when only the acknowledgement fails', async () => {
    const { session, bridge } = makeEditor();
    bridge.painted.mockRejectedValueOnce(failure('internal'));
    await session.start();
    expect(session.view.phase).toBe('ready');
    expect(bridge.report).toHaveBeenCalledTimes(1);
  });

  it('frees its images when the page goes away, also while it still loads', async () => {
    const { session } = await openEditor();
    session.dispose();
    expect(shot.close).toHaveBeenCalledTimes(1);
    expect(session.root.querySelector('canvas')).toBeNull();
    const late = makeEditor();
    const started = late.session.start();
    late.session.dispose();
    await started;
    expect(shot.close).toHaveBeenCalledTimes(2);
    expect(late.bridge.painted).not.toHaveBeenCalled();
  });

  it('leaves no image, canvas or stage behind after ten windows', async () => {
    const disposed = vi.spyOn(AssetStore.prototype, 'dispose');
    for (let cycle = 1; cycle <= 10; cycle += 1) {
      const { session } = await openEditor();
      await session.insertFile(imageFile());
      expect(shot.close).toHaveBeenCalledTimes(2 * (cycle - 1));
      session.dispose();
      expect(disposed).toHaveBeenCalledTimes(cycle);
      expect(shot.close).toHaveBeenCalledTimes(2 * cycle);
      expect(session.root.childElementCount).toBe(0);
      expect(Konva.stages).toHaveLength(0);
    }
    disposed.mockRestore();
  });

  it('starts with the defaults of the settings', async () => {
    const tools = { color: '#FF5A5F', stroke: 7, tool: 'rect' } as const;
    const { session } = await openEditor(editorView({ scale: 1, tools }));
    expect(session.view.snapshot).toMatchObject({ tool: 'rect', style: { color: '#FF5A5F' } });
    dragOnImage(session, [20, 20], [60, 50]);
    const drawn = Konva.stages.at(-1)?.find('Rect')[0] as Konva.Rect;
    expect([drawn.stroke(), drawn.strokeWidth()]).toEqual(['#FF5A5F', 7]);
  });
});

describe('unsaved changes', () => {
  it('reports every change of the document and is clean again after undo', async () => {
    const made = await openEditor();
    drawRect(made.session);
    await flush();
    made.session.undo();
    await flush();
    made.session.redo();
    await flush();
    expect(reports(made)).toEqual([
      [1, true],
      [2, false],
      [3, true],
    ]);
  });

  it('keeps one report in flight and sends only the latest state after it', async () => {
    const made = await openEditor();
    const answers = heldDirty(made);
    drawRect(made.session);
    made.session.undo();
    made.session.redo();
    await flush();
    expect(reports(made)).toEqual([[1, true]]);
    answers[0]?.answer();
    await flush();
    expect(reports(made)).toEqual([
      [1, true],
      [3, true],
    ]);
  });

  it('open_text_edit_is_dirty', async () => {
    const made = await openEditor();
    write(made.session, 'a');
    await flush();
    expect(reports(made)).toEqual([[1, true]]);
    textArea(made.session).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    await flush();
    expect(reports(made)).toEqual([
      [1, true],
      [2, false],
    ]);
  });

  it('is clean again when the saved drawing is made a second time', async () => {
    const made = await openEditor();
    drawRect(made.session);
    await made.session.exportImage('save');
    made.session.undo();
    drawRect(made.session);
    await flush();
    expect(reports(made).at(-1)).toEqual([3, false]);
  });

  it('a thickness drag on a shape is a change only when it is let go', async () => {
    const made = await openEditor();
    const { session, bridge } = made;
    drawRect(session);
    session.selectTool('select');
    dragOnImage(session, [20, 35], [20, 35]);
    await session.exportImage('save');
    await flush();
    const saved = reports(made).length;
    bridge.rememberTool.mockClear();
    for (const pt of [5, 18, 30]) session.previewStroke(pt);
    await flush();
    expect(reports(made)).toHaveLength(saved);
    expect(bridge.rememberTool).not.toHaveBeenCalled();
    session.setStroke(30);
    await flush();
    expect(reports(made).slice(saved)).toEqual([[2, true]]);
    expect(session.view.snapshot.selectedStroke).toBe(30);
    expect(bridge.rememberTool).toHaveBeenCalledTimes(1);
    expect(bridge.rememberTool.mock.lastCall?.[0].stroke).toBe(30);
  });

  it('says nothing about a selection or a colour', async () => {
    const made = await openEditor();
    made.session.setColor('#4C9AFF');
    made.session.setStroke(2);
    made.session.selectTool('select');
    await flush();
    expect(reports(made)).toEqual([]);
  });
});

describe('saving', () => {
  it('waits for the report of the exported revision', async () => {
    const made = await openEditor();
    const answers = heldDirty(made);
    drawRect(made.session);
    const saved = made.session.exportImage('save');
    await flush();
    expect(made.bridge.exportImage).not.toHaveBeenCalled();
    answers[0]?.answer();
    await flush();
    expect(exportMeta(made)).toEqual({
      width: 160,
      height: 120,
      scale: 2,
      revision: 1,
      action: 'save',
      thenClose: false,
    });
    expect(made.bridge.exportImage.mock.calls[0]?.[1]).toHaveLength(160 * 120 * 4);
    await flush();
    answers[1]?.answer();
    await saved;
  });

  it('puts an open text into the image and waits for its report first', async () => {
    const made = await openEditor();
    const answers = heldDirty(made);
    write(made.session, 'note');
    const saved = made.session.exportImage('save');
    answers[0]?.answer();
    await flush();
    expect(reports(made)).toEqual([
      [1, true],
      [2, true],
    ]);
    expect(made.session.view.snapshot).toMatchObject({ shapeCount: 1, editingText: null });
    expect(made.bridge.exportImage).not.toHaveBeenCalled();
    answers[1]?.answer();
    await flush();
    expect(exportMeta(made)?.revision).toBe(2);
    answers[2]?.answer();
    await saved;
  });

  it('is clean afterwards and stays open without the close setting', async () => {
    const made = await openEditor();
    drawRect(made.session);
    made.bridge.exportImage.mockResolvedValueOnce(savedAs('New.png'));
    await made.session.exportImage('save');
    expect(reports(made).at(-1)).toEqual([1, false]);
    expect(made.bridge.close).not.toHaveBeenCalled();
    expect(made.session.view.notice).toEqual({ kind: 'saved', fileName: 'New.png' });
    made.session.undo();
    await flush();
    expect(reports(made).at(-1)).toEqual([2, true]);
    made.session.redo();
    await flush();
    expect(reports(made).at(-1)).toEqual([3, false]);
  });

  it('closes an unchanged editor after its last report and stays usable when it remains', async () => {
    const made = await openEditor();
    drawRect(made.session);
    await flush();
    const answers = heldDirty(made);
    made.bridge.exportImage.mockResolvedValueOnce(savedAs('New.png', { close: true }));
    const saved = made.session.exportImage('save');
    await vi.waitFor(() => expect(answers).toHaveLength(1));
    expect(made.bridge.close).not.toHaveBeenCalled();
    answers[0]?.answer();
    await saved;
    expect(made.bridge.close).toHaveBeenCalledTimes(1);
    expect(made.session.view).toMatchObject({ phase: 'ready', exporting: false });
    drawRect(made.session);
    expect(made.session.view.snapshot.shapeCount).toBe(2);
  });

  it('stays open for an edit that is made while the last report is under way', async () => {
    const made = await openEditor();
    drawRect(made.session);
    await flush();
    const answers = heldDirty(made);
    made.bridge.exportImage.mockResolvedValueOnce(savedAs('New.png', { close: true }));
    const saved = made.session.exportImage('save');
    await vi.waitFor(() => expect(answers).toHaveLength(1));
    drawRect(made.session);
    answers[0]?.answer();
    await flush();
    answers[1]?.answer();
    await saved;
    expect(reports(made).at(-1)).toEqual([2, true]);
    expect(made.bridge.close).not.toHaveBeenCalled();
  });

  it.each<[string, () => Promise<EditorExportView>]>([
    ['works', () => Promise.resolve(savedAs('New.png', { close: true }))],
    ['fails', () => Promise.reject(failure('save-failed'))],
  ])('is silent when the page goes away during an export that %s', async (_name, end) => {
    const made = await openEditor();
    drawRect(made.session);
    const listener = vi.fn();
    made.session.subscribe(listener);
    made.bridge.exportImage.mockImplementationOnce(() => {
      made.session.dispose();
      listener.mockClear();
      return end();
    });
    await made.session.exportImage('save');
    expect(made.bridge.exportImage).toHaveBeenCalledTimes(1);
    expect(listener).not.toHaveBeenCalled();
    expect(reports(made)).toEqual([[1, true]]);
    expect(made.bridge.close).not.toHaveBeenCalled();
    expect(made.bridge.report).not.toHaveBeenCalled();
  });

  it('edit_during_export_keeps_window_open', async () => {
    const made = await openEditor();
    drawRect(made.session);
    const exported = heldExport(made);
    const saved = made.session.exportImage('save');
    await vi.waitFor(() => expect(made.bridge.exportImage).toHaveBeenCalled());
    drawRect(made.session);
    exported.answer(savedAs('New.png', { clean: false, close: true }));
    await saved;
    expect(made.bridge.close).not.toHaveBeenCalled();
    expect(reports(made).at(-1)).toEqual([2, true]);
    expect(made.session.view.notice).toEqual({ kind: 'saved', fileName: 'New.png' });
    made.session.undo();
    await flush();
    expect(reports(made).at(-1)).toEqual([3, false]);
  });

  it.each(['', 'x'])('text_edit_opened_during_export_keeps_window_open: "%s"', async (text) => {
    const made = await openEditor();
    drawRect(made.session);
    const exported = heldExport(made);
    const saved = made.session.exportImage('save');
    await vi.waitFor(() => expect(made.bridge.exportImage).toHaveBeenCalled());
    write(made.session, text);
    exported.answer(savedAs('New.png', { close: true }));
    await saved;
    expect(made.bridge.close).not.toHaveBeenCalled();
    expect(textArea(made.session).value).toBe(text);
  });

  it('a_drag_or_an_open_crop_during_export_keeps_window_open', async () => {
    for (const start of [
      (session: EditorSession) => session.pointerDown(onImage(30, 30)),
      (session: EditorSession) => session.selectTool('crop'),
    ]) {
      const made = await openEditor();
      drawRect(made.session);
      const exported = heldExport(made);
      const saved = made.session.exportImage('save');
      await vi.waitFor(() => expect(made.bridge.exportImage).toHaveBeenCalled());
      start(made.session);
      exported.answer(savedAs('New.png', { close: true }));
      await saved;
      expect(made.bridge.close).not.toHaveBeenCalled();
    }
  });

  it('runs one export at a time', async () => {
    const made = await openEditor();
    const exported = heldExport(made);
    const saved = made.session.exportImage('save');
    expect(made.session.view.exporting).toBe(true);
    await vi.waitFor(() => expect(made.bridge.exportImage).toHaveBeenCalled());
    await made.session.exportImage('copy');
    expect(made.bridge.exportImage).toHaveBeenCalledTimes(1);
    exported.answer(savedAs('New.png'));
    await saved;
    expect(made.session.view.exporting).toBe(false);
  });

  it('copies without touching the unsaved state', async () => {
    const made = await openEditor();
    drawRect(made.session);
    made.bridge.exportImage.mockResolvedValueOnce({ kind: 'copied' });
    await made.session.exportImage('copy');
    expect(exportMeta(made)?.action).toBe('copy');
    expect(reports(made)).toEqual([[1, true]]);
    expect(made.session.view.notice).toEqual({ kind: 'copied' });
  });

  it('says nothing after a cancelled dialog and shows every other failure', async () => {
    const made = await openEditor();
    made.bridge.exportImage.mockRejectedValueOnce(failure('dialog-cancelled'));
    await made.session.exportImage('saveAs');
    expect(made.session.view.notice).toBeNull();
    made.bridge.exportImage.mockRejectedValueOnce(failure('clipboard-failed'));
    await made.session.exportImage('copy');
    expect(made.session.view.notice).toMatchObject({
      kind: 'error',
      error: { code: 'clipboard-failed' },
    });
    const again = made.session.exportImage('copy');
    expect(made.session.view.notice).toBeNull();
    await again;
    made.session.dismissNotice();
    expect(made.session.view.notice).toBeNull();
  });

  it('halves a retina export when the settings ask for it', async () => {
    const made = await openEditor(editorView({ tools: { saveRetina2x: false } }));
    await made.session.exportImage('copy');
    expect(exportMeta(made)).toMatchObject({ width: 80, height: 60, scale: 2 });
  });
});

describe('a save that finishes later', () => {
  async function withFailedSave() {
    const made = await openEditor();
    drawRect(made.session);
    made.bridge.exportImage.mockRejectedValueOnce(failure('save-failed'));
    await made.session.exportImage('save');
    expect(made.session.view.notice).toMatchObject({ error: { code: 'save-failed' } });
    expect(reports(made)).toEqual([[1, true]]);
    return made;
  }
  const late = { revision: 1, fileName: 'Late.png', clean: true, close: true };

  it('makes the editor clean and closes it', async () => {
    const made = await withFailedSave();
    await made.session.savedLater(late);
    expect(reports(made).at(-1)).toEqual([1, false]);
    expect(made.session.view.notice).toEqual({ kind: 'saved', fileName: 'Late.png' });
    expect(made.bridge.close).toHaveBeenCalledTimes(1);
  });

  it('keeps an editor that changed in the meantime', async () => {
    const made = await withFailedSave();
    drawRect(made.session);
    await made.session.savedLater({ ...late, clean: false });
    expect(reports(made).at(-1)).toEqual([2, true]);
    expect(made.bridge.close).not.toHaveBeenCalled();
    made.session.undo();
    await flush();
    expect(reports(made).at(-1)).toEqual([3, false]);
  });

  it('is remembered for each failed save and leaves the window open unless told to close', async () => {
    const made = await withFailedSave();
    drawRect(made.session);
    made.bridge.exportImage.mockRejectedValueOnce(failure('save-failed'));
    await made.session.exportImage('save');
    await made.session.savedLater({ ...late, clean: false });
    expect(reports(made).at(-1)).toEqual([2, true]);
    await made.session.savedLater({ ...late, revision: 2, close: false });
    expect(reports(made).at(-1)).toEqual([2, false]);
    expect(made.bridge.close).not.toHaveBeenCalled();
  });

  it('does not close the window under a running export', async () => {
    const made = await withFailedSave();
    const exported = heldExport(made);
    const copied = made.session.exportImage('copy');
    await vi.waitFor(() => expect(made.bridge.exportImage).toHaveBeenCalledTimes(2));
    await made.session.savedLater(late);
    exported.answer({ kind: 'copied' });
    await copied;
    expect(made.bridge.close).not.toHaveBeenCalled();
  });

  it('repeats its own state when it does not know the saved one', async () => {
    const made = await withFailedSave();
    await made.session.savedLater({ ...late, revision: 9 });
    expect(reports(made)).toEqual([
      [1, true],
      [1, true],
    ]);
    expect(made.bridge.close).not.toHaveBeenCalled();
  });

  it('changes nothing when a newer state was saved since', async () => {
    const made = await withFailedSave();
    drawRect(made.session);
    await made.session.exportImage('save');
    await made.session.savedLater(late);
    expect(reports(made).at(-1)).toEqual([2, false]);
    expect(made.session.view.notice).toEqual({ kind: 'saved', fileName: 'Shot.png' });
    expect(made.bridge.close).not.toHaveBeenCalled();
  });
});

describe('closing', () => {
  it('waits for the pending report and flushes an open text', async () => {
    const made = await openEditor();
    const answers = heldDirty(made);
    write(made.session, 'note');
    const closed = made.session.close();
    answers[0]?.answer();
    await flush();
    expect(made.bridge.close).not.toHaveBeenCalled();
    answers[1]?.answer();
    await closed;
    expect(made.bridge.close).toHaveBeenCalledTimes(1);
    expect(made.session.view.snapshot.shapeCount).toBe(1);
  });

  it('does not close when Rust never learned about the unsaved changes', async () => {
    const made = await openEditor();
    made.bridge.dirty.mockRejectedValue(failure('internal'));
    drawRect(made.session);
    await made.session.close();
    expect(made.bridge.close).not.toHaveBeenCalled();
    expect(made.session.view.notice).toMatchObject({ kind: 'error' });
    made.bridge.dirty.mockResolvedValue(undefined);
    await made.session.close();
    expect(reports(made).at(-1)).toEqual([1, true]);
    expect(made.bridge.close).toHaveBeenCalledTimes(1);
  });

  it('closes an unchanged image although its last report failed', async () => {
    const made = await openEditor();
    made.bridge.dirty.mockRejectedValue(failure('internal'));
    drawRect(made.session);
    made.session.undo();
    await made.session.close();
    expect(made.bridge.close).toHaveBeenCalledTimes(1);
  });

  it('asks once when a save that closes the window ends during the request', async () => {
    const made = await openEditor();
    drawRect(made.session);
    const exported = heldExport(made);
    const saved = made.session.exportImage('save');
    const closed = made.session.close();
    await vi.waitFor(() => expect(made.bridge.exportImage).toHaveBeenCalled());
    exported.answer(savedAs('New.png', { close: true }));
    await Promise.all([saved, closed]);
    expect(made.bridge.close).toHaveBeenCalledTimes(1);
  });

  it('asks once at a time and shows why it failed', async () => {
    const made = await openEditor();
    made.bridge.close.mockRejectedValueOnce(failure('internal'));
    await Promise.all([made.session.close(), made.session.close()]);
    expect(made.bridge.close).toHaveBeenCalledTimes(1);
    expect(made.session.view.notice).toMatchObject({ error: { code: 'internal' } });
  });

  it('waits for a running export', async () => {
    const made = await openEditor();
    const exported = heldExport(made);
    const saved = made.session.exportImage('save');
    const closed = made.session.close();
    await flush();
    expect(made.bridge.close).not.toHaveBeenCalled();
    exported.answer(savedAs('New.png'));
    await Promise.all([saved, closed]);
    expect(made.bridge.close).toHaveBeenCalledTimes(1);
  });

  it('saves an open text on request and then closes', async () => {
    const made = await openEditor();
    write(made.session, 'note');
    made.bridge.exportImage.mockResolvedValueOnce(savedAs('New.png', { close: true }));
    await made.session.saveRequested({ thenClose: true });
    expect(made.session.view.snapshot.shapeCount).toBe(1);
    expect(exportMeta(made)).toMatchObject({ action: 'save', thenClose: true });
    expect(made.bridge.close).toHaveBeenCalledTimes(1);
  });

  it('saves on request after a running copy', async () => {
    const made = await openEditor();
    drawRect(made.session);
    const copied = heldExport(made);
    const copy = made.session.exportImage('copy');
    await vi.waitFor(() => expect(made.bridge.exportImage).toHaveBeenCalled());
    made.bridge.exportImage.mockResolvedValueOnce(savedAs('New.png', { close: true }));
    const requested = made.session.saveRequested({ thenClose: true });
    await flush();
    expect(made.bridge.exportImage).toHaveBeenCalledTimes(1);
    copied.answer({ kind: 'copied' });
    await Promise.all([copy, requested]);
    expect(exportMeta(made, 1)).toMatchObject({ action: 'save', thenClose: true });
    expect(made.bridge.close).toHaveBeenCalledTimes(1);
  });

  it('saves on request after a copy that started while it waited', async () => {
    const made = await openEditor();
    const answers = heldDirty(made);
    drawRect(made.session);
    const requested = made.session.saveRequested({ thenClose: true });
    made.bridge.exportImage.mockResolvedValueOnce({ kind: 'copied' });
    made.bridge.exportImage.mockResolvedValueOnce(savedAs('New.png', { close: true }));
    const copy = made.session.exportImage('copy');
    made.bridge.dirty.mockResolvedValue(undefined);
    answers[0]?.answer();
    await Promise.all([copy, requested]);
    expect(made.bridge.exportImage.mock.calls.map(([{ action }]) => action)).toEqual([
      'copy',
      'save',
    ]);
    expect(made.bridge.close).toHaveBeenCalledTimes(1);
  });

  it('saves a clean image on request when it stays open', async () => {
    const made = await openEditor();
    await made.session.saveRequested({ thenClose: false });
    expect(exportMeta(made)).toMatchObject({ action: 'save', thenClose: false });
    expect(made.bridge.close).not.toHaveBeenCalled();
  });

  it('closes after the requested save although a crop was left open', async () => {
    const made = await openEditor();
    drawRect(made.session);
    made.session.selectTool('crop');
    dragOnImage(made.session, [40, 30], [100, 70]);
    made.bridge.exportImage.mockResolvedValueOnce(savedAs('New.png', { close: true }));
    await made.session.saveRequested({ thenClose: true });
    expect(exportMeta(made)).toMatchObject({ width: 160, height: 120 });
    expect(made.bridge.close).toHaveBeenCalledTimes(1);
  });

  it('closes on request without a second file when the running save was enough', async () => {
    const made = await openEditor();
    drawRect(made.session);
    const exported = heldExport(made);
    const saved = made.session.exportImage('save');
    await vi.waitFor(() => expect(made.bridge.exportImage).toHaveBeenCalled());
    const requested = made.session.saveRequested({ thenClose: true });
    exported.answer(savedAs('New.png'));
    await Promise.all([saved, requested]);
    expect(made.bridge.exportImage).toHaveBeenCalledTimes(1);
    expect(made.bridge.close).toHaveBeenCalledTimes(1);
  });
});
