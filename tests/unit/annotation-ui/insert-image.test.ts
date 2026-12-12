import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AnnotationEngine, AssetStore, MAX_ASSETS, MAX_SHAPES } from '../../../src/annotation';
import { insertImage, insertProblem } from '../../../src/annotation-ui/insert-image';
import { GlintError, internalError } from '../../../src/ipc/errors';
import { ENCODED_SIZE, bitmapOf, encodedImages, pngHeader } from '../../setup/images';

const visible = { x: 20, y: 10, width: 100, height: 80 };
const decode = vi.fn<(blob: Blob) => Promise<ImageBitmap>>();

function setup() {
  const assets = new AssetStore();
  const engine = new AnnotationEngine({
    scale: 1,
    bounds: { x: 0, y: 0, width: 200, height: 100 },
    style: { color: '#F2B544', stroke: 'medium', fontSizePt: 18, mosaicIntensity: 6 },
    tool: 'rect',
    measure: () => ({ width: 10, height: 10 }),
    assets,
  });
  const insert = (bytes: Uint8Array<ArrayBuffer> = encodedImages.png) =>
    insertImage({ engine, assets }, bytes.slice().buffer, () => visible);
  return { assets, engine, insert };
}

beforeEach(() => {
  decode.mockReset();
  decode.mockImplementation(() =>
    Promise.resolve(bitmapOf(ENCODED_SIZE.width, ENCODED_SIZE.height)),
  );
  vi.stubGlobal('createImageBitmap', decode);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('insertImage', () => {
  it('puts the decoded image in the middle of the visible part and selects it', async () => {
    const { engine, insert } = setup();
    await insert();
    const [shape] = engine.doc.shapes;
    expect(shape).toMatchObject({ kind: 'image', box: { x: 52, y: 39, ...ENCODED_SIZE } });
    expect(engine.snapshot).toMatchObject({ tool: 'select', selected: shape?.id });
  });

  it('refuses an image over the limits with a message before it decodes a pixel', async () => {
    const { engine, insert } = setup();
    for (const bytes of [pngHeader(3_561, 14_041), pngHeader(16_385, 1), new Uint8Array(40)]) {
      await expect(insert(bytes)).rejects.toMatchObject({
        code: 'image-invalid',
        messageKey: 'toast.imageInvalid',
      });
    }
    expect(decode).not.toHaveBeenCalled();
    expect(engine.doc.shapes).toEqual([]);
  });

  it('refuses bytes that do not decode and images beyond the asset limit', async () => {
    const { engine, insert } = setup();
    decode.mockRejectedValueOnce(new DOMException('broken', 'InvalidStateError'));
    await expect(insert()).rejects.toMatchObject({ messageKey: 'toast.imageInvalid' });
    for (let i = 0; i < MAX_ASSETS; i += 1) await insert();
    await expect(insert()).rejects.toMatchObject({ messageKey: 'toast.imageInvalid' });
    expect(engine.doc.shapes).toHaveLength(MAX_ASSETS);
  });

  it('tells the user when the document holds no further shape', async () => {
    const { engine, insert } = setup();
    const none = { shift: false, alt: false, meta: false, ctrl: false };
    for (let i = 0; i < MAX_SHAPES; i += 1) {
      engine.pointerDown({ x: 10, y: 10 }, none);
      engine.pointerUp({ x: 40, y: 40 }, none);
    }
    await expect(insert()).rejects.toMatchObject({
      code: 'image-invalid',
      messageKey: 'toast.imageInvalid',
    });
    expect(engine.doc.shapes).toHaveLength(MAX_SHAPES);
  });

  it('passes a programming error on', async () => {
    const { engine } = setup();
    const foreign = new AssetStore();
    const inserted = insertImage(
      { engine, assets: foreign },
      encodedImages.png.slice().buffer,
      () => visible,
    );
    await expect(inserted).rejects.toBeInstanceOf(RangeError);
  });
});

describe('insertProblem', () => {
  it('is nothing after a cancelled dialog', () => {
    expect(
      insertProblem(new GlintError('dialog-cancelled', 'error.dialog-cancelled', {})),
    ).toBeNull();
  });

  it('names the accepted images when the app refused the file', () => {
    expect(insertProblem(new GlintError('image-invalid', 'error.image-invalid', {}))).toMatchObject(
      { code: 'image-invalid', messageKey: 'toast.imageInvalid' },
    );
  });

  it('keeps every other error', () => {
    const error = internalError();
    expect(insertProblem(error)).toBe(error);
    expect(insertProblem(new RangeError('x'))).toMatchObject({ code: 'internal' });
  });
});
