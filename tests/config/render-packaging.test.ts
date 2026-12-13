// @vitest-environment node
import { createHash } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { ScriptTree } from '../setup/script-tree';

const script = 'render-packaging.mjs';
const dmg = 'Glintshot 0.3.0_universal.dmg';
const exe = 'Glintshot_0.3.0_x64-setup.exe';
const cask = 'packaging/homebrew/glintshot.rb.template';
const installer = 'packaging/winget/installer.yaml.template';
const download = 'https://github.com/@OWNER@/@REPO@/releases/download';

const templates: Record<string, string> = {
  [cask]: [
    'cask "glintshot" do',
    '  version "@VERSION@"',
    '  sha256 "@SHA256@"',
    `  url "${download}/v#{version}/Glintshot%20#{version}_universal.dmg"`,
    '  homepage "https://github.com/@OWNER@/@REPO@"',
    '  zap trash: ["~/Library/Application Support/app.glintshot.Glintshot"]',
    'end',
    '',
  ].join('\n'),
  'packaging/winget/version.yaml.template': [
    'PackageIdentifier: Glintshot.Glintshot',
    'PackageVersion: @VERSION@',
    'DefaultLocale: en-US',
    'ManifestType: version',
    'ManifestVersion: 1.12.0',
    '',
  ].join('\n'),
  'packaging/winget/defaultLocale.en-US.yaml.template': [
    'PackageIdentifier: Glintshot.Glintshot',
    'PackageVersion: @VERSION@',
    'PackageLocale: en-US',
    'Publisher: Glintshot',
    'PackageName: Glintshot',
    'License: @LICENSE@',
    'ShortDescription: Screenshots',
    'ManifestType: defaultLocale',
    'ManifestVersion: 1.12.0',
    '',
  ].join('\n'),
  [installer]: [
    'PackageIdentifier: Glintshot.Glintshot',
    'PackageVersion: @VERSION@',
    'InstallerType: nullsoft',
    'Installers:',
    '- Architecture: x64',
    `  InstallerUrl: ${download}/v@VERSION@/Glintshot_@VERSION@_x64-setup.exe`,
    '  InstallerSha256: @SHA256@',
    'ManifestType: installer',
    'ManifestVersion: 1.12.0',
    '',
  ].join('\n'),
};

const sha256 = (text: string): string => createHash('sha256').update(text).digest('hex');

let tree: ScriptTree;

beforeEach(() => {
  tree = new ScriptTree();
  for (const [path, text] of Object.entries(templates)) tree.put(path, text);
  tree.put('src-tauri/tauri.conf.json', '{"identifier":"app.glintshot.Glintshot"}');
  decideLicence('MIT', 'MIT');
  tree.put(dmg, 'dmg bytes');
  tree.put(exe, 'exe bytes');
});

afterEach(() => {
  tree.remove();
});

function decideLicence(npm: string | undefined, cargo: string | undefined): void {
  tree.put('package.json', JSON.stringify({ license: npm }));
  const line = cargo === undefined ? '' : `license = "${cargo}"\n`;
  tree.put('Cargo.toml', `[workspace.package]\nversion = "0.3.0"\n${line}`);
}

function run(overrides: Record<string, string | null> = {}): ReturnType<ScriptTree['run']> {
  const options: Record<string, string | null> = {
    dmg: tree.path(dmg),
    exe: tree.path(exe),
    version: '0.3.0',
    owner: 'owner',
    repo: 'repo',
    out: tree.path('out'),
    ...overrides,
  };
  return tree.run(
    script,
    Object.entries(options).flatMap(([name, value]) =>
      value === null ? [] : [`--${name}`, value],
    ),
  );
}

const output = (path: string): string => readFileSync(tree.path(`out/${path}`), 'utf8');

describe('render-packaging', () => {
  it('fills the cask and the winget set from the files it is given', () => {
    expect(run()).toMatchObject({ code: 0 });
    const ruby = output('homebrew/glintshot.rb');
    expect(ruby).toContain(`sha256 "${sha256('dmg bytes')}"`);
    expect(ruby).toContain('version "0.3.0"');
    const winget = [
      'Glintshot.Glintshot.yaml',
      'Glintshot.Glintshot.locale.en-US.yaml',
      'Glintshot.Glintshot.installer.yaml',
    ].map((name) => output(`winget/${name}`));
    expect(winget[1]).toContain('License: MIT');
    expect(winget[2]).toContain(`InstallerSha256: ${sha256('exe bytes')}`);
    expect(winget[2]).toContain(`https://github.com/owner/repo/releases/download/v0.3.0/${exe}`);
    expect([ruby, ...winget].join('')).not.toMatch(/@\w+@/);
    for (const line of winget.join('').split('\n')) expect(line.length).toBeLessThanOrEqual(100);
  });

  it('renders the cask alone without a licence decision', () => {
    decideLicence(undefined, undefined);
    expect(run({ exe: null })).toMatchObject({ code: 0 });
    expect(output('homebrew/glintshot.rb')).toContain(sha256('dmg bytes'));
    expect(existsSync(tree.path('out/winget'))).toBe(false);
  });

  it.each([
    ['no licence at all', undefined, undefined, 'licence not decided'],
    ['a licence in one place only', 'MIT', undefined, 'licence not decided'],
    ['a package that is marked as unlicensed', 'UNLICENSED', 'UNLICENSED', 'licence not decided'],
    ['two licences', 'MIT', 'GPL-3.0-only', 'different licences'],
  ])('refuses winget with %s and writes nothing', (_, npm, cargo, message) => {
    decideLicence(npm, cargo);
    const result = run();
    expect(result.code).toBe(1);
    expect(result.output).toContain(message);
    expect(existsSync(tree.path('out'))).toBe(false);
  });

  it.each([
    ['a token it does not know', cask, '  desc "@DESC@"', '@DESC@'],
    ['a hash of its own', cask, `  sha256 "${'0'.repeat(64)}"`, 'hash'],
    ['another download', installer, `# ${download}/v0.1.0/Other.exe`, 'Other.exe'],
    ['a tab', installer, '\tScope: user', 'tab'],
  ])('refuses a template with %s and writes nothing', (_, path, line, message) => {
    tree.put(path, `${templates[path]}${line}\n`);
    const result = run();
    expect(result.code).toBe(1);
    expect(result.output).toContain(path.split('/').at(-1));
    expect(result.output).toContain(message);
    expect(existsSync(tree.path('out'))).toBe(false);
  });

  it.each([
    ['the hash', cask, '  sha256 "@SHA256@"\n', 'hash'],
    ['the data folder of the app', cask, 'app.glintshot.Glintshot', 'data folder'],
    ['the download', cask, /.*releases.*\n/, 'download'],
    ['a required key', installer, 'ManifestType: installer\n', 'ManifestType'],
  ])('refuses a template without %s', (_, path, part, message) => {
    tree.put(path, (templates[path] as string).replace(part, ''));
    const result = run();
    expect(result.code).toBe(1);
    expect(result.output).toContain(message);
  });

  it.each([
    [{ version: '0.3' }, '0.3'],
    [{ owner: 'a/b' }, 'a/b'],
    [{ dmg: null, exe: null }, '--dmg'],
    [{ dmg: 'missing.dmg' }, 'missing.dmg'],
  ])('refuses the options %o', (overrides, message) => {
    const result = run(overrides);
    expect(result.code).toBe(1);
    expect(result.output).toContain(message);
    expect(result.output).not.toContain('    at ');
  });
});
