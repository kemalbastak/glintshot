import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const repoRoot = resolve(import.meta.dirname, '..', '..');
const read = (file: string): string => readFileSync(resolve(repoRoot, file), 'utf8');

const workspaceCrates = ['glintshot-app', 'glintshot-core', 'glintshot-platform'];

function workspaceVersion(): string {
  const section = /\[workspace\.package\]([\s\S]*?)(?:\n\[|$)/.exec(read('Cargo.toml'))?.[1] ?? '';
  return /^version = "([^"]+)"$/m.exec(section)?.[1] ?? '';
}

function lockVersions(): Record<string, string> {
  const versions: Record<string, string> = {};
  for (const block of read('Cargo.lock').split('\n[[package]]\n')) {
    const name = /^name = "([^"]+)"$/m.exec(block)?.[1];
    const version = /^version = "([^"]+)"$/m.exec(block)?.[1];
    if (name && version && workspaceCrates.includes(name)) versions[name] = version;
  }
  return versions;
}

describe('the version of the app', () => {
  const version = workspaceVersion();

  it('is the one of this milestone', () => {
    expect(version).toBe('0.2.0');
  });

  it('is the same in every file that carries it', () => {
    const packageJson = JSON.parse(read('package.json')) as { version: string };
    const tauriConf = JSON.parse(read('src-tauri/tauri.conf.json')) as { version: string };
    expect(packageJson.version).toBe(version);
    expect(tauriConf.version).toBe(version);
  });

  it('is used by every workspace crate and by the lock file', () => {
    for (const crate of workspaceCrates.filter((name) => name !== 'glintshot-app')) {
      expect(read(`crates/${crate}/Cargo.toml`)).toMatch(/^version\.workspace = true$/m);
    }
    expect(read('src-tauri/Cargo.toml')).toMatch(/^version\.workspace = true$/m);
    expect(lockVersions()).toEqual({
      'glintshot-app': version,
      'glintshot-core': version,
      'glintshot-platform': version,
    });
  });
});
