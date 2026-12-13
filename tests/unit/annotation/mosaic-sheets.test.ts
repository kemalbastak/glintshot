import { mkdirSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import {
  GRID_STEPS,
  INTENSITIES,
  WORD_SIZES,
  coveredWord,
  ocrFixture,
  sheetOf,
} from '../../setup/covered-words';
import { decodePng, encodePng } from '../../setup/png';
import { MODES } from '../../setup/redaction';

const folder = process.env.GLINTSHOT_S17_DIR;
const sheets = WORD_SIZES.flatMap((size) => MODES.map((mode) => [mode, size] as const));

describe('the sheets that the text recognition reads', () => {
  it.each(sheets)(
    'the committed %s sheet of the %i px word is what the engine draws',
    (mode, size) => {
      const sheet = sheetOf(ocrFixture(`word-${size}`), mode);
      const committed = ocrFixture(`mosaic-${mode}-${size}`);
      expect([committed.width, committed.height]).toEqual([sheet.width, sheet.height]);
      expect(committed.data).toEqual(sheet.data);
    },
  );
});

describe.runIf(folder)('the pictures of spike S17', () => {
  it.each(sheets)('%s over the %i px word is written', (mode, size) => {
    const target = resolve(folder ?? '');
    mkdirSync(target, { recursive: true });
    const word = ocrFixture(`word-${size}`);
    const write = (name: string, picture: ReturnType<typeof sheetOf>): void => {
      const file = encodePng(picture);
      expect(decodePng(file).data).toEqual(picture.data);
      writeFileSync(resolve(target, `${name}.png`), file);
    };
    write(`mosaic-${mode}-${size}`, sheetOf(word, mode));
    for (const intensity of INTENSITIES) {
      for (let n = 0; n < GRID_STEPS * GRID_STEPS; n += 1) {
        const position = { right: n % GRID_STEPS, down: Math.floor(n / GRID_STEPS) };
        const name = `s17-${mode}-${size}-${intensity}-${n}`;
        write(name, coveredWord(word, mode, intensity, position));
      }
    }
  });
});
