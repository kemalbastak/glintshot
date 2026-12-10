import { readFileSync, readdirSync } from 'node:fs';
import { dirname, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const rootFlag = process.argv.indexOf('--root');
const root = resolve(
  rootFlag >= 0 ? process.argv[rootFlag + 1] : join(dirname(fileURLToPath(import.meta.url)), '..'),
);
const skipDirs = new Set(['target', 'node_modules', '.git', 'dist', 'coverage', 'gen', 'tests']);
const rustPatterns = [
  { re: /\blet\s+_\s*[:=]/, what: 'let _ =' },
  { re: /\.ok\(\)\s*;/, what: '.ok();' },
];
const scriptPattern = { re: /catch\s*(?:\(\s*\w*\s*\))?\s*\{\s*\}/, what: 'empty catch' };
const scriptExt = /\.(?:ts|tsx|js|mjs|vue)$/;

function walk(dir, found = []) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (entry.isDirectory()) {
      if (!skipDirs.has(entry.name)) walk(join(dir, entry.name), found);
    } else if (
      (entry.name.endsWith('.rs') || scriptExt.test(entry.name)) &&
      !/\.(?:test|spec)\.\w+$/.test(entry.name)
    ) {
      found.push(join(dir, entry.name));
    }
  }
  return found;
}

function lineOf(text, index) {
  return text.slice(0, index).split('\n').length;
}

const violations = [];
for (const top of ['src-tauri', 'crates', 'src']) {
  let files;
  try {
    files = walk(join(root, top));
  } catch (error) {
    if (error.code === 'ENOENT') continue;
    throw error;
  }
  for (const file of files) {
    const rel = relative(root, file).split(sep).join('/');
    let text = readFileSync(file, 'utf8');
    let patterns = [scriptPattern];
    if (file.endsWith('.rs')) {
      const testModule = text.indexOf('#[cfg(test)]');
      if (testModule >= 0) text = text.slice(0, testModule);
      patterns = rustPatterns;
    }
    for (const { re, what } of patterns) {
      const match = new RegExp(re.source, 'g');
      for (const hit of text.matchAll(match)) {
        violations.push(`${rel}:${lineOf(text, hit.index)} ${what}`);
      }
    }
  }
}

if (violations.length > 0) {
  process.stderr.write(
    `check-silent failed: silently ignored errors outside tests:\n${violations
      .map((v) => `  ${v}`)
      .join('\n')}\n`,
  );
  process.exit(1);
}
process.stdout.write('check-silent: ok\n');
