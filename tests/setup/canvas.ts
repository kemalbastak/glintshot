import Konva from 'konva';
import { afterEach } from 'vitest';
import type { Box, FramePixels } from '../../src/annotation';

afterEach(() => {
  for (const stage of [...Konva.stages]) stage.destroy();
  document.body.replaceChildren();
});

export function stageFactory(width: number, height: number): Konva.Stage {
  const container = document.createElement('div');
  document.body.appendChild(container);
  return new Konva.Stage({ container, width, height });
}

export function solidFrame(width: number, height: number, rgb: readonly number[]): FramePixels {
  const data = new Uint8ClampedArray(width * height * 4);
  for (let i = 0; i < data.length; i += 4)
    data.set([rgb[0] ?? 0, rgb[1] ?? 0, rgb[2] ?? 0, 255], i);
  return { data, width, height };
}

export function noiseFrame(width: number, height: number, seed = 1): FramePixels {
  const data = new Uint8ClampedArray(width * height * 4);
  let s = seed >>> 0;
  for (let i = 0; i < data.length; i += 4) {
    s = (Math.imul(s, 1664525) + 1013904223) >>> 0;
    data[i] = s & 255;
    data[i + 1] = (s >>> 8) & 255;
    data[i + 2] = (s >>> 16) & 255;
    data[i + 3] = 255;
  }
  return { data, width, height };
}

export function pixel(
  image: { data: ArrayLike<number>; width: number },
  x: number,
  y: number,
): number[] {
  const i = (y * image.width + x) * 4;
  return [image.data[i], image.data[i + 1], image.data[i + 2], image.data[i + 3]] as number[];
}

export function samePixels(
  a: { data: ArrayLike<number>; width: number },
  b: { data: ArrayLike<number>; width: number },
  box: Box,
  at: { x: number; y: number } = { x: 0, y: 0 },
): string[] {
  const same: string[] = [];
  for (let y = box.y; y < box.y + box.height; y += 1) {
    for (let x = box.x; x < box.x + box.width; x += 1) {
      if (pixel(a, x - at.x, y - at.y).join() === pixel(b, x - at.x, y - at.y).join()) {
        same.push(`${x},${y}`);
      }
    }
  }
  return same;
}

export function frameBitmap(frame: FramePixels): Promise<ImageBitmap> {
  const data = new Uint8ClampedArray(frame.data);
  return createImageBitmap(new ImageData(data, frame.width, frame.height));
}

export function frameCanvas(frame: FramePixels): HTMLCanvasElement {
  const canvas = document.createElement('canvas');
  canvas.width = frame.width;
  canvas.height = frame.height;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('2d canvas context unavailable');
  ctx.putImageData(
    new ImageData(new Uint8ClampedArray(frame.data), frame.width, frame.height),
    0,
    0,
  );
  return canvas;
}
