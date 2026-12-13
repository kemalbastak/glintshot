// @vitest-environment node
import { existsSync, readFileSync } from 'node:fs';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { ScriptTree } from '../setup/script-tree';

const script = 'make-latest-json.mjs';
const base = 'https://github.com/owner/repo/releases/download/v0.3.0';
const archive = 'Glintshot.app.tar.gz';
const installer = 'Glintshot 0.3.0_x64-setup.exe';

interface Latest {
  version: string;
  notes: string;
  pub_date: string;
  platforms: Record<string, { url: string; signature: string }>;
}

function signature({
  algorithm = 'ED',
  fields = 'timestamp:1\tfile:a\tversion:0.3.0',
} = {}): string {
  const lines = [
    'untrusted comment: signature from tauri secret key',
    Buffer.concat([Buffer.from(algorithm), Buffer.alloc(72, 1)]).toString('base64'),
    `trusted comment: ${fields}`,
    Buffer.alloc(64, 2).toString('base64'),
  ];
  return Buffer.from(`${lines.join('\n')}\n`).toString('base64');
}

let tree: ScriptTree;

beforeEach(() => {
  tree = new ScriptTree();
  for (const name of [archive, installer]) {
    tree.put(`artifacts/${name}`, name);
    tree.put(`artifacts/${name}.sig`, signature());
  }
  tree.put('notes.md', 'First line\n');
});

afterEach(() => {
  tree.remove();
});

function run(overrides: Record<string, string> = {}): { code: number | null; output: string } {
  const options = {
    artifacts: tree.path('artifacts'),
    'base-url': base,
    version: '0.3.0',
    notes: tree.path('notes.md'),
    'pub-date': '2026-12-14T10:00:00Z',
    out: tree.path('latest.json'),
    ...overrides,
  };
  return tree.run(
    script,
    Object.entries(options).flatMap(([name, value]) => [`--${name}`, value]),
  );
}

const written = (): Latest => JSON.parse(readFileSync(tree.path('latest.json'), 'utf8')) as Latest;

describe('make-latest-json', () => {
  it('describes both macOS targets with one archive and Windows with the installer', () => {
    expect(run().code).toBe(0);
    const mac = { url: `${base}/${archive}`, signature: signature() };
    expect(written()).toEqual({
      version: '0.3.0',
      notes: 'First line',
      pub_date: '2026-12-14T10:00:00Z',
      platforms: {
        'darwin-aarch64': mac,
        'darwin-x86_64': mac,
        'windows-x86_64': {
          url: `${base}/Glintshot%200.3.0_x64-setup.exe`,
          signature: signature(),
        },
      },
    });
  });

  it.each([
    ['0.2.9', 0],
    ['0.3.0-rc.1', 0],
    ['0.3.0', 1],
    ['0.10.0', 1],
  ])('compares with the previous version %s', (version, code) => {
    tree.put('previous.json', JSON.stringify({ version }));
    expect(run({ previous: tree.path('previous.json') }).code).toBe(code);
    expect(existsSync(tree.path('latest.json'))).toBe(code === 0);
  });

  it.each([
    ['a version that is not semver', { version: 'v0.3.0' }, 'v0.3.0'],
    ['a version the app refuses', { version: `0.3.0-${'a'.repeat(27)}` }, '32'],
    ['a date without a time', { 'pub-date': '2026-12-14' }, 'pub-date'],
    ['an http address', { 'base-url': base.replace('https', 'http') }, 'https'],
    ['an address with a query', { 'base-url': `${base}?a=1` }, 'query'],
    ['an address that is none', { 'base-url': 'releases' }, 'releases'],
  ])('refuses %s', (_, overrides, message) => {
    const { code, output } = run(overrides);
    expect(code).toBe(1);
    expect(output).toContain(message);
    expect(output).not.toContain('    at ');
    expect(existsSync(tree.path('latest.json'))).toBe(false);
  });

  it.each([
    ['another version', signature({ fields: 'timestamp:1\tversion:0.2.0' }), '0.2.0'],
    ['no version', signature({ fields: 'timestamp:1\tfile:a' }), 'no version'],
    ['the old algorithm', signature({ algorithm: 'Ed' }), 'prehashed'],
    ['no signature in it', 'not a signature', 'minisign'],
    ['nothing in it', '', 'minisign'],
  ])('refuses a .sig with %s', (_, text, message) => {
    tree.put(`artifacts/${installer}.sig`, text);
    const { code, output } = run();
    expect(code).toBe(1);
    expect(output).toContain(`${installer}.sig`);
    expect(output).toContain(message);
    expect(existsSync(tree.path('latest.json'))).toBe(false);
  });

  it('refuses a missing .sig, a missing artifact and two artifacts of one kind', () => {
    tree.put('artifacts/Other.app.tar.gz', '');
    expect(run().output).toContain('2 files');
    tree.put('empty/readme.txt', '');
    expect(run({ artifacts: tree.path('empty') }).output).toContain('0 files');
    tree.put(`unsigned/${archive}`, '');
    tree.put(`unsigned/${installer}`, '');
    const { code, output } = run({ artifacts: tree.path('unsigned') });
    expect(code).toBe(1);
    expect(output).toContain(`${archive}.sig`);
    expect(existsSync(tree.path('latest.json'))).toBe(false);
  });
});
