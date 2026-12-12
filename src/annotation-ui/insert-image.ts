import { ImageRejected, type AnnotationEngine, type AssetStore, type Box } from '../annotation';
import { GlintError, toGlintError } from '../ipc/errors';

export interface ImageTarget {
  engine: AnnotationEngine;
  assets: AssetStore;
}

export function imageInvalid(): GlintError {
  return new GlintError('image-invalid', 'toast.imageInvalid', {});
}

export async function insertImage(
  { engine, assets }: ImageTarget,
  bytes: ArrayBuffer,
  visible: () => Box,
): Promise<void> {
  try {
    const asset = await assets.load(new Uint8Array(bytes));
    if (!engine.insertImage(asset, visible())) throw imageInvalid();
  } catch (error) {
    throw error instanceof ImageRejected ? imageInvalid() : error;
  }
}

export function insertProblem(cause: unknown): GlintError | null {
  const error = toGlintError(cause);
  if (error.code === 'dialog-cancelled') return null;
  return error.code === 'image-invalid' ? imageInvalid() : error;
}
