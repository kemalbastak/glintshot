import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const rootFlag = process.argv.indexOf('--root');
const root = resolve(
  rootFlag >= 0 ? process.argv[rootFlag + 1] : join(dirname(fileURLToPath(import.meta.url)), '..'),
);
const skipDirs = new Set(['target', 'node_modules', '.git', '.agent-docs', 'dist', 'coverage']);
const failures = [];

function read(relative) {
  const file = join(root, relative);
  if (!existsSync(file)) {
    failures.push(`${relative}: missing`);
    return null;
  }
  return readFileSync(file, 'utf8');
}

function readJson(relative) {
  const text = read(relative);
  if (text === null) return null;
  try {
    return JSON.parse(text);
  } catch (error) {
    failures.push(`${relative}: invalid JSON (${error.message})`);
    return null;
  }
}

function expect(label, actual, expected) {
  if (actual !== expected) {
    failures.push(
      `${label}: expected ${JSON.stringify(expected)}, found ${JSON.stringify(actual)}`,
    );
  }
}

function findManifests(dir, found = []) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (entry.isDirectory()) {
      if (!skipDirs.has(entry.name)) findManifests(join(dir, entry.name), found);
    } else if (entry.name === 'Cargo.toml') {
      found.push(join(dir, entry.name));
    }
  }
  return found;
}

const toolchain = read('rust-toolchain.toml');
if (toolchain !== null) {
  expect(
    'rust-toolchain.toml channel',
    /^\s*channel\s*=\s*"([^"]*)"/m.exec(toolchain)?.[1],
    '1.100.1',
  );
  expect(
    'rust-toolchain.toml profile',
    /^\s*profile\s*=\s*"([^"]*)"/m.exec(toolchain)?.[1],
    'minimal',
  );
  const components = /^\s*components\s*=\s*\[([^\]]*)\]/m.exec(toolchain)?.[1] ?? '';
  for (const component of ['rustfmt', 'clippy']) {
    if (!components.includes(`"${component}"`)) {
      failures.push(`rust-toolchain.toml: component ${component} missing`);
    }
  }
}

const pkg = readJson('package.json');
if (pkg !== null) {
  expect('package.json packageManager', pkg.packageManager, 'pnpm@10.6.2');
  expect('package.json engines.node', pkg.engines?.node, '>=22.12');
  expect(
    'package.json typescript',
    pkg.devDependencies?.typescript ?? pkg.dependencies?.typescript,
    '~6.0.3',
  );
}

const nodeVersion = read('.node-version');
if (nodeVersion !== null) expect('.node-version', nodeVersion.trim(), '24');

const tauriConf = readJson('src-tauri/tauri.conf.json');
if (tauriConf !== null) {
  expect(
    'tauri.conf.json bundle.macOS.minimumSystemVersion',
    tauriConf.bundle?.macOS?.minimumSystemVersion,
    '13.0',
  );
}

for (const lockfile of ['Cargo.lock', 'pnpm-lock.yaml']) {
  if (!existsSync(join(root, lockfile))) failures.push(`${lockfile}: missing`);
}

for (const manifest of findManifests(root)) {
  if (/^\s*panic\s*=\s*["']abort["']/m.test(readFileSync(manifest, 'utf8'))) {
    failures.push(`${manifest.slice(root.length + 1)}: panic = "abort" profile is forbidden`);
  }
}

if (failures.length > 0) {
  process.stderr.write(
    `check-toolchain-pins failed:\n${failures.map((f) => `  ${f}`).join('\n')}\n`,
  );
  process.exit(1);
}
process.stdout.write('check-toolchain-pins: ok\n');
