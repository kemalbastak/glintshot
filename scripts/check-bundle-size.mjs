import { existsSync, readdirSync, statSync } from 'node:fs';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const rootFlag = process.argv.indexOf('--root');
const root = resolve(
  rootFlag >= 0 ? process.argv[rootFlag + 1] : join(dirname(fileURLToPath(import.meta.url)), '..'),
);
const target = join(root, 'target');
const limitBytes = 25_000_000;

function dmgDirectories() {
  if (!existsSync(target)) return [];
  const candidates = [join(target, 'release', 'bundle', 'dmg')];
  for (const entry of readdirSync(target, { withFileTypes: true })) {
    if (entry.isDirectory()) candidates.push(join(target, entry.name, 'release', 'bundle', 'dmg'));
  }
  return candidates.filter((path) => existsSync(path));
}

const dmgs = dmgDirectories().flatMap((dir) =>
  readdirSync(dir)
    .filter((name) => name.endsWith('.dmg'))
    .map((name) => join(dir, name)),
);

if (dmgs.length === 0) {
  console.error('error: no .dmg found under target/**/release/bundle/dmg; run the bundle build');
  process.exit(1);
}

let failed = false;
for (const dmg of dmgs) {
  const size = statSync(dmg).size;
  const shown = relative(root, dmg);
  const megabytes = (size / 1_000_000).toFixed(2);
  if (size > limitBytes) {
    console.error(`error: ${shown} is ${megabytes} MB, above the 25 MB limit`);
    failed = true;
  } else {
    console.log(`check-bundle-size: ${shown} is ${megabytes} MB (limit 25 MB)`);
  }
}
if (failed) process.exit(1);
