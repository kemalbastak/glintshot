import type { Box, FramePixels, MosaicMode } from '../../src/annotation';
import { mosaicSpans } from '../../src/annotation/mosaic';
import { pixel, randomIn } from './pixels';

export const MODES: readonly MosaicMode[] = ['pixelate', 'blur', 'solid'];

interface Picture {
  data: ArrayLike<number>;
  width: number;
}

export function shuffledInCells(
  frame: FramePixels,
  box: Box,
  block: number,
  random: (limit: number) => number,
): FramePixels {
  const data = frame.data.slice();
  for (const row of mosaicSpans(box.y, box.height, block, frame.height)) {
    for (const column of mosaicSpans(box.x, box.width, block, frame.width)) {
      const width = column.srcTo - column.srcFrom;
      const at = (n: number): number =>
        ((row.srcFrom + Math.floor(n / width)) * frame.width + column.srcFrom + (n % width)) * 4;
      for (let n = width * (row.srcTo - row.srcFrom) - 1; n > 0; n -= 1) {
        const [a, b] = [at(n), at(random(n + 1))];
        const kept = data.slice(a, a + 4);
        data.copyWithin(a, b, b + 4);
        data.set(kept, b);
      }
    }
  }
  return { ...frame, data };
}

export async function revealed(
  render: (frame: FramePixels) => Picture | Promise<Picture>,
  frame: FramePixels,
  { box, block }: { box: Box; block: number },
): Promise<string[]> {
  const a = await render(frame);
  const b = await render(shuffledInCells(frame, box, block, randomIn(3)));
  const found: string[] = [];
  for (let i = 0; i < a.data.length / 4; i += 1) {
    const [x, y] = [i % a.width, Math.floor(i / a.width)];
    if (pixel(a, x, y).join() !== pixel(b, x, y).join()) found.push(`${x},${y}`);
  }
  return found;
}
