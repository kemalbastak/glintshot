// @vitest-environment node
import { readFileSync } from 'node:fs';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { ScriptTree, type ScriptRun } from '../setup/script-tree';

const script = 'release-preflight.mjs';
const repository = 'https://github.com/owner/glintshot';
const overlay = 'src-tauri/tauri.release.conf.json';
const endpoint = `${repository}/releases/latest/download/latest.json`;

const updaterKey = ['TAURI_SIGNING_PRIVATE_KEY', 'TAURI_SIGNING_PRIVATE_KEY_PASSWORD'];
const appleCertificate = [
  'APPLE_CERTIFICATE',
  'APPLE_CERTIFICATE_PASSWORD',
  'APPLE_SIGNING_IDENTITY',
  'APPLE_TEAM_ID',
];
const required = [...updaterKey, ...appleCertificate];
const apiKey = ['APPLE_API_ISSUER', 'APPLE_API_KEY', 'APPLE_API_PRIVATE_KEY'];
const appleId = ['APPLE_ID', 'APPLE_PASSWORD'];
const signPath = [
  'SIGNPATH_API_TOKEN',
  'SIGNPATH_ORGANIZATION_ID',
  'SIGNPATH_PROJECT_SLUG',
  'SIGNPATH_SIGNING_POLICY_SLUG',
];
const azure = [
  'AZURE_TENANT_ID',
  'AZURE_CLIENT_ID',
  'AZURE_CLIENT_SECRET',
  'AZURE_TRUSTED_SIGNING_ENDPOINT',
  'AZURE_TRUSTED_SIGNING_ACCOUNT',
  'AZURE_TRUSTED_SIGNING_PROFILE',
];

let tree: ScriptTree;

function putOverlay(updater: { pubkey: string; endpoints: string[] }): void {
  tree.put(overlay, JSON.stringify({ plugins: { updater } }));
}

beforeEach(() => {
  tree = new ScriptTree();
  tree.put('LICENSE', 'text');
  tree.put('package.json', JSON.stringify({ version: '0.3.0' }));
  tree.put('Cargo.toml', '[workspace]\n[workspace.package]\nversion = "0.3.0"\n[profile.dev]\n');
  tree.put('src-tauri/tauri.conf.json', JSON.stringify({ version: '0.3.0' }));
  putOverlay({ pubkey: 'key', endpoints: [endpoint] });
  tree.put('src-tauri/src/links.rs', `pub const REPOSITORY: Option<&str> = Some("${repository}");`);
  tree.put('docs/release/RELEASE-NOTES-0.3.0.md', '# notes');
});

afterEach(() => {
  tree.remove();
});

function preflight(
  names: string[],
  env: Record<string, string> = {},
): ScriptRun & { outputs: string } {
  tree.put('outputs', '');
  const run = tree.run(script, [], {
    DRY_RUN: 'false',
    GITHUB_REPOSITORY: 'owner/glintshot',
    GITHUB_REF_TYPE: 'tag',
    GITHUB_REF_NAME: 'v0.3.0',
    GITHUB_OUTPUT: tree.path('outputs'),
    ...Object.fromEntries(names.map((name) => [`HAS_${name}`, 'true'])),
    ...env,
  });
  return { ...run, outputs: readFileSync(tree.path('outputs'), 'utf8') };
}

describe('release-preflight for a release', () => {
  it.each([
    ['an API key and no Windows provider', [...required, ...apiKey], 'apple', 'none'],
    ['an Apple ID and SignPath', [...required, ...appleId, ...signPath], 'apple', 'signpath'],
    ['Azure', [...required, ...apiKey, ...azure], 'apple', 'azure'],
    [
      'both Windows providers',
      [...required, ...apiKey, ...azure, ...signPath],
      'apple',
      'signpath',
    ],
    ['the updater key only', updaterKey, 'none', 'none'],
    ['no Apple signing and Azure', [...updaterKey, ...azure], 'none', 'azure'],
  ])('passes with %s and tells the later jobs what to do', (_, names, macos, windows) => {
    const { code, output, outputs } = preflight(names);
    expect({ code, output }).toEqual({
      code: 0,
      output: 'release-preflight: 0.3.0 can be released\n',
    });
    expect(outputs).toBe(`version=0.3.0\nmacos_signing=${macos}\nwindows_signing=${windows}\n`);
  });

  it('lists every missing name and gives the later jobs nothing', () => {
    const { code, output, outputs } = preflight([], { HAS_APPLE_CERTIFICATE: 'false' });
    expect(code).toBe(1);
    for (const name of updaterKey) expect(output).toContain(`${name} is not set`);
    expect(output).not.toContain('APPLE_');
    expect(outputs).toBe('');
  });

  it.each([
    ['a certificate without notary credentials', appleCertificate, apiKey],
    ['notary credentials without a certificate', apiKey, appleCertificate],
    ['a certificate without its team', [...required.slice(0, -1), ...appleId], ['APPLE_TEAM_ID']],
  ])('refuses half configured Apple signing, %s', (_, names, missing) => {
    const { code, output, outputs } = preflight([...updaterKey, ...names]);
    expect(code).toBe(1);
    for (const name of missing) expect(output).toContain(`${name} is not set`);
    expect(outputs).toBe('');
  });

  it.each([
    ['SignPath', signPath],
    ['Azure', azure],
  ])('refuses a half configured %s, which would ship an unsigned installer', (_, names) => {
    const { code, output } = preflight([...required, ...apiKey, ...names.slice(1)]);
    expect(code).toBe(1);
    expect(output).toContain(`${names[0]} is not set`);
    expect(output).not.toContain(`${names[1]} is not set`);
  });

  it.each<[string, string, () => void, Record<string, string>]>([
    ['a missing licence', 'LICENSE', () => tree.put('LICENSE', ''), {}],
    ['an empty updater key', 'pubkey', () => putOverlay({ pubkey: '', endpoints: [endpoint] }), {}],
    ['no endpoint', 'endpoints', () => putOverlay({ pubkey: 'key', endpoints: [] }), {}],
    [
      'the endpoint of another repository',
      'endpoints',
      () => putOverlay({ pubkey: 'key', endpoints: [endpoint.replace('owner', 'other')] }),
      {},
    ],
    [
      'no repository address in the app',
      'REPOSITORY',
      () => tree.put('src-tauri/src/links.rs', 'pub const REPOSITORY: Option<&str> = None;'),
      {},
    ],
    [
      'another version in package.json',
      'package.json has 0.2.0',
      () => tree.put('package.json', JSON.stringify({ version: '0.2.0' })),
      {},
    ],
    [
      'another version in Cargo.toml',
      'Cargo.toml has 0.2.0',
      () => tree.put('Cargo.toml', '[workspace.package]\nversion = "0.2.0"\n'),
      {},
    ],
    [
      'no release notes of this version',
      'RELEASE-NOTES-0.3.0.md',
      () => tree.put('docs/release/RELEASE-NOTES-0.3.0.md', ' \n'),
      {},
    ],
    ['another tag', 'the tag v0.2.0 is not v0.3.0', () => {}, { GITHUB_REF_NAME: 'v0.2.0' }],
    [
      'a branch with the name of the tag',
      'needs a tag',
      () => {},
      { GITHUB_REF_TYPE: 'branch', GITHUB_REF_NAME: 'v0.3.0' },
    ],
  ])('refuses %s', (_, message, change, env) => {
    change();
    const { code, output, outputs } = preflight([...required, ...apiKey], env);
    expect(code).toBe(1);
    expect(output).toContain(message);
    expect(outputs).toBe('');
  });
});

describe('release-preflight in a dry run', () => {
  it('reports what is missing on a branch, passes and signs nothing', () => {
    putOverlay({ pubkey: '', endpoints: [] });
    const { code, output, outputs } = preflight(signPath, {
      DRY_RUN: 'true',
      GITHUB_REF_TYPE: 'branch',
      GITHUB_REF_NAME: 'main',
    });
    expect(code).toBe(0);
    expect(output).toContain('TAURI_SIGNING_PRIVATE_KEY is not set');
    expect(output).toContain('pubkey');
    expect(output).not.toContain('tag');
    expect(outputs).toBe('version=0.3.0\nmacos_signing=none\nwindows_signing=none\n');
  });
});

describe('release-preflight and a value', () => {
  it('never prints it, not even if the workflow passes it by mistake', () => {
    const value = ['not', 'a', 'flag'].join('-');
    const { code, output } = preflight([...required, ...apiKey], { HAS_APPLE_CERTIFICATE: value });
    expect(code).toBe(1);
    expect(output).toContain('APPLE_CERTIFICATE is not set');
    expect(output).not.toContain(value);
  });
});
