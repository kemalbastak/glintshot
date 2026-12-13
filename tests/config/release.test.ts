// @vitest-environment node
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { ScriptTree } from '../setup/script-tree';

const repoRoot = resolve(import.meta.dirname, '..', '..');
const read = (path: string): string => readFileSync(join(repoRoot, path), 'utf8');
const readJson = (path: string): Json => JSON.parse(read(path)) as Json;

type Json = { [key: string]: Json } | Json[] | string | number | boolean | null;
interface Config {
  productName: string;
  identifier: string;
  bundle: Record<string, unknown> & {
    publisher?: string;
    macOS?: Record<string, unknown>;
    windows?: { nsis?: Record<string, unknown> } & Record<string, unknown>;
  };
  plugins?: { updater?: Record<string, unknown> };
}

const overlay = readJson('src-tauri/tauri.release.conf.json') as unknown as Config;
const committed = readJson('src-tauri/tauri.conf.json') as unknown as Config;

function keyNames(value: Json): string[] {
  if (Array.isArray(value)) return value.flatMap(keyNames);
  if (value === null || typeof value !== 'object') return [];
  return Object.entries(value).flatMap(([key, inner]) => [key, ...keyNames(inner)]);
}

const plistKeys = (text: string): string[] =>
  [...text.matchAll(/<key>([^<]*)<\/key>/g)].map((match) => match[1] as string);
const ALLOWED_ENTITLEMENTS: string[] = [];
const FORBIDDEN_ENTITLEMENTS = [
  'com.apple.security.get-task-allow',
  'com.apple.security.cs.disable-library-validation',
  'com.apple.security.network.server',
  'com.apple.security.device.camera',
  'com.apple.security.device.audio-input',
  'com.apple.security.device.microphone',
];

const isPublicKey = (text: string): boolean =>
  /^untrusted comment: (?:minisign|rsign) public key/.test(
    Buffer.from(text, 'base64').toString('latin1'),
  );
const isUpdateAddress = (text: string): boolean =>
  /^https:\/\/github\.com\/[\w-]+\/[\w.-]+\/releases\/latest\/download\/latest\.json$/.test(text);

function sentences(text: string): string[] {
  return text
    .replace(/`[^`]*`/g, '')
    .split(/(?<=[.!?])\s+|\n{2,}/)
    .map((sentence) => sentence.replace(/\s+/g, ' ').trim())
    .filter(Boolean);
}

describe('the release overlay', () => {
  it('turns on the updater files, the installers and the hardened runtime and nothing else', () => {
    expect(overlay.bundle).toEqual({
      targets: ['app', 'dmg', 'nsis'],
      createUpdaterArtifacts: true,
      publisher: 'Glintshot',
      macOS: {
        entitlements: 'entitlements.plist',
        hardenedRuntime: true,
        minimumSystemVersion: '13.0',
      },
      windows: {
        allowDowngrades: false,
        webviewInstallMode: { type: 'downloadBootstrapper', silent: true },
        nsis: { installMode: 'currentUser' },
      },
    });
  });

  it('asks for a signed version and has no key and no address, or those of the owner', () => {
    const { pubkey, endpoints, ...fixed } = overlay.plugins?.updater ?? {};
    expect(fixed).toEqual({ requireSignedVersion: true, windows: { installMode: 'passive' } });
    expect(pubkey === '' || isPublicKey(String(pubkey))).toBe(true);
    const addresses = endpoints as string[];
    expect(addresses.length).toBeLessThanOrEqual(1);
    expect(addresses.filter((address) => !isUpdateAddress(address))).toEqual([]);
  });

  it('would refuse a secret key and an address that is not the one of a GitHub release', () => {
    const encoded = (kind: string): string =>
      Buffer.from(`untrusted comment: minisign ${kind} key: A\nR`).toString('base64');
    expect([encoded('public'), encoded('secret'), 'abc'].map(isPublicKey)).toEqual([
      true,
      false,
      false,
    ]);
    const path = 'owner/repo/releases/latest/download/latest.json';
    expect(
      [
        `https://github.com/${path}`,
        `http://github.com/${path}`,
        `https://github.com.evil.test/${path}`,
        `https://github.com/${path}?v={{current_version}}`,
      ].map(isUpdateAddress),
    ).toEqual([true, false, false, false]);
  });

  it.each([
    'signCommand',
    'certificateThumbprint',
    'template',
    'installerHooks',
    'beforeBundleCommand',
  ])('has no %s, here or in the committed configuration', (key) => {
    expect(keyNames(overlay as unknown as Json)).not.toContain(key);
    expect(keyNames(committed as unknown as Json)).not.toContain(key);
  });

  it('leaves the ad-hoc signing and the local targets of the committed configuration alone', () => {
    expect(committed.bundle.macOS?.signingIdentity).toBe('-');
    expect(committed.bundle.macOS).not.toHaveProperty('entitlements');
    expect(committed.bundle.targets).not.toContain('nsis');
  });
});

describe('entitlements.plist', () => {
  const plist = read('src-tauri/entitlements.plist');

  it('is a dictionary without any entitlement', () => {
    expect(plist).toMatch(/^<\?xml version="1\.0" encoding="UTF-8"\?>\n<!DOCTYPE plist /);
    expect(plist).toMatch(/<plist version="1\.0">\s*<dict\s*\/>\s*<\/plist>\s*$/);
    expect(plistKeys(plist)).toEqual(ALLOWED_ENTITLEMENTS);
  });

  it.each(FORBIDDEN_ENTITLEMENTS)('may never allow %s, and a planted one is seen', (key) => {
    expect(ALLOWED_ENTITLEMENTS).not.toContain(key);
    const planted = plist.replace(/<dict\s*\/>/, `<dict><key>${key}</key><true/></dict>`);
    expect(plistKeys(planted)).toEqual([key]);
  });
});

describe('the packaging templates', () => {
  let tree: ScriptTree;
  const templates = readdirSync(join(repoRoot, 'packaging'), {
    recursive: true,
    withFileTypes: true,
  })
    .filter((entry) => entry.isFile())
    .map((entry) => join(entry.parentPath, entry.name).slice(repoRoot.length + 1));

  beforeEach(() => {
    tree = new ScriptTree();
    for (const path of templates) tree.put(path, read(path));
    tree.put('src-tauri/tauri.conf.json', read('src-tauri/tauri.conf.json'));
    tree.put('package.json', JSON.stringify({ license: 'MIT' }));
    tree.put('Cargo.toml', '[workspace.package]\nlicense = "MIT"\n');
    tree.put('Glintshot_0.3.0_universal.dmg', 'dmg bytes');
    tree.put('Glintshot_0.3.0_x64-setup.exe', 'exe bytes');
  });

  afterEach(() => {
    tree.remove();
  });

  function render(): Record<string, string> {
    const { code, output } = tree.run('render-packaging.mjs', [
      ...['--version', '0.3.0', '--owner', 'owner', '--repo', 'glintshot'],
      ...['--dmg', tree.path('Glintshot_0.3.0_universal.dmg')],
      ...['--exe', tree.path('Glintshot_0.3.0_x64-setup.exe')],
      ...['--out', tree.path('out')],
    ]);
    expect({ code, output }).toMatchObject({ code: 0 });
    const files = readdirSync(tree.path('out'), { recursive: true, withFileTypes: true });
    return Object.fromEntries(
      files
        .filter((entry) => entry.isFile())
        .map((entry) => {
          const path = join(entry.parentPath, entry.name);
          return [entry.name, readFileSync(path, 'utf8')];
        }),
    );
  }

  it('commit no hash and no tab', () => {
    for (const path of templates) {
      const text = read(path);
      expect(text, path).not.toMatch(/\b[0-9a-f]{64}\b/i);
      expect(text, path).not.toContain('\t');
    }
  });

  it('render with the three files of winget and the cask, no token left and no long winget line', () => {
    const files = render();
    expect(Object.keys(files).sort()).toEqual([
      'Glintshot.Glintshot.installer.yaml',
      'Glintshot.Glintshot.locale.en-US.yaml',
      'Glintshot.Glintshot.yaml',
      'glintshot.rb',
    ]);
    for (const [name, text] of Object.entries(files)) {
      expect(text, name).not.toMatch(/@[A-Z0-9_]+@/);
      expect(text, name).not.toContain('\t');
      if (name.endsWith('.yaml')) {
        expect(
          text.split('\n').filter((line) => line.length > 100),
          name,
        ).toEqual([]);
      }
    }
  });

  it('give winget the publisher and the name of the installer and the cask its folders', () => {
    const files = render();
    const locale = files['Glintshot.Glintshot.locale.en-US.yaml'] as string;
    expect(locale).toContain(`Publisher: ${overlay.bundle.publisher}\n`);
    expect(locale).toContain(`PackageName: ${committed.productName}\n`);
    expect(files['Glintshot.Glintshot.yaml']).toContain('PackageIdentifier: Glintshot.Glintshot\n');
    const installer = files['Glintshot.Glintshot.installer.yaml'] as string;
    for (const line of [
      'InstallerType: nullsoft',
      'Scope: user',
      'MinimumOSVersion: 10.0.19044.0',
      '- Architecture: x64',
      'ManifestVersion: 1.12.0',
    ]) {
      expect(installer).toContain(line);
    }
    const cask = files['glintshot.rb'] as string;
    for (const line of [
      'depends_on macos: ">= :ventura"',
      'auto_updates true',
      `app "${committed.productName}.app"`,
      `"~/Library/Application Support/${committed.identifier}"`,
      `"~/Library/Preferences/${committed.identifier}.plist"`,
    ]) {
      expect(cask).toContain(line);
    }
  });

  it('give winget files that a YAML parser reads, with the installer at its whole address', () => {
    const files = render();
    const parsed = (name: string): Json => {
      const program = 'puts JSON.generate(YAML.safe_load(STDIN.read))';
      const result = spawnSync('ruby', ['-ryaml', '-rjson', '-e', program], {
        encoding: 'utf8',
        input: files[name],
      });
      expect(result.status, result.stderr).toBe(0);
      return JSON.parse(result.stdout) as Json;
    };
    expect(parsed('Glintshot.Glintshot.installer.yaml')).toEqual({
      PackageIdentifier: 'Glintshot.Glintshot',
      PackageVersion: '0.3.0',
      MinimumOSVersion: '10.0.19044.0',
      InstallerType: 'nullsoft',
      Scope: 'user',
      Installers: [
        {
          Architecture: 'x64',
          InstallerUrl:
            'https://github.com/owner/glintshot/releases/download/v0.3.0/Glintshot_0.3.0_x64-setup.exe',
          InstallerSha256: createHash('sha256').update('exe bytes').digest('hex'),
        },
      ],
      ManifestType: 'installer',
      ManifestVersion: '1.12.0',
    });
    expect(parsed('Glintshot.Glintshot.locale.en-US.yaml')).toMatchObject({
      PackageLocale: 'en-US',
      License: 'MIT',
      ManifestType: 'defaultLocale',
    });
    expect(parsed('Glintshot.Glintshot.yaml')).toMatchObject({
      DefaultLocale: 'en-US',
      ManifestType: 'version',
    });
  });

  it('give a cask that Ruby accepts', () => {
    const cask = render()['glintshot.rb'] as string;
    writeFileSync(tree.path('cask.rb'), cask);
    const result = spawnSync('ruby', ['-c', tree.path('cask.rb')], { encoding: 'utf8' });
    expect(result.error).toBeUndefined();
    expect(result.status, result.stderr).toBe(0);
  });
});

describe('the committed release files', () => {
  const files = [
    'src-tauri/tauri.release.conf.json',
    'src-tauri/entitlements.plist',
    'docs/release/OWNER-STEPS.md',
    'docs/release/RELEASE-NOTES-0.3.0.md',
    ...readdirSync(join(repoRoot, 'packaging'), { recursive: true, withFileTypes: true })
      .filter((entry) => entry.isFile())
      .map((entry) => join(entry.parentPath, entry.name).slice(repoRoot.length + 1)),
  ];

  it('hold no thumbprint, no password and no private key', () => {
    for (const path of files) {
      const text = read(path);
      expect(text, path).not.toMatch(/\b[0-9a-f]{40}\b/i);
      expect(text, path).not.toMatch(/password["']?\s*[:=]\s*["']?[^\s"'<@$`]/i);
      expect(text, path).not.toMatch(/-{5}BEGIN /);
    }
  });
});

describe('OWNER-STEPS.md', () => {
  const text = read('docs/release/OWNER-STEPS.md');
  const names = [...read('scripts/release-names.mjs').matchAll(/^\s+'([A-Z0-9_]+)',$/gm)].map(
    (match) => match[1] as string,
  );
  const vendor = /^(?:TAURI|APPLE|SIGNPATH|AZURE|HOMEBREW|WINGET)_[A-Z0-9_]+$/;

  it('has a heading for every step OS-1 to OS-14', () => {
    for (let step = 1; step <= 14; step += 1) {
      expect(text, `OS-${step}`).toMatch(new RegExp(`^##+ OS-${step}\\b`, 'm'));
    }
  });

  it('names exactly the secrets and variables of release-names.mjs', () => {
    expect(names).toHaveLength(23);
    const named = new Set(
      [...text.matchAll(/`([A-Z][A-Z0-9_]+)`/g)]
        .map((match) => match[1] as string)
        .filter((name) => vendor.test(name)),
    );
    expect([...named].sort()).toEqual([...names].sort());
  });

  it('recommends OS-12 before the first key is stored', () => {
    expect(text.replace(/\s+/g, ' ')).toContain(
      'OS-12 is recommended before the first key is stored',
    );
  });
});

describe('RELEASE-NOTES-0.3.0.md', () => {
  const text = read('docs/release/RELEASE-NOTES-0.3.0.md');
  const marker = '<!-- checksums -->';

  it('has the sections of the requirement', () => {
    for (const heading of [
      'What is new',
      'How to install',
      'Updates and privacy',
      'Upgrading from 0.2.0',
      'What was verified',
      'Known limitations',
      'Checksums',
    ]) {
      expect(text, heading).toMatch(new RegExp(`^## ${heading}$`, 'm'));
    }
    expect(text).toContain('0.2.0 has no updater: install 0.3.0 by hand once');
  });

  it('names the changes a user will notice', () => {
    for (const phrase of [
      'curved',
      'mosaic intensity',
      '<data>/updates/',
      'SmartScreen',
      'crashed install',
    ]) {
      expect(text, phrase).toContain(phrase);
    }
  });

  it('names every limitation that targets 0.3', () => {
    const limitations = read('docs/known-limitations.md');
    const ids = [...limitations.matchAll(/^### (\S+) — [^\n]*\n\nTarget: v?0\.3\b/gm)].map(
      (match) => match[1] as string,
    );
    expect(ids.length).toBeGreaterThan(0);
    for (const id of ids) expect(text, id).toContain(id);
  });

  it('claims no Windows verification and keeps one placeholder', () => {
    const claims = sentences(text).filter(
      (sentence) =>
        /windows/i.test(sentence) &&
        /verified/i.test(sentence) &&
        !/\b(?:not|never|no|un-?verified|pending)\b/i.test(sentence),
    );
    expect(claims).toEqual([]);
    expect(text.match(marker)).toHaveLength(1);
    expect(text.replace(marker, '')).not.toMatch(
      /<!--|@[A-Z0-9_]+@|<(?!data>)[a-z][\w-]*>|\bTODO\b|\bTBD\b/,
    );
  });
});
