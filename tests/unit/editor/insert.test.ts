import { clearMocks } from '@tauri-apps/api/mocks';
import Konva from 'konva';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MAX_IMAGE_FILE_BYTES } from '../../../src/windows/editor/session';
import {
  drawRect,
  failure,
  flush,
  heldFile,
  imageFile,
  openEditor,
  savedAs,
  stubShot,
} from '../../setup/editor';
import { encodedImages } from '../../setup/images';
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

const refused = { kind: 'error', error: { messageKey: 'toast.imageInvalid' } };

describe('inserting an image', () => {
  it('adds a dropped or pasted file as one selected layer that undo removes', async () => {
    const { session } = await openEditor();
    await session.insertFile(imageFile());
    expect(session.view.snapshot).toMatchObject({ shapeCount: 1, tool: 'select', selected: 1 });
    session.undo();
    expect(session.view.snapshot.shapeCount).toBe(0);
  });

  it.each([
    ['another file type', new File(['text'], 'notes.txt', { type: 'text/plain' })],
    ['a file without a type', new File(['text'], 'notes')],
    [
      'a file over the limit',
      Object.defineProperty(imageFile(), 'size', { value: MAX_IMAGE_FILE_BYTES + 1 }),
    ],
  ])('refuses %s without reading it', async (_name, file) => {
    const { session, bridge } = await openEditor();
    const read = vi.spyOn(file, 'arrayBuffer');
    await session.insertFile(file);
    expect(read).not.toHaveBeenCalled();
    expect(session.view.notice).toMatchObject(refused);
    expect(session.view.snapshot.shapeCount).toBe(0);
    expect(bridge.dirty).not.toHaveBeenCalled();
  });

  it('reads a file exactly at the limit of 128 MiB', async () => {
    expect(MAX_IMAGE_FILE_BYTES).toBe(134_217_728);
    const { session } = await openEditor();
    const file = Object.defineProperty(imageFile(), 'size', { value: MAX_IMAGE_FILE_BYTES });
    await session.insertFile(file);
    expect(session.view.snapshot.shapeCount).toBe(1);
  });

  it('refuses an image that cannot be decoded and leaves the editor clean', async () => {
    const { session, bridge } = await openEditor();
    await session.insertFile(new File(['not a png'], 'a.png', { type: 'image/png' }));
    await flush();
    expect(session.view.notice).toMatchObject(refused);
    expect(session.view.snapshot.shapeCount).toBe(0);
    expect(bridge.dirty.mock.calls.at(-1)).toEqual([2, false]);
  });

  it('opens one dialog at a time and says nothing when it is cancelled', async () => {
    const { session, bridge } = await openEditor();
    session.selectTool('image');
    session.selectTool('image');
    await flush();
    expect(bridge.pickImage).toHaveBeenCalledTimes(1);
    expect(session.view.notice).toBeNull();
    bridge.pickImage.mockResolvedValueOnce(encodedImages.png.slice().buffer);
    await session.pickImage();
    expect(session.view.snapshot.shapeCount).toBe(1);
  });

  it('clears the message of a failed insert with the next one', async () => {
    const { session, bridge } = await openEditor();
    bridge.pickImage.mockRejectedValueOnce(failure('internal'));
    await session.pickImage();
    expect(session.view.notice).toMatchObject({ error: { code: 'internal' } });
    await session.insertFile(imageFile());
    expect(session.view.notice).toBeNull();
    bridge.pickImage.mockRejectedValueOnce(failure('internal'));
    await session.pickImage();
    expect(session.view.notice).not.toBeNull();
    const cancelled = session.pickImage();
    expect(session.view.notice).toBeNull();
    await cancelled;
  });

  it('puts the image into the middle of the part that is on the screen', async () => {
    const { session } = await openEditor();
    session.zoomIn();
    session.zoomIn();
    session.wheel({ x: 0, y: 0, deltaX: -160, deltaY: -120, deltaMode: 0, zooms: false });
    await session.insertFile(imageFile());
    const image = Konva.stages.at(-1)?.find('Image')[1] as Konva.Image;
    expect(Math.abs(image.x() + image.width() / 2 - 40)).toBeLessThanOrEqual(1);
    expect(Math.abs(image.y() + image.height() / 2 - 30)).toBeLessThanOrEqual(1);
  });

  it('is freed with the window', async () => {
    const { session } = await openEditor();
    await session.insertFile(imageFile());
    session.dispose();
    expect(shot.close).toHaveBeenCalledTimes(2);
    expect(session.root.childElementCount).toBe(0);
    expect(Konva.stages).toHaveLength(0);
  });

  it('inserts several files one after the other in their order', async () => {
    const { session } = await openEditor();
    const slow = heldFile();
    const first = session.insertFile(slow.file);
    const second = session.insertFile(imageFile());
    await flush();
    expect(session.view.snapshot.shapeCount).toBe(0);
    slow.finish();
    await Promise.all([first, second]);
    expect(session.view.snapshot).toMatchObject({ shapeCount: 2, selected: 2 });
  });
});

describe('an image that is still decoding', () => {
  it('counts as an unsaved change', async () => {
    const { session, bridge } = await openEditor();
    const slow = heldFile();
    const inserted = session.insertFile(slow.file);
    await flush();
    expect(bridge.dirty.mock.calls).toEqual([[1, true]]);
    slow.finish();
    await inserted;
  });

  it('is part of the file that is saved meanwhile', async () => {
    const { session, bridge } = await openEditor();
    const slow = heldFile();
    void session.insertFile(slow.file);
    const saved = session.exportImage('save');
    await flush();
    expect(bridge.exportImage).not.toHaveBeenCalled();
    slow.finish();
    await saved;
    expect(session.view.snapshot.shapeCount).toBe(1);
    const { revision } = bridge.exportImage.mock.calls[0]?.[0] ?? {};
    const reported = bridge.dirty.mock.calls.map(([sent]) => sent);
    expect(reported.slice(0, -1).at(-1)).toBe(revision);
    expect(bridge.dirty.mock.calls.at(-1)).toEqual([revision, false]);
  });

  it('is part of the file also when it arrives while the save waits for a report', async () => {
    const { session, bridge } = await openEditor();
    let answer: () => void = () => undefined;
    bridge.dirty.mockImplementationOnce(() => new Promise((resolve) => (answer = resolve)));
    drawRect(session);
    const saved = session.exportImage('save');
    await flush();
    const slow = heldFile();
    void session.insertFile(slow.file);
    answer();
    await flush();
    expect(bridge.exportImage).not.toHaveBeenCalled();
    slow.finish();
    await saved;
    expect(session.view.snapshot.shapeCount).toBe(2);
    expect(bridge.exportImage.mock.calls[0]?.[0].revision).toBe(4);
    expect(bridge.dirty.mock.calls.at(-1)).toEqual([4, false]);
  });

  it('keeps a window open while its file is still being chosen', async () => {
    const { session, bridge } = await openEditor();
    drawRect(session);
    let choose: (bytes: ArrayBuffer) => void = () => undefined;
    bridge.pickImage.mockImplementationOnce(() => new Promise((resolve) => (choose = resolve)));
    const picked = session.pickImage();
    bridge.exportImage.mockResolvedValueOnce(savedAs('New.png', { close: true }));
    await session.exportImage('save');
    expect(bridge.close).not.toHaveBeenCalled();
    choose(encodedImages.png.slice().buffer);
    await picked;
    expect(session.view.snapshot.shapeCount).toBe(2);
    expect(bridge.dirty.mock.calls.at(-1)?.[1]).toBe(true);
  });

  it('keeps a window open that was about to close after a save', async () => {
    const { session, bridge } = await openEditor();
    drawRect(session);
    const slow = heldFile();
    bridge.exportImage.mockImplementationOnce(() => {
      void session.insertFile(slow.file);
      return Promise.resolve(savedAs('New.png', { close: true }));
    });
    await session.exportImage('save');
    expect(bridge.close).not.toHaveBeenCalled();
    slow.finish();
  });

  it('stops a save and a close when it turns out to be invalid', async () => {
    for (const leave of ['save', 'close'] as const) {
      const { session, bridge } = await openEditor();
      const slow = heldFile();
      const broken = Object.assign(slow.file, {
        arrayBuffer: () => Promise.resolve(new ArrayBuffer(8)),
      });
      void session.insertFile(broken);
      await (leave === 'save' ? session.exportImage('save') : session.close());
      expect(bridge.exportImage).not.toHaveBeenCalled();
      expect(bridge.close).not.toHaveBeenCalled();
      expect(session.view.notice).toMatchObject(refused);
    }
  });
});
