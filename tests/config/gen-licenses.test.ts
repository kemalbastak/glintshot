// @vitest-environment node
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readFileSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { ScriptTree } from '../setup/script-tree';

const script = 'gen-licenses.mjs';
const jsonPath = 'src/assets/third-party-licenses.json';
const markdownPath = 'THIRD-PARTY-LICENSES.md';
const clarificationsPath = 'scripts/license-clarifications.json';

interface Licences {
  packages: {
    name: string;
    version: string;
    license: string;
    kind: 'crate' | 'npm' | 'font';
    texts: number[];
  }[];
  texts: string[];
}

interface Stub {
  license?: string | null;
  text?: string | null;
  extra?: string;
}

const clarifiedText = 'Clarified text\n';

let tree: ScriptTree;

function putCrate(name: string, { license = 'MIT', text = 'Shared text', extra = '' }: Stub = {}) {
  const line = license === null ? '' : `license = "${license}"\n`;
  tree.put(
    `stubs/${name}/Cargo.toml`,
    `[package]\nname = "${name}"\nversion = "1.0.0"\nedition = "2024"\n${line}${extra}`,
  );
  tree.put(`stubs/${name}/src/lib.rs`, '');
  if (text !== null) tree.put(`stubs/${name}/LICENSE-MIT`, text);
}

function putClarification(overrides: Record<string, unknown> = {}): void {
  const sha256 = createHash('sha256').update(clarifiedText).digest('hex');
  tree.put(
    clarificationsPath,
    JSON.stringify({
      texts: { [sha256]: clarifiedText },
      clarifications: [
        {
          crate: 'without-file',
          version: '1.0.0',
          license: 'MIT',
          texts: [{ source: 'https://example.com/LICENSE', sha256 }],
          ...overrides,
        },
      ],
    }),
  );
}

function lock(): void {
  execFileSync('cargo', ['generate-lockfile', '--offline'], { cwd: tree.root, stdio: 'pipe' });
}

beforeEach(() => {
  tree = new ScriptTree();
  tree.put('Cargo.toml', '[workspace]\nmembers = ["app"]\nexclude = ["stubs"]\nresolver = "3"\n');
  tree.put(
    'app/Cargo.toml',
    [
      '[package]',
      'name = "glintshot-app"',
      'version = "0.3.0"',
      'edition = "2024"',
      '[dependencies]',
      'linked = { path = "../stubs/linked" }',
      'without-file = { path = "../stubs/without-file" }',
      'a-macro = { path = "../stubs/a-macro" }',
      "[target.'cfg(windows)'.dependencies]",
      'windows-only = { path = "../stubs/windows-only" }',
      '[target.\'cfg(target_os = "linux")\'.dependencies]',
      'linux-only = { path = "../stubs/linux-only" }',
      '[build-dependencies]',
      'build-tool = { path = "../stubs/build-tool" }',
      '[dev-dependencies]',
      'test-tool = { path = "../stubs/test-tool" }',
      '',
    ].join('\n'),
  );
  tree.put('app/src/lib.rs', '');
  putCrate('linked', { extra: '[dependencies]\ndeep = { path = "../deep" }\n' });
  putCrate('deep', { text: 'Shared text\r\n' });
  putCrate('without-file', { text: null });
  putCrate('windows-only', { text: 'Windows text' });
  for (const name of ['linux-only', 'build-tool', 'test-tool']) {
    putCrate(name, { license: null, text: null });
  }
  putCrate('a-macro', { license: null, text: null, extra: '[lib]\nproc-macro = true\n' });
  putClarification();
  tree.put('deny.toml', readFileSync(resolve(import.meta.dirname, '..', '..', 'deny.toml')));
  tree.put('package.json', '{"type":"module"}');
  tree.put(
    'vite.config.ts',
    'const root = `${import.meta.dirname}/src`;\nexport default { root, build: { rollupOptions: { input: `${root}/main.js` } } };\n',
  );
  tree.put(
    'src/main.js',
    "import { used } from '@scope/used';\nimport 'unused';\nglobalThis.used = used;\n",
  );
  for (const name of ['@scope/used', 'unused']) {
    tree.put(
      `node_modules/${name}/package.json`,
      JSON.stringify({ name, version: '2.0.0', license: 'MIT', type: 'module', main: 'index.js' }),
    );
    tree.put(`node_modules/${name}/index.js`, 'export const used = { now: Date.now() };\n');
    tree.put(`node_modules/${name}/LICENSE`, `Text of ${name}`);
  }
  tree.put(
    'src/assets/fonts/SOURCES.txt',
    'Fonts\n\nSans.woff2 (Some Sans 4.1)\n  licence: OFL-Sans.txt (member LICENSE.txt)\n',
  );
  tree.put('src/assets/fonts/Sans.woff2', '');
  tree.put('src/assets/fonts/OFL-Sans.txt', 'SIL OPEN FONT LICENSE Version 1.1');
  lock();
});

afterEach(() => {
  tree.remove();
});

const licences = (): Licences => JSON.parse(readFileSync(tree.path(jsonPath), 'utf8')) as Licences;

describe('gen-licenses', () => {
  it('lists what is shipped, stores each text once and finds its own output up to date', () => {
    expect(tree.run(script)).toMatchObject({ code: 0 });
    const { packages, texts } = licences();
    expect(
      packages.map(({ name, kind, texts: numbers }) => [name, kind, numbers.map((n) => texts[n])]),
    ).toEqual([
      ['@scope/used', 'npm', ['Text of @scope/used']],
      ['Some Sans', 'font', ['SIL OPEN FONT LICENSE Version 1.1']],
      ['deep', 'crate', ['Shared text']],
      ['linked', 'crate', ['Shared text']],
      ['windows-only', 'crate', ['Windows text']],
      ['without-file', 'crate', ['Clarified text']],
    ]);
    expect(texts).toHaveLength(5);
    const markdown = readFileSync(tree.path(markdownPath), 'utf8');
    for (const { name, version } of packages)
      expect(markdown).toContain(`| ${name} | ${version} |`);
    for (const text of texts) expect(markdown).toContain(text);
    expect(tree.run(script, ['--check'])).toMatchObject({ code: 0 });
  });

  it('refuses committed files that differ from the build', () => {
    tree.run(script);
    putCrate('linked', { text: 'Other text' });
    lock();
    const changed = tree.run(script, ['--check']);
    expect(changed.code).toBe(1);
    expect(changed.output).toContain(jsonPath);
    expect(changed.output).toContain('deep 1.0.0');
    expect(licences().packages.map(({ name }) => name)).toContain('deep');

    tree.run(script);
    rmSync(tree.path(markdownPath));
    expect(tree.run(script, ['--check'])).toMatchObject({ code: 1 });
  });

  it('reads SPDX expressions against the list in deny.toml', () => {
    const expressions: [string, string][] = [
      ['either', 'GPL-3.0 OR MIT'],
      ['slash', 'GPL-3.0/Apache-2.0'],
      ['grouped', '(GPL-3.0 OR MIT) AND Unicode-3.0'],
      ['exception', 'Apache-2.0 WITH LLVM-exception'],
      ['bad-single', 'GPL-3.0'],
      ['bad-both', 'MIT AND GPL-3.0'],
      ['bad-precedence', 'GPL-3.0 OR MIT AND GPL-2.0'],
      ['bad-exception', 'MIT WITH Classpath-exception-2.0'],
      ['bad-syntax', 'MIT OR'],
    ];
    const dependencies = expressions.map(([name]) => `${name} = { path = "../${name}" }`);
    for (const [name, license] of expressions) putCrate(name, { license });
    putCrate('deep', { extra: `[dependencies]\n${dependencies.join('\n')}\n` });
    lock();
    const { code, output } = tree.run(script);
    expect(code).toBe(1);
    for (const [name] of expressions) {
      expect(output.includes(` ${name} 1.0.0`), name).toBe(name.startsWith('bad-'));
    }
  });

  it.each([
    ['a crate without a text', 'without-file 1.0.0', () => putClarification({ crate: 'other' })],
    ['an empty text', 'linked 1.0.0', () => tree.put('stubs/linked/LICENSE-MIT', ' \n')],
    [
      'a clarification of another version',
      'without-file 0.9.0',
      () => putClarification({ version: '0.9.0' }),
    ],
    [
      'a clarification that is not needed',
      'without-file 1.0.0',
      () => tree.put('stubs/without-file/LICENSE', 'Own text'),
    ],
    [
      'a clarification with a licence the crate does not offer',
      'ISC',
      () => putClarification({ license: 'ISC' }),
    ],
    [
      'a clarification whose text was changed',
      'without-file 1.0.0',
      () =>
        putClarification({
          texts: [{ source: 'https://example.com/LICENSE', sha256: '0'.repeat(64) }],
        }),
    ],
    [
      'a clarification without a source',
      'without-file 1.0.0',
      () =>
        putClarification({
          texts: [{ sha256: createHash('sha256').update(clarifiedText).digest('hex') }],
        }),
    ],
    [
      'an npm package without a text',
      '@scope/used 2.0.0',
      () => rmSync(tree.path('node_modules/@scope/used/LICENSE')),
    ],
    [
      'a font without the OFL',
      'Some Sans 4.1',
      () => tree.put('src/assets/fonts/OFL-Sans.txt', 'Other'),
    ],
    ['a font nobody described', 'Mono.woff2', () => tree.put('src/assets/fonts/Mono.woff2', '')],
    ['a file above 2 MB', '2 MB', () => putCrate('deep', { text: 'a'.repeat(2_000_000) })],
  ])('refuses %s and writes nothing', (_, message, plant) => {
    plant();
    const { code, output } = tree.run(script);
    expect(code).toBe(1);
    expect(output).toContain(message);
    expect(() => licences()).toThrow('ENOENT');
  });

  it('says what to run when the crate cache is incomplete', () => {
    tree.put(
      'stubs/deep/Cargo.toml',
      '[package]\nname = "deep"\nversion = "1.0.0"\nedition = "2024"\n[dependencies]\nnot-cached = "1"\n',
    );
    const lockFile = readFileSync(tree.path('Cargo.lock'), 'utf8')
      .replace(
        'name = "deep"\nversion = "1.0.0"\n',
        (entry) => `${entry}dependencies = ["not-cached"]\n`,
      )
      .concat(
        '\n[[package]]\nname = "not-cached"\nversion = "1.0.0"\n',
        'source = "registry+https://github.com/rust-lang/crates.io-index"\n',
        `checksum = "${'0'.repeat(64)}"\n`,
      );
    tree.put('Cargo.lock', lockFile);
    const { code, output } = tree.run(script, [], { CARGO_HOME: tree.path('cargo-home') });
    expect(code).toBe(1);
    expect(output).toContain('cargo fetch --locked');
    expect(output).not.toContain('    at ');
  });
});

describe('the committed licence list', () => {
  const root = resolve(import.meta.dirname, '..', '..');

  it('gives every package a text and has both fonts with the OFL', () => {
    const { packages, texts } = JSON.parse(readFileSync(join(root, jsonPath), 'utf8')) as Licences;
    for (const { name, version, license, texts: numbers } of packages) {
      expect(version, name).toMatch(/^\d/);
      expect(license, name).not.toBe('');
      expect(numbers.length, name).toBeGreaterThan(0);
      for (const number of numbers) expect(texts[number]?.trim(), name).toBeTruthy();
    }
    for (const font of ['Inter', 'JetBrains Mono']) {
      const entry = packages.find(({ name, kind }) => name === font && kind === 'font');
      expect(entry?.license).toBe('OFL-1.1');
      expect(texts[entry?.texts[0] ?? -1]).toMatch(/SIL OPEN FONT LICENSE Version 1\.1/);
    }
    const names = packages.map(({ name }) => name);
    expect(names).toEqual(
      expect.arrayContaining(['tauri', 'objc2-vision', 'konva', '@vue/runtime-dom']),
    );
    expect(names).toEqual(expect.arrayContaining(['webview2-com', 'windows']));
    expect(names.filter((name) => name.startsWith('glintshot'))).toEqual([]);
  });
});
