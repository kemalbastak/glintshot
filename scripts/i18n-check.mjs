import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { dirname, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const rootFlag = process.argv.indexOf('--root');
const root = resolve(
  rootFlag >= 0 ? process.argv[rootFlag + 1] : join(dirname(fileURLToPath(import.meta.url)), '..'),
);
const localesDir = join(root, 'src', 'locales');
const skipDirs = new Set(['node_modules', 'target', 'dist', 'gen', '.git']);
const KEY = String.raw`[A-Za-z][\w-]*(?:\.[\w-]+)+`;

const scriptRules = [
  new RegExp(String.raw`(?<![\w$])(?:\$t|t|te|tm)\(\s*(['"\x60])(${KEY})\1`, 'g'),
  new RegExp(String.raw`\b(?:messageKey|labelKey|key)\s*:\s*(['"])(${KEY})\1`, 'g'),
  new RegExp(String.raw`new GlintError\(\s*'[^']*'\s*,\s*(['"])(${KEY})\1`, 'g'),
  new RegExp(String.raw`(')((?:toast|error)\.[\w.-]+)'`, 'g'),
];
const rustRules = [
  new RegExp(String.raw`\.(?:t|t_with|tn)\(\s*(")(${KEY})"`, 'g'),
  new RegExp(String.raw`(")((?:tray|time|window|toast)\.[A-Za-z][\w.-]*)"`, 'g'),
];

const errors = [];
const warnings = [];
const display = (path) => relative(root, path).split(sep).join('/');

function readCatalog(path) {
  let parsed;
  try {
    parsed = JSON.parse(readFileSync(path, 'utf8'));
  } catch (error) {
    errors.push(`${display(path)}: cannot be read as JSON (${error.message})`);
    return null;
  }
  if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) {
    errors.push(`${display(path)}: must be a flat JSON object`);
    return null;
  }
  const bad = Object.entries(parsed).filter(([, value]) => typeof value !== 'string');
  for (const [key] of bad) errors.push(`${display(path)}: ${key} must be a string`);
  return bad.length === 0 ? new Set(Object.keys(parsed)) : null;
}

function walk(dir, extensions, found = []) {
  if (!existsSync(dir)) return found;
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) {
      if (!skipDirs.has(entry.name)) walk(path, extensions, found);
    } else if (extensions.some((ext) => entry.name.endsWith(ext))) {
      found.push(path);
    }
  }
  return found;
}

function rustSources() {
  const crates = join(root, 'crates');
  const crateSrc = existsSync(crates)
    ? readdirSync(crates, { withFileTypes: true })
        .filter((entry) => entry.isDirectory())
        .map((entry) => join(crates, entry.name, 'src'))
    : [];
  return [join(root, 'src-tauri', 'src'), ...crateSrc].flatMap((dir) => walk(dir, ['.rs']));
}

function withoutRustTests(text) {
  const at = text.search(/^#\[cfg\(test\)\]/m);
  return at < 0 ? text : text.slice(0, at);
}

function references() {
  const found = new Map();
  const sources = [
    ...walk(join(root, 'src'), ['.ts', '.vue']).map((path) => [path, scriptRules]),
    ...rustSources().map((path) => [path, rustRules]),
  ];
  for (const [path, rules] of sources) {
    const text = withoutRustTests(readFileSync(path, 'utf8'));
    for (const rule of rules) {
      for (const match of text.matchAll(rule)) {
        const key = match[2];
        if (!found.has(key)) found.set(key, display(path));
      }
    }
  }
  return found;
}

function compare(name, keys, en, report) {
  const missing = [...en].filter((key) => !keys.has(key));
  const extra = [...keys].filter((key) => !en.has(key));
  if (missing.length > 0) report.push(`${name}: missing ${missing.join(', ')}`);
  if (extra.length > 0) report.push(`${name}: not in en.json ${extra.join(', ')}`);
}

const en = readCatalog(join(localesDir, 'en.json'));
const tr = existsSync(join(localesDir, 'tr.json'))
  ? readCatalog(join(localesDir, 'tr.json'))
  : (errors.push('src/locales/tr.json: missing'), null);

if (en) {
  if (tr) compare('src/locales/tr.json', tr, en, errors);
  const others = existsSync(localesDir)
    ? readdirSync(localesDir).filter(
        (f) => f.endsWith('.json') && f !== 'en.json' && f !== 'tr.json',
      )
    : [];
  for (const file of others) {
    const keys = readCatalog(join(localesDir, file));
    if (keys) compare(`src/locales/${file}`, keys, en, warnings);
  }
  for (const [key, where] of references()) {
    if (!en.has(key)) errors.push(`${where}: key ${key} is missing from src/locales/en.json`);
  }
}

for (const warning of warnings) console.warn(`warning: ${warning}`);
if (errors.length > 0) {
  for (const error of errors) console.error(`error: ${error}`);
  process.exit(1);
}
console.log(`i18n-check: ${en ? en.size : 0} keys, tr.json in sync`);
