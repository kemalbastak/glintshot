import { spawnSync } from 'node:child_process';
import {
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { CheckFailure, readOptions, runAsScript } from './cli.mjs';
import { SECRET_NAMES, VARIABLE_NAMES } from './release-names.mjs';

const scripts = dirname(fileURLToPath(import.meta.url));
const minutes = (count) => count * 60_000;
const SHORT = minutes(2);
const LONG = minutes(10);
const BUILD = minutes(50);
const OUTPUT_LINES = 15;
const SIZE_LIMIT_MB = 25;
const hidden = new Set([...SECRET_NAMES, ...VARIABLE_NAMES]);
const overlayPath = 'src-tauri/tauri.release.conf.json';
const noUpdaterArtifacts = JSON.stringify({ bundle: { createUpdaterArtifacts: false } });
const unreachable = 'http://127.0.0.1:9';
const unreachableProxy = Object.fromEntries(
  ['http_proxy', 'https_proxy', 'all_proxy', 'HTTP_PROXY', 'HTTPS_PROXY', 'ALL_PROXY'].map(
    (name) => [name, unreachable],
  ),
);
const archsOf = {
  'universal-apple-darwin': ['arm64', 'x86_64'],
  'aarch64-apple-darwin': ['arm64'],
  'x86_64-apple-darwin': ['x86_64'],
};

function childEnvironment(changes) {
  const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => !hidden.has(name)));
  for (const [name, value] of Object.entries(changes)) {
    if (value === undefined) delete env[name];
    else env[name] = value;
  }
  return env;
}

function run(command, args, { cwd, timeout = SHORT, env = {} } = {}) {
  const result = spawnSync(command, args, {
    cwd,
    timeout,
    env: childEnvironment(env),
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
  });
  const output = `${result.stdout ?? ''}${result.stderr ?? ''}`;
  return {
    output,
    status: result.status,
    missing: result.error?.code === 'ENOENT',
    timedOut: result.error?.code === 'ETIMEDOUT',
    error: result.error,
  };
}

function tail(text) {
  return text.trimEnd().split('\n').slice(-OUTPUT_LINES).join('\n');
}

function must(result, what) {
  if (result.missing) throw new CheckFailure(`${what}: the program is not installed`);
  if (result.timedOut) throw new CheckFailure(`${what}: no end within the time limit`);
  if (result.error) throw new CheckFailure(`${what}: ${result.error.message}`);
  if (result.status !== 0)
    throw new CheckFailure(`${what}: exit ${result.status}\n${tail(result.output)}`);
  return result.output;
}

const node = (script, args, options) =>
  run(process.execPath, [join(scripts, script), ...args], options);
const readJson = (path) => JSON.parse(readFileSync(path, 'utf8'));
const put = (path, text) => {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
};

function fixtureSignature(version) {
  const lines = [
    'untrusted comment: signature of a fixture',
    Buffer.concat([Buffer.from('ED'), Buffer.alloc(72, 1)]).toString('base64'),
    `trusted comment: timestamp:1\tfile:fixture\tversion:${version}`,
    Buffer.alloc(64, 2).toString('base64'),
  ];
  return Buffer.from(`${lines.join('\n')}\n`).toString('base64');
}

function fixtures({ root, work }) {
  const folder = join(work, 'fixtures');
  const { version, productName } = readJson(join(root, 'src-tauri/tauri.conf.json'));
  if (!existsSync(folder)) {
    put(join(folder, 'package.json'), JSON.stringify({ license: 'MIT' }));
    put(join(folder, 'Cargo.toml'), '[workspace.package]\nlicense = "MIT"\n');
    put(
      join(folder, 'src-tauri/tauri.conf.json'),
      readFileSync(join(root, 'src-tauri/tauri.conf.json')),
    );
    put(join(folder, `${productName}_${version}_universal.dmg`), 'fixture dmg');
    put(join(folder, `${productName}_${version}_x64-setup.exe`), 'fixture exe');
    put(join(folder, 'notes.md'), 'Fixture notes\n');
    for (const name of [`${productName}.app.tar.gz`, `${productName}_${version}_x64-setup.exe`]) {
      put(join(folder, 'artifacts', name), 'fixture archive');
      put(join(folder, 'artifacts', `${name}.sig`), fixtureSignature(version));
    }
  }
  return { folder, version, productName };
}

function renderedCask(context) {
  const { folder, version, productName } = fixtures(context);
  const out = join(context.work, 'packaging');
  const cask = join(out, 'homebrew/glintshot.rb');
  if (!existsSync(cask)) {
    must(
      node('render-packaging.mjs', [
        ...['--root', folder, '--version', version, '--owner', 'owner', '--repo', 'repo'],
        ...['--dmg', join(folder, `${productName}_${version}_universal.dmg`)],
        ...['--exe', join(folder, `${productName}_${version}_x64-setup.exe`)],
        ...['--templates', join(context.root, 'packaging'), '--out', out],
      ]),
      'render-packaging',
    );
  }
  return cask;
}

function optional(tool, check) {
  if (run(tool, ['--version']).missing) return { skip: 'not installed' };
  return check();
}

const checks = [
  {
    name: 'check:secrets',
    run: ({ root }) => must(node('check-secrets.mjs', ['--root', root]), 'check:secrets'),
  },
  {
    name: 'check:licenses',
    run: ({ root }) =>
      must(
        node('gen-licenses.mjs', ['--check', '--root', root], { timeout: LONG }),
        'check:licenses',
      ),
  },
  {
    name: 'check:docs',
    run: ({ root }) => must(node('check-known-limitations.mjs', ['--root', root]), 'check:docs'),
  },
  {
    name: 'config-tests',
    run: ({ root }) =>
      must(
        run(
          process.execPath,
          [
            join(root, 'node_modules/vitest/vitest.mjs'),
            'run',
            '--project',
            'unit',
            'tests/config',
          ],
          { cwd: root, timeout: LONG },
        ),
        'config-tests',
      ),
  },
  {
    name: 'make-latest-json',
    run: (context) => {
      const { folder, version } = fixtures(context);
      const out = join(context.work, 'latest.json');
      const base = `https://github.com/owner/repo/releases/download/v${version}`;
      must(
        node('make-latest-json.mjs', [
          ...['--artifacts', join(folder, 'artifacts'), '--base-url', base, '--version', version],
          ...['--notes', join(folder, 'notes.md'), '--pub-date', '2026-01-01T00:00:00Z'],
          ...['--out', out],
        ]),
        'make-latest-json',
      );
      const platforms = Object.keys(readJson(out).platforms).sort();
      const expected = ['darwin-aarch64', 'darwin-x86_64', 'windows-x86_64'];
      if (platforms.join() !== expected.join()) {
        throw new CheckFailure(
          `latest.json has ${platforms.join(', ')}, not ${expected.join(', ')}`,
        );
      }
    },
  },
  { name: 'render-packaging', run: (context) => void renderedCask(context) },
  {
    name: 'cask-syntax',
    run: (context) =>
      optional('ruby', () => {
        must(run('ruby', ['-c', renderedCask(context)]), 'ruby -c');
      }),
  },
  {
    name: 'brew-style',
    run: (context) =>
      optional('brew', () => {
        const result = run('brew', ['style', renderedCask(context)], {
          timeout: SHORT / 2,
          env: { HOMEBREW_NO_AUTO_UPDATE: '1', HOMEBREW_NO_ANALYTICS: '1', ...unreachableProxy },
        });
        if (result.timedOut || (result.status !== 0 && !/\binspected\b/.test(result.output))) {
          return { skip: 'not run, it wants to download something' };
        }
        must(result, 'brew style');
      }),
  },
  {
    name: 'actionlint',
    run: ({ root }) =>
      optional('actionlint', () => {
        const folder = join(root, '.github/workflows');
        const files = existsSync(folder)
          ? readdirSync(folder).filter((name) => /\.ya?ml$/.test(name))
          : [];
        if (files.length === 0) return { skip: 'no workflow files' };
        must(
          run(
            'actionlint',
            files.map((name) => join(folder, name)),
          ),
          'actionlint',
        );
      }),
  },
];

function binaryName(root) {
  const manifest = readFileSync(join(root, 'src-tauri/Cargo.toml'), 'utf8');
  const name = /^\[package\][^[]*?^name\s*=\s*"([^"]+)"/ms.exec(manifest)?.[1];
  if (!name) throw new CheckFailure('src-tauri/Cargo.toml names no package');
  return name;
}

function copyWorkingTree(root, destination) {
  const listed = must(
    run('git', ['-C', root, 'ls-files', '-z', '--cached', '--others', '--exclude-standard']),
    'git ls-files',
  );
  for (const path of listed.split('\0').filter(Boolean)) {
    const source = join(root, path);
    if (path.split('/')[0] === 'node_modules' || !existsSync(source)) continue;
    mkdirSync(dirname(join(destination, path)), { recursive: true });
    cpSync(source, join(destination, path));
  }
}

const tauri = (root, args, env) =>
  run(process.execPath, [join(root, 'node_modules/@tauri-apps/cli/tauri.js'), ...args], {
    cwd: root,
    timeout: BUILD,
    env: { ...env, CARGO_TARGET_DIR: undefined, CI: 'true' },
  });

function configArguments(root) {
  return ['--config', join(root, overlayPath), '--config', noUpdaterArtifacts];
}

function bundledApp({ clean, target, productName }) {
  return join(clean, 'target', target, 'release/bundle/macos', `${productName}.app`);
}

const normalisedPlist = (text) =>
  /<plist[^>]*>([\s\S]*)<\/plist>/
    .exec(text)?.[1]
    .replace(/\s+/g, '')
    .replace('<dict/>', '<dict></dict>');

const buildChecks = [
  {
    name: 'build-program',
    run: ({ root, target }) => {
      must(
        tauri(root, ['build', '--no-bundle', '--target', target, ...configArguments(root)]),
        'tauri build --no-bundle',
      );
    },
  },
  {
    name: 'bundle-clean-checkout',
    run: (context) => {
      const { root, target, work } = context;
      const clean = join(work, 'clean');
      copyWorkingTree(root, clean);
      const binary = join('target', target, 'release', binaryName(root));
      if (!existsSync(join(root, binary))) throw new CheckFailure(`${binary} was not built`);
      mkdirSync(dirname(join(clean, binary)), { recursive: true });
      cpSync(join(root, binary), join(clean, binary));
      must(
        run('pnpm', ['install', '--frozen-lockfile', '--ignore-scripts', '--offline'], {
          cwd: clean,
          timeout: LONG,
        }),
        'pnpm install --ignore-scripts',
      );
      must(
        tauri(clean, [
          'bundle',
          '--target',
          target,
          '--bundles',
          'app',
          'dmg',
          ...configArguments(clean),
        ]),
        'tauri bundle',
      );
      context.clean = clean;
      context.productName = readJson(join(root, 'src-tauri/tauri.conf.json')).productName;
    },
  },
  {
    name: 'lipo',
    run: (context) => {
      const app = bundledApp(context);
      const binary = join(app, 'Contents/MacOS', binaryName(context.root));
      const archs = must(run('lipo', ['-archs', binary]), 'lipo -archs')
        .trim()
        .split(/\s+/)
        .sort();
      const expected = [...archsOf[context.target]].sort();
      if (archs.join() !== expected.join()) {
        throw new CheckFailure(`${binary} has ${archs.join(' ')}, not ${expected.join(' ')}`);
      }
      return { detail: archs.join(' ') };
    },
  },
  {
    name: 'codesign',
    run: (context) => {
      const output = must(run('codesign', ['-dvv', bundledApp(context)]), 'codesign -dvv');
      if (!/flags=0x[0-9a-f]+\([^)]*\bruntime\b/.test(output)) {
        throw new CheckFailure('codesign shows no runtime flag');
      }
      if (!/Signature=adhoc/.test(output)) throw new CheckFailure('the signature is not ad hoc');
    },
  },
  {
    name: 'entitlements',
    run: (context) => {
      const shown = must(
        run('codesign', ['-d', '--entitlements', ':-', bundledApp(context)]),
        'codesign -d --entitlements',
      );
      const wanted = readFileSync(join(context.root, 'src-tauri/entitlements.plist'), 'utf8');
      const actual = normalisedPlist(shown);
      if (actual === undefined || actual !== normalisedPlist(wanted)) {
        throw new CheckFailure('the entitlements of the app differ from entitlements.plist');
      }
    },
  },
  {
    name: 'check:dist',
    run: ({ root }) => must(node('check-dist.mjs', ['--root', root]), 'check:dist'),
  },
  {
    name: 'check:size',
    run: (context) => {
      const output = must(node('check-bundle-size.mjs', ['--root', context.clean]), 'check:size');
      return { detail: `${/([\d.]+) MB/.exec(output)?.[1] ?? '?'} MB, limit ${SIZE_LIMIT_MB} MB` };
    },
  },
];

function select(wanted, build) {
  const all = [...checks, ...(build ? buildChecks : [])];
  if (wanted === undefined) return all;
  const names = wanted.split(',');
  const unknown = names.filter((name) => !all.some((check) => check.name === name));
  if (unknown.length > 0) throw new CheckFailure(`no check named ${unknown.join(', ')}`);
  return all.filter((check) => names.includes(check.name));
}

function execute(check, context) {
  try {
    return check.run(context) ?? {};
  } catch (error) {
    if (!(error instanceof CheckFailure)) throw error;
    process.stdout.write(`FAIL ${check.name}\n  ${error.message.replaceAll('\n', '\n  ')}\n`);
    throw new CheckFailure(`${check.name} failed`);
  }
}

function main() {
  const options = readOptions([], ['target', 'only'], ['build']);
  const target = options.target ?? 'universal-apple-darwin';
  if (!archsOf[target]) throw new CheckFailure(`--target ${target} is not a macOS target`);
  const selected = select(options.only, options.build === true);
  const work = mkdtempSync(join(tmpdir(), 'glintshot release-check '));
  const context = { root: options.root, target, work };
  try {
    for (const check of selected) {
      const { skip, detail } = execute(check, context);
      const suffix = detail ? `: ${detail}` : '';
      process.stdout.write(skip ? `skip ${check.name}: ${skip}\n` : `ok ${check.name}${suffix}\n`);
    }
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
  return `${selected.length} checks`;
}

await runAsScript(import.meta.url, main);
