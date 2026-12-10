import { readFileSync, readdirSync } from 'node:fs';
import { basename, dirname, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const rootFlag = process.argv.indexOf('--root');
const root = resolve(
  rootFlag >= 0 ? process.argv[rootFlag + 1] : join(dirname(fileURLToPath(import.meta.url)), '..'),
);
const skipDirs = new Set(['target', 'node_modules', '.git', '.agent-docs', 'dist', 'coverage']);
const allowedNames = new Set(['macos.rs', 'windows.rs', 'mock.rs']);
const allowedPrefixes = ['crates/glintshot-platform/src/', 'src-tauri/src/platform/'];
const cfgTargetOs = /\bcfg(?:_attr)?!?\s*\(.*\btarget_os\b/;

function walk(dir, found = []) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (entry.isDirectory()) {
      if (!skipDirs.has(entry.name)) walk(join(dir, entry.name), found);
    } else if (entry.name.endsWith('.rs')) {
      found.push(join(dir, entry.name));
    }
  }
  return found;
}

function isAllowed(rel) {
  return (
    allowedNames.has(basename(rel)) || allowedPrefixes.some((prefix) => rel.startsWith(prefix))
  );
}

const violations = [];
for (const top of ['crates', 'src-tauri']) {
  let files;
  try {
    files = walk(join(root, top));
  } catch (error) {
    if (error.code === 'ENOENT') continue;
    throw error;
  }
  for (const file of files) {
    const rel = relative(root, file).split(sep).join('/');
    if (isAllowed(rel)) continue;
    readFileSync(file, 'utf8')
      .split('\n')
      .forEach((line, index) => {
        if (cfgTargetOs.test(line)) violations.push(`${rel}:${index + 1}`);
      });
  }
}

if (violations.length > 0) {
  process.stderr.write(
    `check-platform-cfg failed: cfg(target_os) outside macos.rs/windows.rs/mock.rs/platform modules:\n${violations
      .map((v) => `  ${v}`)
      .join('\n')}\n`,
  );
  process.exit(1);
}
process.stdout.write('check-platform-cfg: ok\n');
