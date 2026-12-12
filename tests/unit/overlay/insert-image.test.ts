import { clearMocks } from '@tauri-apps/api/mocks';
import Konva from 'konva';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { GlintError } from '../../../src/ipc/errors';
import type { OverlaySession } from '../../../src/windows/overlay/session';
import { ENCODED_SIZE, bitmapOf, encodedImages, pngHeader } from '../../setup/images';
import { installKonvaStub } from '../../setup/konva-stub';
import { beginEvent, makeSession, stubFrames } from '../../setup/overlay';

const { png } = encodedImages;
const decoded: ImageBitmap[] = [];
const decode = vi.fn<(image: Blob) => Promise<ImageBitmap>>();
let restoreKonva: () => void;

beforeEach(() => {
  restoreKonva = installKonvaStub();
  stubFrames();
  const decodeFrame = globalThis.createImageBitmap as (image: ImageBitmapSource) => unknown;
  decoded.length = 0;
  decode.mockReset();
  decode.mockImplementation(() => {
    const bitmap = bitmapOf(ENCODED_SIZE.width, ENCODED_SIZE.height);
    decoded.push(bitmap);
    return Promise.resolve(bitmap);
  });
  vi.stubGlobal('createImageBitmap', (image: ImageBitmapSource) =>
    image instanceof Blob ? decode(image) : decodeFrame(image),
  );
});

afterEach(() => {
  for (const stage of [...Konva.stages]) stage.destroy();
  document.body.replaceChildren();
  restoreKonva();
  vi.unstubAllGlobals();
  clearMocks();
});

const at = (clientX: number, clientY: number) => ({
  clientX,
  clientY,
  shiftKey: false,
  altKey: false,
  metaKey: false,
  ctrlKey: false,
});

function drag(session: OverlaySession, from: [number, number], to: [number, number]): void {
  session.pointerDown(at(...from));
  session.pointerMove(at(...to));
  session.pointerUp(at(...to));
}

async function selected() {
  const made = makeSession();
  await made.session.begin(beginEvent());
  drag(made.session, [10, 10], [60, 40]);
  return made;
}

function openDialog({ bridge }: ReturnType<typeof makeSession>) {
  let choose: (bytes: ArrayBuffer) => void = () => undefined;
  let refuse: (error: GlintError) => void = () => undefined;
  bridge.pickImage.mockImplementationOnce(
    () =>
      new Promise<ArrayBuffer>((resolve, reject) => {
        choose = resolve;
        refuse = reject;
      }),
  );
  return {
    choose: (bytes: Uint8Array<ArrayBuffer> = png) => choose(bytes.slice().buffer),
    refuse: (code: GlintError['code']) => refuse(new GlintError(code, `error.${code}`, {})),
  };
}

const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

describe('insert image in the overlay', () => {
  it('asks for a file and inserts the image selected in the middle of the selection', async () => {
    const { session, bridge } = await selected();
    bridge.pickImage.mockResolvedValueOnce(png.slice().buffer);
    session.toggleTool('image');
    await vi.waitFor(() => expect(session.view.snapshot.shapeCount).toBe(1));
    expect(bridge.pickImage).toHaveBeenCalledTimes(1);
    expect(session.view.snapshot).toMatchObject({ tool: 'select', canDelete: true });
    expect(bridge.rememberTool.mock.calls.map(([state]) => state.tool)).toEqual(['select']);
    session.undo();
    expect(session.view.snapshot).toMatchObject({ shapeCount: 0, canDelete: false });
  });

  it('opens one dialog however often the key or the button is used', async () => {
    const made = await selected();
    const { session, bridge } = made;
    const dialog = openDialog(made);
    session.keyDown(new KeyboardEvent('keydown', { key: 'i', code: 'KeyI' }));
    session.keyDown(new KeyboardEvent('keydown', { key: 'i', code: 'KeyI' }));
    session.toggleTool('image');
    expect(bridge.pickImage).toHaveBeenCalledTimes(1);
    dialog.choose();
    await vi.waitFor(() => expect(session.view.snapshot.shapeCount).toBe(1));
    session.toggleTool('image');
    expect(bridge.pickImage).toHaveBeenCalledTimes(2);
  });

  it('opens no second dialog before the chosen image is inserted', async () => {
    const { session, bridge } = await selected();
    let deliver: () => void = () => undefined;
    decode.mockImplementationOnce(
      () =>
        new Promise<ImageBitmap>((resolve) => {
          deliver = () => resolve(bitmapOf(ENCODED_SIZE.width, ENCODED_SIZE.height));
        }),
    );
    bridge.pickImage.mockResolvedValue(png.slice().buffer);
    session.toggleTool('image');
    await vi.waitFor(() => expect(decode).toHaveBeenCalledTimes(1));
    session.toggleTool('image');
    await settled();
    expect(bridge.pickImage).toHaveBeenCalledTimes(1);
    deliver();
    await vi.waitFor(() => expect(session.view.snapshot.shapeCount).toBe(1));
  });

  it('opens no dialog without a selection', async () => {
    const { session, bridge } = makeSession();
    await session.begin(beginEvent());
    session.toggleTool('image');
    expect(bridge.pickImage).not.toHaveBeenCalled();
  });

  it('changes nothing when the dialog is cancelled', async () => {
    const made = await selected();
    const { session, bridge } = made;
    session.toggleTool('rect');
    const dialog = openDialog(made);
    session.toggleTool('image');
    dialog.refuse('dialog-cancelled');
    await settled();
    expect(session.view.error).toBeNull();
    expect(session.view.snapshot).toMatchObject({ tool: 'rect', shapeCount: 0 });
    expect(bridge.report).not.toHaveBeenCalled();
    expect(bridge.cancel).not.toHaveBeenCalled();
  });

  it('shows why a file cannot be inserted until the user goes on', async () => {
    const { session, bridge } = await selected();
    const invalid = { code: 'image-invalid', messageKey: 'toast.imageInvalid' };
    const refusals = [
      () => bridge.pickImage.mockResolvedValueOnce(pngHeader(3_561, 14_041).buffer),
      () =>
        bridge.pickImage.mockRejectedValueOnce(
          new GlintError('image-invalid', 'error.image-invalid', {}),
        ),
    ];
    for (const refuse of refusals) {
      refuse();
      session.toggleTool('image');
      await vi.waitFor(() => expect(session.view.error).toMatchObject(invalid));
      expect(session.view.snapshot.shapeCount).toBe(0);
      session.pointerDown(at(30, 25));
      session.pointerUp(at(30, 25));
      expect(session.view.error).toBeNull();
    }
    expect(decode).not.toHaveBeenCalled();
    expect(bridge.report).toHaveBeenCalledTimes(refusals.length);
  });

  it('clears the message while the user picks another file', async () => {
    const made = await selected();
    const { session, bridge } = made;
    bridge.pickImage.mockResolvedValueOnce(pngHeader(3_561, 14_041).buffer);
    session.toggleTool('image');
    await vi.waitFor(() => expect(session.view.error?.code).toBe('image-invalid'));
    const dialog = openDialog(made);
    session.toggleTool('image');
    expect(session.view.error).toBeNull();
    dialog.refuse('dialog-cancelled');
    await settled();
    expect(session.view.error).toBeNull();
  });

  it('keeps the message of a failed finish', async () => {
    const { session, bridge } = await selected();
    bridge.finish.mockRejectedValue(new GlintError('too-large', 'error.too-large', {}));
    await session.finish('done');
    session.pointerDown(at(30, 25));
    expect(session.view.error?.code).toBe('too-large');
  });

  it('capture_end_disposes_assets', async () => {
    const { session, bridge } = await selected();
    bridge.pickImage.mockResolvedValue(png.slice().buffer);
    session.toggleTool('image');
    await vi.waitFor(() => expect(session.view.snapshot.shapeCount).toBe(1));
    expect(decoded[0]?.close).not.toHaveBeenCalled();
    session.captureEnded({ captureId: 4, reason: 'cancelled' });
    expect(decoded[0]?.close).toHaveBeenCalledTimes(1);
  });

  it('drops a file that is chosen after the capture has ended', async () => {
    const made = await selected();
    const { session, bridge } = made;
    const dialog = openDialog(made);
    session.toggleTool('image');
    session.captureEnded({ captureId: 4, reason: 'displayChanged' });
    await session.begin(beginEvent({ captureId: 5 }));
    drag(session, [10, 10], [60, 40]);
    dialog.choose();
    await settled();
    expect(decode).not.toHaveBeenCalled();
    expect(session.view).toMatchObject({ error: null, snapshot: { shapeCount: 0 } });

    const late = openDialog(made);
    session.toggleTool('image');
    session.captureEnded({ captureId: 5, reason: 'cancelled' });
    late.refuse('capture-inactive');
    await settled();
    expect(session.view.error).toBeNull();
    expect(bridge.report).not.toHaveBeenCalled();
  });

  it('frees an image that is still decoding when the capture ends', async () => {
    const { session, bridge } = await selected();
    const bitmap = bitmapOf(ENCODED_SIZE.width, ENCODED_SIZE.height);
    let deliver: (bitmap: ImageBitmap) => void = () => undefined;
    decode.mockImplementationOnce(() => new Promise<ImageBitmap>((resolve) => (deliver = resolve)));
    bridge.pickImage.mockResolvedValueOnce(png.slice().buffer);
    session.toggleTool('image');
    await vi.waitFor(() => expect(decode).toHaveBeenCalledTimes(1));
    session.captureEnded({ captureId: 4, reason: 'cancelled' });
    deliver(bitmap);
    await settled();
    expect(bitmap.close).toHaveBeenCalledTimes(1);
    expect(session.view.error).toBeNull();
    expect(bridge.report).not.toHaveBeenCalled();
  });

  it('drops the file when another monitor took the selection', async () => {
    const made = await selected();
    const { session } = made;
    const dialog = openDialog(made);
    session.toggleTool('image');
    session.selectionClaimed({ captureId: 4, monitorId: 2 });
    dialog.choose();
    await settled();
    expect(decode).not.toHaveBeenCalled();
    expect(session.view).toMatchObject({ error: null, snapshot: { shapeCount: 0 } });
  });

  it('keeps open text when an image is inserted', async () => {
    const { session, bridge } = await selected();
    session.toggleTool('text');
    drag(session, [20, 25], [20, 25]);
    const area = session.root.querySelector('textarea') as HTMLTextAreaElement;
    area.value = 'Merhaba';
    bridge.pickImage.mockResolvedValueOnce(png.slice().buffer);
    session.toggleTool('image');
    await vi.waitFor(() => expect(session.view.snapshot.shapeCount).toBe(2));
  });

  it('exports a capture that holds an image', async () => {
    const { session, bridge } = await selected();
    bridge.pickImage.mockResolvedValueOnce(png.slice().buffer);
    session.toggleTool('image');
    await vi.waitFor(() => expect(session.view.snapshot.shapeCount).toBe(1));
    await session.finish('copy');
    expect(bridge.finish).toHaveBeenCalledTimes(1);
    expect(bridge.report).not.toHaveBeenCalled();
    expect(session.view.capture).toBeNull();
  });
});
