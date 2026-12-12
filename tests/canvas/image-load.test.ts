import { expect, it } from 'vitest';
import { AssetStore } from '../../src/annotation';
import { ENCODED_SIZE, encodedImages } from '../setup/images';

it('decodes real png, jpeg and webp files at the size of their header', async () => {
  const store = new AssetStore();
  for (const [name, bytes] of Object.entries(encodedImages)) {
    const asset = await store.load(bytes);
    expect(asset, name).toMatchObject(ENCODED_SIZE);
    expect(asset.source, name).toBeInstanceOf(ImageBitmap);
  }
  store.dispose();
});

it('reports a file whose pixels are missing', async () => {
  await expect(new AssetStore().load(encodedImages.png.slice(0, 40))).rejects.toMatchObject({
    name: 'ImageRejected',
    reason: 'decode',
  });
});
