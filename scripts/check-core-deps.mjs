import { spawnSync } from 'node:child_process';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const rootFlag = process.argv.indexOf('--root');
const root = resolve(
  rootFlag >= 0 ? process.argv[rootFlag + 1] : join(dirname(fileURLToPath(import.meta.url)), '..'),
);

const result = spawnSync(
  'cargo',
  [
    'tree',
    '-p',
    'glintshot-core',
    '-e',
    'normal',
    '--prefix',
    'none',
    '--format',
    '{p}',
    '--manifest-path',
    join(root, 'Cargo.toml'),
  ],
  { encoding: 'utf8' },
);

if (result.error || result.status !== 0) {
  process.stderr.write(
    `check-core-deps failed: cargo tree did not run (${result.error?.message ?? result.stderr})\n`,
  );
  process.exit(1);
}

const isForbidden = (name) =>
  name.startsWith('tauri') || name.startsWith('objc2') || name === 'xcap' || name === 'windows';

const forbidden = [
  ...new Set(
    result.stdout
      .split('\n')
      .map((line) => line.trim().split(' ')[0])
      .filter((name) => name && isForbidden(name)),
  ),
];

if (forbidden.length > 0) {
  process.stderr.write(
    `check-core-deps failed: glintshot-core depends on forbidden crates: ${forbidden.join(', ')}\n`,
  );
  process.exit(1);
}
process.stdout.write('check-core-deps: ok\n');
