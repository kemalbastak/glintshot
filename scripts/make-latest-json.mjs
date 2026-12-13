import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { CheckFailure, readOptions, runAsScript } from './cli.mjs';
import { compareSemver, isSemver } from './semver.mjs';

const MAX_VERSION_LENGTH = 32;
const PREHASHED = 'ED';
const artifactOf = {
  'darwin-aarch64': '.app.tar.gz',
  'darwin-x86_64': '.app.tar.gz',
  'windows-x86_64': '-setup.exe',
};
const rfc3339 = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:\d{2})$/;

function requireVersion(version, previous) {
  if (!isSemver(version)) throw new CheckFailure(`${version} is not a semver version`);
  if (version.length > MAX_VERSION_LENGTH) {
    throw new CheckFailure(`the version has more than ${MAX_VERSION_LENGTH} characters`);
  }
  if (previous === undefined) return;
  const before = JSON.parse(readFileSync(previous, 'utf8')).version;
  if (!isSemver(before)) throw new CheckFailure(`${previous} has no semver version`);
  if (compareSemver(version, before) <= 0) {
    throw new CheckFailure(`${version} is not higher than the previous version ${before}`);
  }
}

function baseAddress(text) {
  if (!URL.canParse(text)) throw new CheckFailure(`${text} is not an address`);
  const base = new URL(text);
  if (base.protocol !== 'https:') throw new CheckFailure(`${text} is not an https address`);
  if (base.search || base.hash || base.username || base.password) {
    throw new CheckFailure('the base address has a query, a fragment or a user');
  }
  return base.href.replace(/\/+$/, '');
}

function onlyArtifact(folder, ending) {
  const names = readdirSync(folder, { withFileTypes: true })
    .filter((entry) => entry.isFile() && entry.name.endsWith(ending))
    .map((entry) => entry.name);
  if (names.length !== 1) {
    throw new CheckFailure(`${folder} has ${names.length} files that end in ${ending}, not 1`);
  }
  return names[0];
}

function readSignature(folder, artifact, version) {
  const name = `${artifact}.sig`;
  const path = join(folder, name);
  if (!existsSync(path)) throw new CheckFailure(`${name} is missing`);
  const content = readFileSync(path, 'utf8').trim();
  const [comment = '', signature = '', trusted = '', global = ''] = Buffer.from(content, 'base64')
    .toString('utf8')
    .split(/\r?\n/);
  const bytes = Buffer.from(signature, 'base64');
  const isMinisign =
    comment.startsWith('untrusted comment: ') &&
    trusted.startsWith('trusted comment: ') &&
    bytes.length === 74 &&
    Buffer.from(global, 'base64').length === 64;
  if (!isMinisign) throw new CheckFailure(`${name} is not a minisign signature`);
  if (bytes.toString('latin1', 0, 2) !== PREHASHED) {
    throw new CheckFailure(`${name} is not prehashed`);
  }
  const signed = trusted
    .slice('trusted comment: '.length)
    .split('\t')
    .find((field) => field.startsWith('version:'))
    ?.slice('version:'.length);
  if (signed !== version) {
    throw new CheckFailure(`${name} is signed for ${signed ?? 'no version'}, not for ${version}`);
  }
  return content;
}

function platformEntry(folder, ending, base, version) {
  const artifact = onlyArtifact(folder, ending);
  const { href } = new URL(`${base}/${encodeURIComponent(artifact)}`);
  if (!href.startsWith(`${base}/`)) throw new CheckFailure(`${href} is not below ${base}`);
  return { url: href, signature: readSignature(folder, artifact, version) };
}

function main() {
  const options = readOptions(
    ['artifacts', 'base-url', 'version', 'notes', 'pub-date', 'out'],
    ['previous'],
  );
  const { artifacts, version } = options;
  requireVersion(version, options.previous);
  const date = options['pub-date'];
  if (!rfc3339.test(date) || Number.isNaN(Date.parse(date))) {
    throw new CheckFailure(`--pub-date ${date} is not a date and time of RFC 3339`);
  }
  const base = baseAddress(options['base-url']);
  const latest = {
    version,
    notes: readFileSync(options.notes, 'utf8').trim(),
    pub_date: date,
    platforms: Object.fromEntries(
      Object.entries(artifactOf).map(([target, ending]) => [
        target,
        platformEntry(artifacts, ending, base, version),
      ]),
    ),
  };
  writeFileSync(options.out, `${JSON.stringify(latest, null, 2)}\n`);
  return `${options.out} describes ${version}`;
}

await runAsScript(import.meta.url, main);
