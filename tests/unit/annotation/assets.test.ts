import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  AssetStore,
  MAX_ASSETS,
  MAX_ASSET_DIM,
  MAX_ASSET_PIXELS,
  MAX_TOTAL_ASSET_PIXELS,
} from '../../../src/annotation/assets';
import { ImageRejected } from '../../../src/annotation/image-header';
import { bitmapOf, encodedImages, jpegFrame, jpegOf, pngHeader } from '../../setup/images';

const rejected = (reason: ImageRejected['reason']) =>
  expect.objectContaining({ name: 'ImageRejected', reason });

function stubDecoder(decode: (blob: Blob) => Promise<ImageBitmap>) {
  const decoder = vi.fn(decode);
  vi.stubGlobal('createImageBitmap', decoder);
  return decoder;
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('AssetStore', () => {
  it('has the limits of the specification', () => {
    expect([MAX_ASSETS, MAX_ASSET_PIXELS, MAX_TOTAL_ASSET_PIXELS, MAX_ASSET_DIM]).toEqual([
      8, 50_000_000, 100_000_000, 16_384,
    ]);
  });

  it('hands out assets by an id that never comes back', () => {
    const store = new AssetStore();
    const bitmap = bitmapOf(30, 20);
    const first = store.add(bitmap);
    expect(first).toEqual({ id: first.id, width: 30, height: 20, source: bitmap });
    expect(store.get(first.id)).toBe(first);
    store.release(first.id);
    const second = store.add(bitmapOf(30, 20));
    expect(second.id).not.toBe(first.id);
    expect(store.get(first.id)).toBeUndefined();
  });

  it('refuses a bitmap over the size limits and closes it', () => {
    const store = new AssetStore();
    for (const [width, height] of [
      [MAX_ASSET_DIM + 1, 1],
      [1, MAX_ASSET_DIM + 1],
      [3561, 14041],
      [0, 0],
    ] as const) {
      const bitmap = bitmapOf(width, height);
      expect(() => store.add(bitmap), `${width}x${height}`).toThrow(rejected('size'));
      expect(bitmap.close).toHaveBeenCalledTimes(1);
    }
    expect(store.add(bitmapOf(MAX_ASSET_DIM, 1)).width).toBe(MAX_ASSET_DIM);
    expect(store.add(bitmapOf(10_000, 5000)).height).toBe(5000);
  });

  it('holds a limited number of assets and takes a new one after a release', () => {
    const store = new AssetStore();
    const assets = Array.from({ length: MAX_ASSETS }, () => store.add(bitmapOf(2, 2)));
    const extra = bitmapOf(2, 2);
    expect(() => store.add(extra)).toThrow(rejected('limit'));
    expect(extra.close).toHaveBeenCalledTimes(1);
    store.release(assets[3]?.id ?? -1);
    expect(store.add(bitmapOf(2, 2)).width).toBe(2);
  });

  it('holds a limited number of pixels and takes more after a release', () => {
    const store = new AssetStore();
    const first = store.add(bitmapOf(10_000, 5000));
    store.add(bitmapOf(10_000, 5000));
    expect(() => store.add(bitmapOf(1, 1))).toThrow(rejected('limit'));
    store.release(first.id);
    expect(store.add(bitmapOf(10_000, 5000)).width).toBe(10_000);
  });

  it('closes a released bitmap once and ignores an unknown id', () => {
    const store = new AssetStore();
    const bitmap = bitmapOf(2, 2);
    const { id } = store.add(bitmap);
    store.release(id + 1);
    expect(bitmap.close).not.toHaveBeenCalled();
    store.release(id);
    store.release(id);
    store.dispose();
    expect(bitmap.close).toHaveBeenCalledTimes(1);
  });

  it('closes every bitmap on dispose and takes nothing afterwards', () => {
    const store = new AssetStore();
    const bitmaps = [bitmapOf(2, 2), bitmapOf(3, 3)];
    const ids = bitmaps.map((bitmap) => store.add(bitmap).id);
    store.dispose();
    store.dispose();
    for (const bitmap of bitmaps) expect(bitmap.close).toHaveBeenCalledTimes(1);
    for (const id of ids) expect(store.get(id)).toBeUndefined();
    const late = bitmapOf(2, 2);
    expect(() => store.add(late)).toThrow(rejected('limit'));
    expect(late.close).toHaveBeenCalledTimes(1);
  });
});

describe('AssetStore.load', () => {
  it('decodes valid bytes into an asset', async () => {
    const bitmap = bitmapOf(37, 23);
    const decoder = stubDecoder(() => Promise.resolve(bitmap));
    const store = new AssetStore();
    const asset = await store.load(encodedImages.webpLossy);
    expect(store.get(asset.id)).toBe(asset);
    expect(asset).toMatchObject({ width: 37, height: 23, source: bitmap });
    const [blob] = decoder.mock.calls[0] as [Blob];
    expect(blob.type).toBe('image/webp');
    expect(new Uint8Array(await blob.arrayBuffer())).toEqual(encodedImages.webpLossy);
  });

  it('refuses a file from its header alone', async () => {
    const decoder = stubDecoder(() => Promise.resolve(bitmapOf(1, 1)));
    const store = new AssetStore();
    for (const [bytes, reason] of [
      [pngHeader(3561, 14041), 'size'],
      [pngHeader(MAX_ASSET_DIM + 1, 1), 'size'],
      [jpegOf(jpegFrame(0xc0, 1, MAX_ASSET_DIM + 1)), 'size'],
      [new TextEncoder().encode('<svg width="9" height="9"/>'), 'format'],
      [new Uint8Array(0), 'format'],
    ] as const) {
      await expect(store.load(bytes)).rejects.toThrow(ImageRejected);
      await expect(store.load(bytes)).rejects.toEqual(rejected(reason));
    }
    expect(decoder).not.toHaveBeenCalled();
  });

  it('decodes nothing while the store is full', async () => {
    const decoder = stubDecoder(() => Promise.resolve(bitmapOf(1, 1)));
    const store = new AssetStore();
    store.add(bitmapOf(10_000, 5000));
    store.add(bitmapOf(10_000, 4999));
    await expect(store.load(pngHeader(10_001, 1))).rejects.toEqual(rejected('limit'));
    expect(decoder).not.toHaveBeenCalled();
    await expect(store.load(pngHeader(10_000, 1))).resolves.toMatchObject({ width: 1 });
  });

  it('reports bytes that do not decode and keeps the cause', async () => {
    const cause = new DOMException('broken', 'InvalidStateError');
    stubDecoder(() => Promise.reject(cause));
    const failure = new AssetStore().load(encodedImages.png);
    await expect(failure).rejects.toEqual(rejected('decode'));
    await expect(failure).rejects.toMatchObject({ cause });
  });

  it('checks the decoded size again and closes what it refuses', async () => {
    const huge = bitmapOf(MAX_ASSET_DIM, MAX_ASSET_DIM);
    stubDecoder(() => Promise.resolve(huge));
    await expect(new AssetStore().load(encodedImages.png)).rejects.toEqual(rejected('size'));
    expect(huge.close).toHaveBeenCalledTimes(1);
  });

  it('closes an image that arrives after dispose', async () => {
    const late = bitmapOf(37, 23);
    stubDecoder(() => Promise.resolve(late));
    const store = new AssetStore();
    const loading = store.load(encodedImages.png);
    store.dispose();
    await expect(loading).rejects.toEqual(rejected('limit'));
    expect(late.close).toHaveBeenCalledTimes(1);
  });
});
