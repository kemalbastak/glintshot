import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import type { Box, FramePixels, MosaicMode } from '../../src/annotation';
import { PALETTE, composeBase, mosaicBlock } from '../../src/annotation';
import { decodePng } from './png';
import { boxOf, docOf, draft } from './shapes';

export const WORD_SIZES = [16, 24] as const;
export const INTENSITIES = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10] as const;
export const GRID_STEPS = 5;

const SHEET_POSITIONS = [0, 2, 4] as const;
const fixtures = resolve(import.meta.dirname, '../../crates/glintshot-platform/tests/fixtures/ocr');

export interface GridPosition {
  right: number;
  down: number;
}

export const ocrFixture = (name: string): FramePixels =>
  decodePng(readFileSync(resolve(fixtures, `${name}.png`)));

function inkOf({ data, width, height }: FramePixels): Box {
  const box = { left: width, top: height, right: 0, bottom: 0 };
  for (let i = 0; i < width * height; i += 1) {
    if (data[i * 4] === 255) continue;
    const [x, y] = [i % width, Math.floor(i / width)];
    box.left = Math.min(box.left, x);
    box.top = Math.min(box.top, y);
    box.right = Math.max(box.right, x + 1);
    box.bottom = Math.max(box.bottom, y + 1);
  }
  return boxOf(box.left, box.top, box.right - box.left, box.bottom - box.top);
}

export function coveredWord(
  word: FramePixels,
  mode: MosaicMode,
  intensity: number,
  { right, down }: GridPosition,
): FramePixels {
  const ink = inkOf(word);
  const block = mosaicBlock(intensity, 1);
  const [dx, dy] = [right, down].map((step) => Math.round((step * block) / GRID_STEPS)) as [
    number,
    number,
  ];
  const box = boxOf(ink.x - dx, ink.y - dy, ink.width + dx + block, ink.height + dy + block);
  const doc = docOf({ ...draft.mosaic(box, mode, PALETTE.gold), block });
  const { width, height } = word;
  return { data: composeBase(word, doc, undefined, boxOf(0, 0, width, height)), width, height };
}

export function sheetOf(word: FramePixels, mode: MosaicMode): FramePixels {
  const width = word.width * SHEET_POSITIONS.length;
  const height = word.height * INTENSITIES.length;
  const data = new Uint8ClampedArray(width * height * 4);
  for (const [row, intensity] of INTENSITIES.entries()) {
    for (const [column, step] of SHEET_POSITIONS.entries()) {
      const field = coveredWord(word, mode, intensity, { right: step, down: step });
      for (let y = 0; y < word.height; y += 1) {
        const line = field.data.subarray(y * word.width * 4, (y + 1) * word.width * 4);
        data.set(line, ((row * word.height + y) * width + column * word.width) * 4);
      }
    }
  }
  return { data, width, height };
}
