import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { CheckFailure, readOptions, runAsScript } from './cli.mjs';
import { idsOf, isAllowed, parseSpdx } from './spdx.mjs';

const APP = 'glintshot-app';
const FONT_LICENCE = 'OFL-1.1';
const MAX_JSON_BYTES = 2_000_000;
const CLARIFICATIONS = 'scripts/license-clarifications.json';
const JSON_FILE = 'src/assets/third-party-licenses.json';
const MARKDOWN_FILE = 'THIRD-PARTY-LICENSES.md';
const FONTS = 'src/assets/fonts';

const licenceFile = /^(?:licen[cs]e|copying|unlicense)(?:[-_.].*)?$/i;
const noticeFile = /^(?:copyright|notice)(?:[-_.].*)?$/i;
const metadataFile = /\.spdx$/i;

const labelOf = ({ name, version }) => `${name} ${version}`;
const byCodeUnits = (a, b) => (a < b ? -1 : Number(a > b));
const normalized = (text) =>
  text
    .replace(/^\uFEFF/, '')
    .replace(/[^\S\n]+$/gm, '')
    .replace(/^\n+/, '')
    .trimEnd();

function readText(path) {
  const bytes = readFileSync(path);
  const text = bytes.toString('utf8');
  return normalized(text.includes('\uFFFD') ? bytes.toString('latin1') : text);
}

function licencePolicy(root) {
  const text = readFileSync(join(root, 'deny.toml'), 'utf8');
  const list = (key) => {
    const items = new RegExp(`^${key}\\s*=\\s*\\[([^\\]]*)\\]`, 'm').exec(text)?.[1] ?? '';
    return [...items.matchAll(/"([^"]+)"/g)].map((match) => match[1]);
  };
  const policy = { targets: list('targets'), allowed: new Set(list('allow')) };
  if (policy.targets.length === 0 || policy.allowed.size === 0) {
    throw new CheckFailure('deny.toml has no targets or no allowed licences');
  }
  return policy;
}

function cargoMetadata(root, target) {
  const result = spawnSync(
    'cargo',
    [
      'metadata',
      '--format-version=1',
      '--locked',
      '--offline',
      `--filter-platform=${target}`,
      `--manifest-path=${join(root, 'Cargo.toml')}`,
    ],
    { cwd: root, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024 },
  );
  if (result.error || result.status !== 0) {
    const reason = result.error?.message ?? /^error: .*$/m.exec(result.stderr)?.[0];
    throw new CheckFailure(
      `cargo metadata did not run for ${target} (${reason ?? result.stderr.trim()}); run "cargo fetch --locked" once and try again`,
    );
  }
  return JSON.parse(result.stdout);
}

function linkedCrates({ packages, resolve, workspace_members: members }) {
  const packageOf = new Map(packages.map((entry) => [entry.id, entry]));
  const nodeOf = new Map(resolve.nodes.map((node) => [node.id, node]));
  const isMacro = (id) => packageOf.get(id).targets.some(({ kind }) => kind.includes('proc-macro'));
  const start = packages.find(({ name, id }) => name === APP && members.includes(id));
  if (!start) throw new CheckFailure(`${APP} is not in the workspace`);
  const seen = new Set([start.id]);
  for (const id of seen) {
    for (const { pkg, dep_kinds: kinds } of nodeOf.get(id).deps) {
      if (kinds.some(({ kind }) => kind === null) && !isMacro(pkg)) seen.add(pkg);
    }
  }
  return [...seen].filter((id) => !members.includes(id)).map((id) => packageOf.get(id));
}

function shippedCrates(root, targets) {
  const crates = new Map(
    targets
      .flatMap((target) => linkedCrates(cargoMetadata(root, target)))
      .map((entry) => [entry.id, entry]),
  );
  return [...crates.values()].map((entry) => ({
    kind: 'crate',
    name: entry.name,
    version: entry.version,
    license: entry.license,
    folder: dirname(entry.manifest_path),
    namedFile: entry.license_file,
  }));
}

async function bundledModules(root) {
  process.env.NODE_ENV = 'production';
  const { build } = await import('vite');
  const ids = new Set();
  await build({
    configFile: join(root, 'vite.config.ts'),
    logLevel: 'silent',
    build: { write: false },
    plugins: [
      {
        name: 'module-list',
        generateBundle(_, bundle) {
          for (const { moduleIds = [] } of Object.values(bundle)) {
            for (const id of moduleIds) ids.add(id);
          }
        },
      },
    ],
  });
  return ids;
}

async function shippedNpmPackages(root) {
  const folders = new Set();
  for (const id of await bundledModules(root)) {
    const path = id.replaceAll('\\', '/').split('?')[0];
    const folder = /^\0?(.*\/node_modules\/(?:@[^/]+\/)?[^/]+)\//.exec(path)?.[1];
    if (folder) folders.add(folder);
  }
  return [...folders].map((folder) => {
    const { name, version, license } = JSON.parse(
      readFileSync(join(folder, 'package.json'), 'utf8'),
    );
    return { kind: 'npm', name, version, license, folder };
  });
}

function shippedFonts(root) {
  const folder = join(root, FONTS);
  const sources = readFileSync(join(folder, 'SOURCES.txt'), 'utf8').split(/\n\s*\n/);
  return readdirSync(folder)
    .filter((file) => file.endsWith('.woff2'))
    .map((file) => {
      const source = sources.find((text) => text.startsWith(`${file} (`)) ?? '';
      const [, name, version] = /^\S+ \((.+) ([\d.]+)\)/.exec(source) ?? [];
      const licence = /^\s*licence: (\S+)/m.exec(source)?.[1];
      if (!name || !licence) throw new CheckFailure(`SOURCES.txt does not describe ${file}`);
      const text = readText(join(folder, licence));
      if (!/SIL OPEN FONT LICENSE/i.test(text)) {
        throw new CheckFailure(`${name} ${version}: ${licence} is not the OFL`);
      }
      return { kind: 'font', name, version, license: FONT_LICENCE, texts: [text] };
    });
}

function ownTexts({ folder, namedFile }) {
  const files = readdirSync(folder, { withFileTypes: true })
    .filter((entry) => !entry.isDirectory() && !metadataFile.test(entry.name))
    .map((entry) => entry.name)
    .sort(byCodeUnits);
  const read = (names) => names.map((name) => readText(join(folder, name))).filter(Boolean);
  const named = namedFile ? [namedFile] : [];
  const licences = read([
    ...named,
    ...files.filter((name) => licenceFile.test(name) && !named.includes(name)),
  ]);
  return licences.length === 0
    ? []
    : [...licences, ...read(files.filter((name) => noticeFile.test(name)))];
}

function readClarifications(root) {
  const { texts, clarifications } = JSON.parse(readFileSync(join(root, CLARIFICATIONS), 'utf8'));
  return clarifications.map(({ crate, version, license, texts: parts }) => {
    const label = `${crate} ${version}`;
    return {
      label,
      crate,
      license,
      texts: parts.map(({ source, sha256 }) => {
        const text = texts[sha256];
        if (!text || createHash('sha256').update(text).digest('hex') !== sha256) {
          throw new CheckFailure(`${CLARIFICATIONS}: ${label} has no text with the hash ${sha256}`);
        }
        if (source !== 'spdx-standard' && !source?.startsWith('https://')) {
          throw new CheckFailure(
            `${CLARIFICATIONS}: ${label} does not name the source of its text`,
          );
        }
        return normalized(text);
      }),
    };
  });
}

function licenceProblem(entry, allowed, clarification) {
  const label = labelOf(entry);
  if (!entry.license) return `${label} names no licence`;
  let parsed;
  try {
    parsed = parseSpdx(entry.license);
  } catch (error) {
    if (!(error instanceof SyntaxError)) throw error;
    return `${label} has an unreadable licence: ${entry.license}`;
  }
  if (!isAllowed(parsed, allowed)) {
    return `${label}: deny.toml does not allow ${entry.license}`;
  }
  if (clarification && !idsOf(parsed).includes(clarification.license)) {
    return `${label}: the clarification says ${clarification.license}, the crate ${entry.license}`;
  }
  return entry.texts.length === 0 ? `${label} has no licence text and no clarification` : undefined;
}

function withTexts(packages, clarifications, allowed) {
  const clarificationOf = new Map(clarifications.map((entry) => [entry.label, entry]));
  const used = new Set();
  const problems = [];
  const complete = packages.map((entry) => {
    const own = ownTexts(entry);
    const clarification =
      own.length === 0 && entry.kind === 'crate' ? clarificationOf.get(labelOf(entry)) : undefined;
    if (clarification) used.add(clarification);
    const result = { ...entry, texts: clarification?.texts ?? own };
    const problem = licenceProblem(result, allowed, clarification);
    if (problem) problems.push(problem);
    return result;
  });
  for (const unused of clarifications.filter((entry) => !used.has(entry))) {
    problems.push(`${CLARIFICATIONS}: ${unused.label} is not needed by this build`);
  }
  if (problems.length > 0) throw new CheckFailure(problems);
  return complete;
}

function numbered(packages) {
  const numbers = new Map();
  const numberOf = (text) => {
    if (!numbers.has(text)) numbers.set(text, numbers.size);
    return numbers.get(text);
  };
  const listed = packages
    .sort((a, b) => byCodeUnits(a.name, b.name) || byCodeUnits(a.version, b.version))
    .map(({ kind, name, version, license, texts }) => ({
      name,
      version,
      license,
      kind,
      texts: [...new Set(texts.map(numberOf))],
    }));
  return { packages: listed, texts: [...numbers.keys()] };
}

function markdownOf({ packages, texts }) {
  const rows = packages.map(
    ({ name, version, license, texts: numbers }) =>
      `| ${name} | ${version} | ${license} | ${numbers.map((number) => number + 1).join(', ')} |`,
  );
  const sections = texts.map((text, index) => {
    const longest = Math.max(2, ...[...text.matchAll(/`+/g)].map(([run]) => run.length));
    const fence = '`'.repeat(longest + 1);
    return `### Text ${index + 1}\n\n${fence}text\n${text}\n${fence}\n`;
  });
  return [
    '# Third-party licences\n',
    'Generated by `node scripts/gen-licenses.mjs`. Do not edit this file by hand.\n',
    'Glintshot ships the Rust crates, npm packages and fonts below. The last column gives the numbers',
    'of the licence texts that follow the table.\n',
    '| Name | Version | Licence | Texts |\n| --- | --- | --- | --- |',
    `${rows.join('\n')}\n`,
    '## Licence texts\n',
    sections.join('\n'),
  ].join('\n');
}

function committed(path) {
  try {
    return readFileSync(path, 'utf8');
  } catch (error) {
    if (error.code === 'ENOENT') return undefined;
    throw error;
  }
}

function changedPackages(before, after) {
  const labels = (text) => new Set((text ? JSON.parse(text).packages : []).map(labelOf));
  const [old, current] = [labels(before), labels(after)];
  const changes = [
    ...[...current].filter((label) => !old.has(label)).map((label) => `new: ${label}`),
    ...[...old].filter((label) => !current.has(label)).map((label) => `gone: ${label}`),
  ];
  return changes.length > 0 ? ` (${changes.join(', ')})` : '';
}

async function main() {
  const { root, check } = readOptions([], [], ['check']);
  const { targets, allowed } = licencePolicy(root);
  const packages = [...shippedCrates(root, targets), ...(await shippedNpmPackages(root))];
  const licences = numbered([
    ...withTexts(packages, readClarifications(root), allowed),
    ...shippedFonts(root),
  ]);
  const json = `${JSON.stringify(licences, null, 2)}\n`;
  if (Buffer.byteLength(json) > MAX_JSON_BYTES) {
    throw new CheckFailure(
      `${basename(JSON_FILE)} has ${Buffer.byteLength(json)} bytes, above 2 MB`,
    );
  }
  const files = [
    [JSON_FILE, json],
    [MARKDOWN_FILE, markdownOf(licences)],
  ];
  if (check) {
    const stale = files.filter(([path, text]) => committed(join(root, path)) !== text);
    if (stale.length > 0) {
      const changes = changedPackages(committed(join(root, JSON_FILE)), json);
      throw new CheckFailure(
        `${stale.map(([path]) => path).join(' and ')} differ from this build${changes}; run "node scripts/gen-licenses.mjs"`,
      );
    }
  } else {
    for (const [path, text] of files) writeFileSync(join(root, path), text);
  }
  return `${licences.packages.length} packages, ${licences.texts.length} texts, ${Buffer.byteLength(json)} bytes`;
}

await runAsScript(import.meta.url, main);
