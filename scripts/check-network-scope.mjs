import { readFileSync, readdirSync } from 'node:fs';
import { join, sep } from 'node:path';
import { CheckFailure, readOptions, runAsScript } from './cli.mjs';

const updaterFiles = /^src-tauri\/(?:src\/updater(?:_\w+)?\.rs|tests\/updater(?:\.rs|\/.+\.rs))$/;
const recognition = /^crates\/glintshot-(?:core|platform)\/src\/ocr\//;
const visionEngine = /^crates\/glintshot-platform\/src\/ocr\/macos\.rs$/;

const httpCrates = [
  'reqwest',
  'hyper',
  'hyper_util',
  'ureq',
  'isahc',
  'surf',
  'attohttpc',
  'curl',
  'minreq',
];
const everywhereElse = (path) => !updaterFiles.test(path);
const inRecognition = (path) => recognition.test(path);
const netOf = (crate) =>
  new RegExp(`\\b${crate}\\s*::\\s*(?:net\\b|\\{(?:[^;]*[\\s,{])?net\\b)`, 'g');

const rules = [
  ...httpCrates.map((name) => ({
    what: name,
    pattern: new RegExp(`\\b${name}\\b`, 'g'),
    appliesTo: everywhereElse,
  })),
  { what: 'std::net', pattern: netOf('std'), appliesTo: everywhereElse },
  { what: 'tokio::net', pattern: netOf('tokio'), appliesTo: everywhereElse },
  {
    what: 'tauri_plugin_updater',
    pattern: /\btauri_plugin_updater\b/g,
    appliesTo: everywhereElse,
  },
  ...['ShotStore', 'FrameCache', 'recents'].map((name) => ({
    what: `${name} in text recognition`,
    pattern: new RegExp(`\\b${name}\\b`, 'g'),
    appliesTo: inRecognition,
  })),
  {
    what: 'cancel of a Vision request',
    pattern: /\bcancel\b/g,
    appliesTo: (path) => visionEngine.test(path),
  },
];

const textAndComments =
  /\/\/[^\n]*|\/\*[\s\S]*?\*\/|\bb?r(#*)"[\s\S]*?"\1|"(?:\\[\s\S]|[^"\\])*"|'(?:\\(?:u\{[^}]*\}|x..|.)|[^\\'\n])'/g;

const codeOnly = (text) => text.replace(textAndComments, (part) => part.replace(/[^\n]/g, ' '));

function rustFiles(root) {
  return ['crates', 'src-tauri'].flatMap((top) => {
    try {
      return readdirSync(join(root, top), { recursive: true })
        .map((path) => [top, ...path.split(sep)].join('/'))
        .filter((path) => path.endsWith('.rs') && !/\/(?:target|gen)\//.test(path));
    } catch (error) {
      if (error.code === 'ENOENT') return [];
      throw error;
    }
  });
}

function main() {
  const { root } = readOptions([]);
  const files = rustFiles(root);
  if (files.length === 0) throw new CheckFailure('no Rust file found');
  const violations = files.sort().flatMap((path) => {
    const code = codeOnly(readFileSync(join(root, path), 'utf8'));
    return rules
      .filter((rule) => rule.appliesTo(path))
      .flatMap(({ what, pattern }) =>
        [...code.matchAll(pattern)].map(
          ({ index }) => `${path}:${code.slice(0, index).split('\n').length} ${what}`,
        ),
      );
  });
  if (violations.length > 0) {
    throw new CheckFailure(['names outside their allowed files:', ...violations]);
  }
  return 'ok';
}

await runAsScript(import.meta.url, main);
