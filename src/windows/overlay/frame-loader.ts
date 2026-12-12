import type { FramePixels } from '../../annotation';
import { GlintError, internalError } from '../../ipc/errors';
import type { FrameMetaView } from '../../ipc/types';

export interface LoadedFrame {
  source: CanvasImageSource;
  pixels: FramePixels;
  release(): void;
}

async function fetchFrame(url: string): Promise<Response> {
  const response = await fetch(url);
  if (response.ok) return response;
  if (response.status === 404 || response.status === 410) {
    throw new GlintError('not-found', 'error.not-found', {});
  }
  throw internalError();
}

function loaded(source: ImageBitmap, pixels: FramePixels): LoadedFrame {
  return { source, pixels, release: () => source.close() };
}

async function loadRgba(response: Response, meta: FrameMetaView): Promise<LoadedFrame> {
  const { width, height } = meta;
  const data = new Uint8ClampedArray(await response.arrayBuffer());
  if (data.length !== width * height * 4) throw internalError();
  const bitmap = await createImageBitmap(new ImageData(data, width, height));
  return loaded(bitmap, { data, width, height });
}

function readPixels(bitmap: ImageBitmap): FramePixels {
  const canvas = document.createElement('canvas');
  canvas.width = bitmap.width;
  canvas.height = bitmap.height;
  const ctx = canvas.getContext('2d', { willReadFrequently: true });
  if (!ctx) throw new Error('2d canvas context unavailable');
  ctx.drawImage(bitmap, 0, 0);
  const { data } = ctx.getImageData(0, 0, bitmap.width, bitmap.height);
  return { data, width: bitmap.width, height: bitmap.height };
}

async function loadPng(response: Response, meta: FrameMetaView): Promise<LoadedFrame> {
  const bitmap = await createImageBitmap(await response.blob());
  if (bitmap.width !== meta.width || bitmap.height !== meta.height) {
    bitmap.close();
    throw internalError();
  }
  return loaded(bitmap, readPixels(bitmap));
}

export async function loadFrame(url: string, meta: FrameMetaView): Promise<LoadedFrame> {
  const response = await fetchFrame(url);
  return meta.encoding === 'png' ? loadPng(response, meta) : loadRgba(response, meta);
}
