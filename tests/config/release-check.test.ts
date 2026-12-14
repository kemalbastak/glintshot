// @vitest-environment node
import { execFileSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { ScriptTree } from '../setup/script-tree';

const repoRoot = resolve(import.meta.dirname, '..', '..');
const script = 'release-check.mjs';
const source = readFileSync(join(repoRoot, 'scripts', script), 'utf8');
const names = [
  ...readFileSync(join(repoRoot, 'scripts', 'release-names.mjs'), 'utf8').matchAll(
    /^\s+'([A-Z0-9_]+)',$/gm,
  ),
].map((match) => match[1] as string);
const copied = [
  'src-tauri/tauri.conf.json',
  'packaging/homebrew/glintshot.rb.template',
  'packaging/winget/version.yaml.template',
  'packaging/winget/defaultLocale.en-US.yaml.template',
  'packaging/winget/installer.yaml.template',
];

let tree: ScriptTree;
let bin: string;

beforeEach(() => {
  tree = new ScriptTree();
  bin = mkdtempSync(join(tmpdir(), 'glintshot bin '));
  execFileSync('git', ['init', '--quiet', tree.root]);
});

afterEach(() => {
  tree.remove();
  rmSync(bin, { recursive: true, force: true });
});

function plant(...paths: string[]): void {
  for (const path of paths) tree.put(path, readFileSync(join(repoRoot, path)));
}

function lines(output: string): string[] {
  return output.split('\n').filter((line) => /^(?:ok|FAIL|skip) /.test(line));
}

describe('release-check', () => {
  it('prints one line for the failed check and runs none after it', () => {
    tree.put('leak.txt', ['-----BEGIN', 'PRIVATE KEY-----'].join(' '));
    execFileSync('git', ['-C', tree.root, 'add', '--all', '--force']);
    const { code, output } = tree.run(script);
    expect(code).toBe(1);
    expect(lines(output)).toEqual(['FAIL check:secrets']);
    expect(output).toContain('leak.txt');
  });

  it('prints the checks before the failed one, in order', () => {
    const { code, output } = tree.run(script);
    expect(code).toBe(1);
    expect(lines(output)).toEqual(['ok check:secrets', 'FAIL check:licenses']);
  });

  it.each(['universal-apple-darwin', 'x86_64-apple-darwin'])(
    'refuses the build target %s',
    (target) => {
      const { code, output } = tree.run(script, ['--target', target]);
      expect(code).toBe(1);
      expect(output).toContain(
        `--target ${target} is not supported, only aarch64-apple-darwin is built`,
      );
      expect(lines(output)).toEqual([]);
    },
  );

  it('says "not installed" for a missing tool and does not fail', () => {
    plant(...copied);
    const { code, output } = tree.run(script, ['--only', 'brew-style,actionlint'], { PATH: bin });
    expect(output).not.toContain('FAIL');
    expect(lines(output)).toEqual([
      'skip brew-style: not installed',
      'skip actionlint: not installed',
    ]);
    expect(code).toBe(0);
  });

  it.skipIf(process.platform === 'win32')(
    'hides every secret name from the tools it starts',
    () => {
      plant(...copied);
      const dump = join(bin, 'env.txt');
      writeFileSync(join(bin, 'brew'), `#!/bin/sh\nenv > '${dump}'\n`, { mode: 0o755 });
      const secrets = Object.fromEntries(names.map((name) => [name, 'value-of-the-test']));
      const { code, output } = tree.run(script, ['--only', 'brew-style'], {
        ...secrets,
        PATH: `${bin}:/usr/bin:/bin`,
      });
      expect(output).toContain('ok brew-style');
      expect(code).toBe(0);
      expect(existsSync(dump)).toBe(true);
      const seen = readFileSync(dump, 'utf8').split('\n');
      expect(seen.filter((line) => names.some((name) => line.startsWith(`${name}=`)))).toEqual([]);
      expect(seen).toContain('HOMEBREW_NO_AUTO_UPDATE=1');
    },
  );

  it('has no network tool, no push, no notarization and no identity but "-"', () => {
    for (const banned of [/\bcurl\b/, /\bgh\b/, /git push/, /notarytool/, /stapler/]) {
      expect(source).not.toMatch(banned);
    }
    expect(source).not.toMatch(/codesign[^\n]*(?:--sign|\s-s\s)/);
    expect(source).not.toMatch(/\bfetch\(|node:https?|node:net|node:dns/);
  });

  it('reads no secret and starts every program with a time limit', () => {
    expect(source).not.toMatch(/process\.env\.|process\.env\[/);
    for (const name of names) expect(source).not.toContain(name);
    expect(source.match(/spawnSync\(/g)).toHaveLength(1);
    expect(source).toMatch(/spawnSync\([^)]*\btimeout\b/s);
  });
});
