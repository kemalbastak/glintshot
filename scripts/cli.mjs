import { realpathSync } from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

export class CheckFailure extends Error {
  constructor(problems) {
    super([problems].flat().join('\n  '));
    this.name = 'CheckFailure';
  }
}

export function readOptions(required, optional = [], flags = []) {
  const names = ['root', ...required, ...optional];
  const { values } = parseArgs({
    options: Object.fromEntries([
      ...names.map((name) => [name, { type: 'string' }]),
      ...flags.map((name) => [name, { type: 'boolean' }]),
    ]),
  });
  const missing = required.filter((name) => !values[name]);
  if (missing.length > 0) {
    throw new CheckFailure(`missing option ${missing.map((name) => `--${name}`).join(', ')}`);
  }
  const root = resolve(values.root ?? join(dirname(fileURLToPath(import.meta.url)), '..'));
  return { ...values, root };
}

export async function runAsScript(moduleUrl, main) {
  const file = fileURLToPath(moduleUrl);
  if (process.argv[1] === undefined || realpathSync(process.argv[1]) !== file) return;
  const name = basename(file, '.mjs');
  try {
    process.stdout.write(`${name}: ${await main()}\n`);
  } catch (error) {
    process.stderr.write(`${name} failed: ${error instanceof Error ? error.message : error}\n`);
    process.exitCode = 1;
  }
}
