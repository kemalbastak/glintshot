import { spawnSync } from 'node:child_process';
import { lstatSync, readFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import { CheckFailure, readOptions, runAsScript } from './cli.mjs';
import { SECRET_NAMES } from './release-names.mjs';

const overlay = 'src-tauri/tauri.release.conf.json';
const configFile = /\.(?:json5?|toml|ya?ml)$/i;
const codeFile = /\.(?:[cm]?[jt]s|vue|rs|swift)$/i;
const yamlFile = /\.ya?ml$/i;
const keyFile = /(?:\.(?:p12|pfx|p8|key|pem)|^AuthKey_.*)$/i;

const pemBlock = /-{5}BEGIN [A-Z0-9 ]+-{5}/g;
const keyComment = /untrusted comment: (?:minisign|rsign)(?: encrypted)? secret key/gi;
const publicComment = /untrusted comment: (?:minisign|rsign) public key/i;
const encodedComment = /dW50cnVzdGVkIGNvbW1lbnQ6[A-Za-z0-9+/]+/g;
const rawPublicKey = /(?<![A-Za-z0-9+/])RW[Q-T][A-Za-z0-9+/]{53}(?![A-Za-z0-9+/=])/g;
const configuredKey = /["']?\bpubkey["']?\s*[:=]\s*(.*)/gi;
const identity = /["']?\bsigning-?identity["']?\s*[:=]\s*(.*)/gi;
const assignment = new RegExp(
  `(?<!\\w)(?:${SECRET_NAMES.join('|')})(?!\\w)["'\`]?\\s*(:|=(?![=>]))\\s*(.*)(?=(?:\\r?\\n(.*))?)`,
  'g',
);
const placeholder = /^(?:$|\$|%\w+%$|<[^<>]+>$|@[A-Z0-9_]+@$|(?:process\.)?env\b|null$)/;

function quoted(text) {
  return /^(["'`])(.*?)\1/.exec(text)?.[2];
}

function bareValue(text, path) {
  const value = text.replace(/\s+#.*$/, '').replace(/[,;]?\s*$/, '');
  return /\s/.test(value) && !yamlFile.test(path) ? '' : value;
}

function assignedValue(match, path) {
  const [, separator, first, next = ''] = match;
  if (codeFile.test(path)) return quoted(first.replace(/^[^="'`]*=\s*/, '')) ?? '';
  if (/^[|>][+-]?\s*$/.test(first)) return next.trim();
  return quoted(first) ?? bareValue(separator === '=' ? first.split(/\s/)[0] : first, path);
}

const isSet = (value) => !placeholder.test(value.trim());

function* findings(text, path) {
  const at = (rule, matches) => matches.map(({ index }) => ({ rule, index }));
  yield* at('pem-block', [...text.matchAll(pemBlock)]);
  yield* at('updater-secret-key', [...text.matchAll(keyComment)]);

  const encoded = [...text.matchAll(encodedComment)].map((match) => ({
    index: match.index,
    decoded: Buffer.from(match[0], 'base64').toString('latin1'),
  }));
  yield* at(
    'updater-secret-key',
    encoded.filter(({ decoded }) => decoded.search(keyComment) >= 0),
  );
  if (path !== overlay) {
    yield* at(
      'updater-public-key',
      encoded.filter(({ decoded }) => publicComment.test(decoded)),
    );
    yield* at('updater-public-key', [...text.matchAll(rawPublicKey)]);
  }
  if (configFile.test(path)) {
    const valueOf = (match) => quoted(match[1]) ?? bareValue(match[1], path);
    if (path !== overlay) {
      yield* at(
        'updater-public-key',
        [...text.matchAll(configuredKey)].filter((match) => isSet(valueOf(match))),
      );
    }
    yield* at(
      'signing-identity',
      [...text.matchAll(identity)].filter((match) => !['-', 'null'].includes(valueOf(match))),
    );
  }
  yield* at(
    'secret-value',
    [...text.matchAll(assignment)].filter((match) => isSet(assignedValue(match, path))),
  );
}

function trackedFiles(root) {
  const result = spawnSync('git', ['-C', root, 'ls-files', '-z'], {
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
  });
  if (result.error || result.status !== 0) {
    throw new CheckFailure(
      `git ls-files did not run (${(result.error?.message ?? result.stderr).trim()})`,
    );
  }
  return [...new Set(result.stdout.split('\0').filter(Boolean))];
}

function textOf(file) {
  const bytes = readFileSync(file);
  const isUtf16 = bytes[0] === 0xff && bytes[1] === 0xfe;
  return bytes.toString(isUtf16 ? 'utf16le' : 'latin1');
}

function main() {
  const { root } = readOptions([]);
  const violations = trackedFiles(root).flatMap((path) => {
    const found = keyFile.test(basename(path)) ? [`${path} key-file`] : [];
    const file = join(root, path);
    if (!lstatSync(file, { throwIfNoEntry: false })?.isFile()) return found;
    const text = textOf(file);
    const hits = [...findings(text, path)].map(
      ({ rule, index }) => `${path}:${text.slice(0, index).split('\n').length} ${rule}`,
    );
    return [...found, ...new Set(hits)];
  });
  if (violations.length > 0) {
    throw new CheckFailure(['tracked files with a key, a secret or an identity:', ...violations]);
  }
  return 'ok';
}

await runAsScript(import.meta.url, main);
