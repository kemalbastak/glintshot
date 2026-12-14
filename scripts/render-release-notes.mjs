import { readFileSync, writeFileSync } from 'node:fs';
import { CheckFailure, readOptions, runAsScript } from './cli.mjs';

const MARKER = '<!-- checksums -->';
const checksum = /^[0-9a-f]{64} [ *]\S+$/;

function main() {
  const { notes, sums, out } = readOptions(['notes', 'sums', 'out']);
  const parts = readFileSync(notes, 'utf8').split(MARKER);
  if (parts.length !== 2) {
    throw new CheckFailure(`${notes} has ${parts.length - 1} places for the checksums, not 1`);
  }
  const lines = readFileSync(sums, 'utf8').trim().split('\n');
  if (!lines.every((line) => checksum.test(line))) {
    throw new CheckFailure(`${sums} is not a list of SHA-256 checksums`);
  }
  writeFileSync(out, parts.join(['```text', ...lines, '```'].join('\n')));
  return `${out} has ${lines.length} checksums`;
}

await runAsScript(import.meta.url, main);
