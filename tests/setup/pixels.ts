import type { FramePixels } from '../../src/annotation';

export function randomIn(seed: number): (limit: number) => number {
  let state = seed;
  return (limit) => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return (state >>> 8) % limit;
  };
}

export function randomFrame(
  width: number,
  height: number,
  random: (limit: number) => number,
  hasAlpha = false,
): FramePixels {
  const data = new Uint8ClampedArray(width * height * 4);
  for (let i = 0; i < data.length; i += 1) {
    data[i] = i % 4 === 3 && !hasAlpha ? 255 : random(256);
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
