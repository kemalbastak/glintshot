import { readFileSync, readdirSync } from 'node:fs';
import { join, relative, resolve, sep } from 'node:path';
import { describe, expect, it } from 'vitest';

const repoRoot = resolve(import.meta.dirname, '..', '..');
const read = (path: string): string => readFileSync(join(repoRoot, path), 'utf8');
const oneLine = (text: string): string => text.replace(/\s+/g, ' ');
const PLUGIN = 'tauri-plugin-updater';
const SENTENCE = 'Glintshot only contacts GitHub to check for updates; you can turn this off';

function sources(dir: string, extension: string): Array<[string, string]> {
  return readdirSync(join(repoRoot, dir), { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile() && entry.name.endsWith(extension))
    .map((entry) => relative(repoRoot, join(entry.parentPath, entry.name)).split(sep).join('/'))
    .map((path) => [path, read(path)]);
}

const rustFiles = [...sources('src-tauri/src', '.rs'), ...sources('crates', '.rs')];
const naming = (pattern: RegExp): string[] =>
  rustFiles.filter(([, text]) => pattern.test(text)).map(([path]) => path);

describe('the updater configuration', () => {
  it('is absent from the committed app configuration', () => {
    const conf = JSON.parse(read('src-tauri/tauri.conf.json')) as {
      bundle?: Record<string, unknown>;
      plugins?: Record<string, unknown>;
    };
    expect(conf.plugins ?? {}).not.toHaveProperty('updater');
    expect(conf.bundle ?? {}).not.toHaveProperty('createUpdaterArtifacts');
  });

  it('allows http in the test harness only', () => {
    expect(naming(/dangerous_?(insecure|accept)/i)).toEqual(['src-tauri/src/updater.rs']);
    const text = read('src-tauri/src/updater.rs');
    expect(text.match(/dangerous/gi)).toHaveLength(1);
    expect(text).toMatch(
      /#\[cfg\(feature = "test-harness"\)\]\nfn allows_http\([^)]*\) -> bool \{\n[^}]*dangerousInsecureTransportProtocol[^}]*\}/,
    );
    const harness = /^default\s*=\s*\[([^\]]*)\]/m.exec(read('src-tauri/Cargo.toml'))?.[1] ?? '';
    expect(harness).not.toContain('test-harness');
  });

  it('is read and used by the updater files only', () => {
    const names = naming(/tauri_plugin_updater|\breqwest::/);
    expect(names).toContain('src-tauri/src/updater.rs');
    for (const path of names) {
      expect(path).toMatch(
        /^src-tauri\/(src\/updater(_transport)?|tests\/updater.*|src\/logging)\b/,
      );
    }
  });
});

describe('the start of the updater', () => {
  it('comes after the tray is ready', () => {
    const setup = read('src-tauri/src/setup.rs');
    const ready = setup.indexOf('tracing::info!("tray_ready")');
    expect(ready).toBeGreaterThan(0);
    expect(setup.indexOf('start_updater(&handle, &state, scheduler);')).toBeGreaterThan(ready);
  });
});

describe('a panic during an install', () => {
  it('unwinds in every profile, so that the app stays usable', () => {
    for (const path of [
      'Cargo.toml',
      'src-tauri/Cargo.toml',
      'crates/glintshot-core/Cargo.toml',
      'crates/glintshot-platform/Cargo.toml',
    ]) {
      expect(read(path), path).not.toMatch(/panic\s*=\s*["']abort/);
    }
  });
});

describe('the updater dependency', () => {
  it('is declared by the app crate only and by no page package', () => {
    expect(read('src-tauri/Cargo.toml')).toMatch(/^tauri-plugin-updater\s*=/m);
    for (const path of [
      'Cargo.toml',
      'crates/glintshot-core/Cargo.toml',
      'crates/glintshot-platform/Cargo.toml',
      'package.json',
    ]) {
      expect(read(path), path).not.toMatch(/plugin-updater/);
    }
  });

  it('is the only one that may bring an HTTP client', () => {
    const deny = oneLine(read('deny.toml'));
    expect(deny).toContain(`{ crate = "reqwest", wrappers = ["${PLUGIN}"] }`);
    for (const client of ['ureq', 'isahc', 'surf', 'attohttpc']) {
      expect(deny).toContain(`{ crate = "${client}" }`);
    }
  });
});

describe('the statements about the network', () => {
  it.each(['README.md', 'SECURITY.md'])('%s names the update check and how to end it', (path) => {
    const text = oneLine(read(path));
    expect(text).toContain(SENTENCE);
    expect(text).not.toMatch(/makes? (none|no network connections)|There is no updater/);
  });

  it('holds in the contribution guide and the manual row too', () => {
    expect(oneLine(read('CONTRIBUTING.md'))).not.toContain('makes no network connections');
    const row = /^\| Network .*$/m.exec(read('docs/performance.md'))?.[0] ?? '';
    expect(row).toContain('GitHub');
    expect(row).not.toContain('no outbound connection');
  });
});
