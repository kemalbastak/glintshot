import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

const repoRoot = resolve(import.meta.dirname, '..', '..');

let root: string;

beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), 'glintshot-fixture-'));
});

afterEach(() => {
  rmSync(root, { recursive: true, force: true });
});

function put(relative: string, content: string): void {
  const target = join(root, relative);
  mkdirSync(dirname(target), { recursive: true });
  writeFileSync(target, content);
}

function run(script: string): number {
  const result = spawnSync(process.execPath, [join(repoRoot, 'scripts', script), '--root', root], {
    encoding: 'utf8',
  });
  return result.status ?? -1;
}

const toolchain =
  '[toolchain]\nchannel = "1.100.1"\ncomponents = ["rustfmt", "clippy"]\nprofile = "minimal"\n';

function packageJson(overrides: Record<string, unknown> = {}): string {
  return JSON.stringify({
    packageManager: 'pnpm@10.6.2',
    engines: { node: '>=22.12' },
    devDependencies: { typescript: '~6.0.3' },
    ...overrides,
  });
}

const pinFiles: Record<string, string> = {
  'rust-toolchain.toml': toolchain,
  'package.json': packageJson(),
  '.node-version': '24\n',
  'src-tauri/tauri.conf.json': JSON.stringify({
    bundle: { macOS: { minimumSystemVersion: '13.0' } },
  }),
  'Cargo.lock': '# lock\n',
  'pnpm-lock.yaml': 'lockfileVersion: 9\n',
  'Cargo.toml': '[workspace]\nmembers = []\n',
};

function putPins(overrides: Record<string, string | null> = {}): void {
  for (const [name, content] of Object.entries({ ...pinFiles, ...overrides })) {
    if (content !== null) put(name, content);
  }
}

describe('check-toolchain-pins', () => {
  it('passes on a tree with all pins', () => {
    putPins();
    expect(run('check-toolchain-pins.mjs')).toBe(0);
  });

  it('fails when the rust channel pin changes', () => {
    putPins({ 'rust-toolchain.toml': toolchain.replace('1.100.1', '1.99.0') });
    expect(run('check-toolchain-pins.mjs')).not.toBe(0);
  });

  it('fails when the rust profile pin changes', () => {
    putPins({ 'rust-toolchain.toml': toolchain.replace('minimal', 'default') });
    expect(run('check-toolchain-pins.mjs')).not.toBe(0);
  });

  it('fails when a rust component is missing', () => {
    putPins({ 'rust-toolchain.toml': toolchain.replace('"rustfmt", ', '') });
    expect(run('check-toolchain-pins.mjs')).not.toBe(0);
  });

  it('fails when the packageManager pin changes', () => {
    putPins({ 'package.json': packageJson({ packageManager: 'pnpm@10.0.0' }) });
    expect(run('check-toolchain-pins.mjs')).not.toBe(0);
  });

  it('fails when the engines.node pin changes', () => {
    putPins({ 'package.json': packageJson({ engines: { node: '>=20' } }) });
    expect(run('check-toolchain-pins.mjs')).not.toBe(0);
  });

  it('fails when the node-version pin changes', () => {
    putPins({ '.node-version': '22\n' });
    expect(run('check-toolchain-pins.mjs')).not.toBe(0);
  });

  it('fails when the node-version pin is missing', () => {
    putPins({ '.node-version': null });
    expect(run('check-toolchain-pins.mjs')).not.toBe(0);
  });

  it('fails when typescript is not pinned to ~6.0.3', () => {
    putPins({ 'package.json': packageJson({ devDependencies: { typescript: '^7.0.0' } }) });
    expect(run('check-toolchain-pins.mjs')).not.toBe(0);
  });

  it('fails when minimumSystemVersion changes', () => {
    putPins({
      'src-tauri/tauri.conf.json': JSON.stringify({
        bundle: { macOS: { minimumSystemVersion: '12.0' } },
      }),
    });
    expect(run('check-toolchain-pins.mjs')).not.toBe(0);
  });

  it('fails when a lockfile is missing', () => {
    putPins({ 'Cargo.lock': null });
    expect(run('check-toolchain-pins.mjs')).not.toBe(0);
  });

  it('fails on a panic = "abort" profile in a workspace manifest', () => {
    putPins();
    put('crates/a/Cargo.toml', '[package]\nname = "a"\n\n[profile.release]\npanic = "abort"\n');
    expect(run('check-toolchain-pins.mjs')).not.toBe(0);
  });
});

describe('check-platform-cfg', () => {
  it('passes when cfg(target_os is confined to allowed files', () => {
    put('crates/glintshot-core/src/lib.rs', 'pub fn a() {}\n');
    put(
      'crates/glintshot-platform/src/capture/macos.rs',
      '#[cfg(target_os = "macos")]\nfn a() {}\n',
    );
    put('crates/glintshot-platform/src/lib.rs', '#[cfg(target_os = "macos")]\nmod m;\n');
    put('crates/glintshot-core/src/capture/mock.rs', '#[cfg(target_os = "macos")]\nfn a() {}\n');
    put('crates/glintshot-core/src/capture/macos.rs', '#[cfg(target_os = "macos")]\nfn a() {}\n');
    put(
      'crates/glintshot-core/src/capture/windows.rs',
      '#[cfg(target_os = "windows")]\nfn a() {}\n',
    );
    put('src-tauri/src/platform/mod.rs', '#[cfg(target_os = "macos")]\nmod m;\n');
    expect(run('check-platform-cfg.mjs')).toBe(0);
  });

  it('fails on cfg(target_os in a plain foo.rs', () => {
    put('crates/glintshot-core/src/foo.rs', '#[cfg(target_os = "macos")]\nfn a() {}\n');
    expect(run('check-platform-cfg.mjs')).not.toBe(0);
  });
});

describe('check-silent', () => {
  it('passes on clean sources and tolerates tests', () => {
    put('crates/glintshot-core/src/lib.rs', 'pub fn a() -> Result<(), ()> { Ok(()) }\n');
    put('crates/glintshot-core/tests/t.rs', 'fn t() { let _ = 1; }\n');
    put('src/a.ts', 'try { f(); } catch (e) { g(e); }\n');
    expect(run('check-silent.mjs')).toBe(0);
  });

  it('ignores let _ = after the #[cfg(test)] module marker', () => {
    put(
      'crates/glintshot-core/src/lib.rs',
      'pub fn a() {}\n#[cfg(test)]\nmod tests { fn t() { let _ = 1; } }\n',
    );
    expect(run('check-silent.mjs')).toBe(0);
  });

  it('fails on let _ = in a .rs file', () => {
    put('crates/glintshot-core/src/lib.rs', 'fn a() { let _ = f(); }\n');
    expect(run('check-silent.mjs')).not.toBe(0);
  });

  it('fails on .ok(); in a .rs file', () => {
    put('src-tauri/src/lib.rs', 'fn a() { f().ok(); }\n');
    expect(run('check-silent.mjs')).not.toBe(0);
  });

  it('fails on an empty catch block in a .ts file', () => {
    put('src/a.ts', 'try { f(); } catch {}\n');
    expect(run('check-silent.mjs')).not.toBe(0);
  });

  it('fails on catch (_) {} in a .ts file', () => {
    put('src/a.ts', 'try { f(); } catch (_) {}\n');
    expect(run('check-silent.mjs')).not.toBe(0);
  });
});

describe('check-core-deps', () => {
  function putWorkspace(coreDeps: string): void {
    put('Cargo.toml', '[workspace]\nmembers = ["crates/glintshot-core"]\nresolver = "3"\n');
    put(
      'crates/glintshot-core/Cargo.toml',
      `[package]\nname = "glintshot-core"\nversion = "0.1.0"\nedition = "2024"\n\n[dependencies]\n${coreDeps}`,
    );
    put('crates/glintshot-core/src/lib.rs', '');
    put(
      'stubs/tauri/Cargo.toml',
      '[package]\nname = "tauri"\nversion = "0.0.1"\nedition = "2024"\n',
    );
    put('stubs/tauri/src/lib.rs', '');
  }

  it('passes when core has no forbidden dependency', () => {
    putWorkspace('');
    expect(run('check-core-deps.mjs')).toBe(0);
  });

  it('fails when a tauri dependency is planted in the core manifest', () => {
    putWorkspace('tauri = { path = "../../stubs/tauri" }\n');
    expect(run('check-core-deps.mjs')).not.toBe(0);
  });
});
