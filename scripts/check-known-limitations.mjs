import { existsSync, readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const rootFlag = process.argv.indexOf('--root');
const root = resolve(
  rootFlag >= 0 ? process.argv[rootFlag + 1] : join(dirname(fileURLToPath(import.meta.url)), '..'),
);
const file = join(root, 'docs', 'known-limitations.md');

const requiredIds = [
  'E14.1-3',
  ...Array.from({ length: 21 }, (_, index) => `E14.3-${index + 1}`),
  'E14.4-1',
  'E14.4-3',
  'E14.4-5',
  'L-WIN-RUNTIME',
  'L-HW-QA',
  'L-SETTINGS-CMDW',
  'L-WIN-UNVERIFIED-LIST',
  'L-WIN-MODES',
  'L-DRAG-OUT-WIN',
  'L-DRAG-OUT-MAC',
  'L-DRAG-FOLDER',
  'L-CAPS',
  'L-EDIT-ORIGINAL',
  'L-LAYER-ORDER',
  'L-HANDLE-AREA',
  'L-RESERVED-KEYS',
  'L-TERMINATE-PROMPT',
  'L-KEY-PHYSICAL',
  'L-KEY-COPY-COMBO',
  'L-KEY-AZERTY',
  'L-CG-OBSOLETE',
  'L-OCR-ANNOTATIONS',
  'L-OCR-LANG',
  'L-UPDATE-FIRST',
  'L-UNSIGNED-WIN',
  'L-MOSAIC-STRENGTH',
  'L-WIN-UNINSTALLER',
  'L-HIST-UNKNOWN-APP',
  'L-QUEUE-RESTART',
  'L-OCR-SECRET-LINES',
  'L-OCR-SECRET-SPLIT',
];

if (!existsSync(file)) {
  console.error('error: docs/known-limitations.md does not exist');
  process.exit(1);
}

const sections = new Map();
let current = null;
for (const line of readFileSync(file, 'utf8').split('\n')) {
  const heading = /^### (\S+) — \S/.exec(line);
  if (heading) {
    current = { lines: [] };
    sections.set(heading[1], current);
  } else if (/^#{1,3} /.test(line)) {
    current = null;
  } else if (current) {
    current.lines.push(line);
  }
}

const errors = [];
for (const id of requiredIds) {
  const section = sections.get(id);
  if (!section) errors.push(`${id}: no "### ${id} — <title>" heading`);
  else if (!section.lines.some((line) => /^Target: \S/.test(line))) {
    errors.push(`${id}: no "Target: <milestone>" line`);
  }
}

if (errors.length > 0) {
  for (const error of errors) console.error(`error: ${error}`);
  console.error(`check-known-limitations: ${errors.length} missing`);
  process.exit(1);
}
console.log(`check-known-limitations: ${requiredIds.length} ids, 0 missing`);
