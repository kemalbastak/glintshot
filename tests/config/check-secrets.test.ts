// @vitest-environment node
import { execFileSync } from 'node:child_process';
import { symlinkSync } from 'node:fs';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { ScriptTree } from '../setup/script-tree';

const script = 'check-secrets.mjs';
const base64 = (text: string): string => Buffer.from(text).toString('base64');
const fence = '-'.repeat(5);
const comment = 'untrusted comment:';
const keyBytes = Buffer.concat([Buffer.from('Ed'), Buffer.alloc(40, 7)]);
const publicKey = keyBytes.toString('base64');
const password = ['hunter', 'two', 'forever'].join('-');
const overlay = 'src-tauri/tauri.release.conf.json';

let tree: ScriptTree;

beforeEach(() => {
  tree = new ScriptTree();
  execFileSync('git', ['init', '--quiet', tree.root]);
});

afterEach(() => {
  tree.remove();
});

function track(): void {
  execFileSync('git', ['-C', tree.root, 'add', '--all', '--force']);
}

describe('check-secrets', () => {
  it('accepts placeholders, references, signatures and the key in the release overlay', () => {
    const signature = base64(`${comment} signature from tauri secret key\nRUQ\n`);
    tree.put('latest.json', JSON.stringify({ signature }));
    tree.put(overlay, JSON.stringify({ pubkey: base64(`${comment} minisign public key: A`) }));
    tree.put('conf.json', JSON.stringify({ signingIdentity: '-', pubkey: '' }));
    tree.put(
      '.github/workflows/release.yml',
      [
        'APPLE_ID: ${{ secrets.APPLE_ID }}',
        "HAS_APPLE_ID: ${{ secrets.APPLE_ID != '' }}",
        'APPLE_API_KEY_PATH: key.txt',
      ].join('\n'),
    );
    tree.put(
      'docs/steps.md',
      [
        'APPLE_PASSWORD=<app-specific-password>',
        'APPLE_TEAM_ID: "@TEAM@"',
        '`APPLE_ID`: the address of the account',
        'export APPLE_PASSWORD="$PASSWORD"',
      ].join('\n'),
    );
    tree.put('a.mjs', "const APPLE_ID = process.env.APPLE_ID;\nif (APPLE_ID === 'a') run();\n");
    track();
    expect(tree.run(script)).toEqual({ code: 0, output: 'check-secrets: ok\n' });
  });

  it.each([
    ['pem-block', 'notes.txt', `a\n${fence}BEGIN PRIVATE KEY${fence}`, 2],
    ['updater-secret-key', 'key.txt', `${comment} minisign secret key`, 1],
    ['updater-secret-key', 'key.txt', `${comment} rsign encrypted secret key`, 1],
    ['updater-secret-key', 'a.ts', `const a = '${base64(`${comment} minisign secret key\nR`)}'`, 1],
    ['updater-public-key', 'a.rs', `const KEY: &str = "${publicKey}";`, 1],
    ['updater-public-key', 'b.md', base64(`${comment} minisign public key: A\nR`), 1],
    ['updater-public-key', 'src-tauri/tauri.conf.json', '{\n"pubkey": "abc" }', 2],
    ['signing-identity', 'tauri.json', '{ "signingIdentity": "Developer ID" }', 1],
    ['secret-value', 'ci.yml', `env:\n  APPLE_PASSWORD: ${password}`, 2],
    ['secret-value', 'a.yml', `APPLE_CERTIFICATE: ${base64('abcde')}`, 1],
    ['secret-value', 'env.yml', `APPLE_ID: $A\nAPPLE_PASSWORD: ${password}`, 2],
    ['secret-value', 'ci.yml', 'APPLE_CERTIFICATE: |\n  TUlJ', 1],
    ['secret-value', 'run.sh', `export APPLE_PASSWORD=${password} && run`, 1],
    ['secret-value', 'a.json', `{ "AZURE_CLIENT_SECRET": "${password}" }`, 1],
    ['secret-value', 'a.rs', `const APPLE_ID: &str = "${password}";`, 1],
    ['secret-value', 'a.ps1', `$env:WINGET_PKGS_TOKEN = '${password}'`, 1],
  ])('refuses %s in %s', (rule, path, content, line) => {
    tree.put(path, content);
    track();
    const { code, output } = tree.run(script);
    expect(code).toBe(1);
    expect(output).toContain(`${path}:${line} ${rule}`);
    for (const value of [password, publicKey, 'PRIVATE KEY', 'Developer ID', 'TUlJ']) {
      expect(output).not.toContain(value);
    }
  });

  it.each(['a.p12', 'a.pfx', 'certs/a b.P8', 'a.key', 'a.pem', 'AuthKey_ABC.txt'])(
    'refuses the key file %s',
    (path) => {
      tree.put(path, '');
      track();
      const { code, output } = tree.run(script);
      expect(code).toBe(1);
      expect(output).toContain(`${path} key-file`);
    },
  );

  it('reads UTF-16 files as PowerShell writes them', () => {
    tree.put('key.txt', Buffer.from(`\uFEFF${fence}BEGIN PRIVATE KEY${fence}`, 'utf16le'));
    track();
    expect(tree.run(script).output).toContain('key.txt:1 pem-block');
  });

  it('ignores untracked files and does not follow links', () => {
    tree.put('clean file.txt', 'nothing');
    const outside = new ScriptTree();
    try {
      outside.put('outside.txt', `${comment} minisign secret key`);
      symlinkSync(outside.path('outside.txt'), tree.path('link.txt'));
      track();
      tree.put('untracked.pem', `${fence}BEGIN PRIVATE KEY${fence}`);
      expect(tree.run(script)).toEqual({ code: 0, output: 'check-secrets: ok\n' });
    } finally {
      outside.remove();
    }
  });
});
