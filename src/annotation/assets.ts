import { ImageRejected, readImageHeader } from './image-header';
import type { AssetId } from './types';

export const MAX_ASSETS = 8;
export const MAX_ASSET_PIXELS = 50_000_000;
export const MAX_TOTAL_ASSET_PIXELS = 100_000_000;
export const MAX_ASSET_DIM = 16_384;

export interface ImageAsset {
  readonly id: AssetId;
  readonly width: number;
  readonly height: number;
  readonly source: CanvasImageSource;
}

interface ImageSize {
  width: number;
  height: number;
}

interface StoredAsset {
  asset: ImageAsset;
  bitmap: ImageBitmap;
}

function assertSize({ width, height }: ImageSize): void {
  const fits =
    Math.min(width, height) >= 1 &&
    Math.max(width, height) <= MAX_ASSET_DIM &&
    width * height <= MAX_ASSET_PIXELS;
  if (!fits) throw new ImageRejected('size');
}

async function decode(bytes: Uint8Array<ArrayBuffer>, type: string): Promise<ImageBitmap> {
  try {
    return await createImageBitmap(new Blob([bytes], { type }));
  } catch (cause) {
    throw new ImageRejected('decode', { cause });
  }
}

export class AssetStore {
  private readonly stored = new Map<AssetId, StoredAsset>();
  private nextId: AssetId = 1;
  private disposed = false;

  add(bitmap: ImageBitmap): ImageAsset {
    const { width, height } = bitmap;
    try {
      this.assertAccepted({ width, height });
    } catch (error) {
      bitmap.close();
      throw error;
    }
    const asset = Object.freeze({ id: this.nextId, width, height, source: bitmap });
    this.nextId += 1;
    this.stored.set(asset.id, { asset, bitmap });
    return asset;
  }

  async load(bytes: Uint8Array<ArrayBuffer>): Promise<ImageAsset> {
    const header = readImageHeader(bytes);
    if (!header) throw new ImageRejected('format');
    this.assertAccepted(header);
    return this.add(await decode(bytes, `image/${header.format}`));
  }

  get(id: AssetId): ImageAsset | undefined {
    return this.stored.get(id)?.asset;
  }

  release(id: AssetId): void {
    this.stored.get(id)?.bitmap.close();
    this.stored.delete(id);
  }

  dispose(): void {
    this.disposed = true;
    for (const id of [...this.stored.keys()]) this.release(id);
  }

  private assertAccepted(size: ImageSize): void {
    assertSize(size);
    let pixels = size.width * size.height;
    for (const { asset } of this.stored.values()) pixels += asset.width * asset.height;
    if (this.disposed || this.stored.size >= MAX_ASSETS || pixels > MAX_TOTAL_ASSET_PIXELS) {
      throw new ImageRejected('limit');
    }
  }
}
