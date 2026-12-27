// @vitest-environment node
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { ScriptTree } from '../setup/script-tree';
import { brokenRules, hasKey, releaseRules, trustedCommits } from './helpers/release-rules';
import { parseWorkflow, runs, workflowSource, type Step, type Workflow } from './helpers/workflow';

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
    tree.put('Glintshot_0.3.0_aarch64.dmg', 'dmg bytes');
    tree.put('Glintshot_0.3.0_x64-setup.exe', 'exe bytes');
  });

  afterEach(() => {
    tree.remove();
  });

  function render(): Record<string, string> {
    const { code, output } = tree.run('render-packaging.mjs', [
      ...['--version', '0.3.0', '--owner', 'owner', '--repo', 'glintshot'],
      ...['--dmg', tree.path('Glintshot_0.3.0_aarch64.dmg')],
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
      'depends_on arch: :arm64',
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
    const yaml = Object.fromEntries(
      Object.entries(files).filter(([name]) => name.endsWith('.yaml')),
    );
    const program =
      'puts JSON.generate(JSON.parse(STDIN.read).transform_values { |text| YAML.safe_load(text) })';
    const result = spawnSync('ruby', ['-ryaml', '-rjson', '-e', program], {
      encoding: 'utf8',
      input: JSON.stringify(yaml),
    });
    expect(result.status, result.stderr).toBe(0);
    const all = JSON.parse(result.stdout) as Record<string, Json>;
    const parsed = (name: string): Json => all[name] ?? null;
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
  }, 30_000);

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
    'docs/release/RELEASE-NOTES-0.4.0.md',
    'docs/release/RELEASE-NOTES-0.5.0.md',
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

describe('RELEASE-NOTES-0.4.0.md', () => {
  const text = read('docs/release/RELEASE-NOTES-0.4.0.md');
  const marker = '<!-- checksums -->';

  it('says in its first lines that the history is on by default and how to stop it', () => {
    const start = text.split('\n').slice(0, 8).join(' ');
    expect(start).toContain('it is on by default');
    expect(start).toContain('Save clipboard history');
    expect(start).toContain('Clear all history');
  });

  it('has the sections of the requirement', () => {
    for (const heading of [
      'What is new',
      'How to install',
      'Your data',
      'Updates and privacy',
      'Upgrading from 0.2.0',
      'What was verified',
      'Known limitations',
      'Checksums',
    ]) {
      expect(text, heading).toMatch(new RegExp(`^## ${heading}$`, 'm'));
    }
    expect(text).toContain('0.2.0 has no updater: install 0.4.0 by hand once');
  });

  it('names the files of this version and the folder of the history', () => {
    for (const phrase of [
      'Glintshot_0.4.0_aarch64.dmg',
      'Glintshot_0.4.0_x64-setup.exe',
      'app.glintshot.Glintshot/history',
      'SmartScreen',
    ]) {
      expect(text, phrase).toContain(phrase);
    }
    expect(text).not.toContain('0.3.0');
  });

  it('names the limitations that the history adds', () => {
    const limitations = read('docs/known-limitations.md');
    for (const id of ['L-HIST-UNKNOWN-APP', 'E14.3-10', 'L-EDIT-ORIGINAL']) {
      expect(text, id).toContain(id);
      expect(limitations, id).toContain(`### ${id} `);
    }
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

  it('gives the numbers that the performance file records', () => {
    const performance = read('docs/performance.md');
    for (const number of ['71 ms', '9.7 ms', '0.060 %']) {
      expect(performance, number).toContain(number);
    }
    for (const number of ['71 ms', '9.7 ms', '0.06 %']) {
      expect(text, number).toContain(number);
    }
  });
});

describe('RELEASE-NOTES-0.5.0.md', () => {
  const text = read('docs/release/RELEASE-NOTES-0.5.0.md');
  const flat = text.replace(/\s+/g, ' ');
  const marker = '<!-- checksums -->';

  it('says in its first lines what changes for the user', () => {
    const start = text.split('\n').slice(0, 6).join(' ');
    expect(start).toContain('only three shortcuts have a default');
    expect(start).toContain('twice as thick');
    expect(start).toContain('reads the text in the pictures');
  });

  it('has the sections of the requirement', () => {
    for (const heading of [
      'What changes for you',
      'What is new',
      'How to install',
      'Your data',
      'Updates and privacy',
      'Upgrading',
      'What was verified',
      'Known limitations',
      'Checksums',
    ]) {
      expect(text, heading).toMatch(new RegExp(`^## ${heading}$`, 'm'));
    }
    expect(flat).toContain('0.2.0 has no updater: install 0.5.0 by hand once');
  });

  it('names the three default shortcuts and the old defaults that are cleared', () => {
    for (const phrase of [
      'Command-Shift-D for an area',
      'Option-Shift-3 for the full screen',
      'Command-Shift-V for the clipboard history',
      'Option-Shift-4 (Recapture last area)',
      'Option-Shift-5 (Capture text)',
      'Option-Command-V (Paste next from queue)',
      'A shortcut that you changed stays',
      'Capture window is gone',
    ]) {
      expect(flat, phrase).toContain(phrase);
    }
  });

  it('gives the cleared defaults as the settings migration has them', () => {
    const migrate = read('crates/glintshot-core/src/settings/migrate.rs');
    for (const old of [
      '("recaptureLast", "Alt+Shift+4")',
      '("captureText", "Alt+Shift+5")',
      '("pasteNextQueued", "Alt+Cmd+V")',
    ]) {
      expect(migrate, old).toContain(old);
    }
    expect(migrate).toContain('shortcuts.remove("captureWindow")');
  });

  it('says how much thicker lines are on Retina and which level is which number', () => {
    expect(flat).toContain('a slider from 1 to 60 pt');
    expect(flat).toContain('Thin, medium and thick become 2, 4 and 7 pt');
    expect(flat).toContain('twice as thick on Retina as in 0.4');
    const style = read('src/annotation/style.ts');
    expect(style).toContain('export const STROKE_PT = Object.freeze({ min: 1, max: 60');
    expect(read('crates/glintshot-core/src/settings/schema.rs')).toMatch(
      /"thin" => Some\(StrokePt\(2\)\),\s*"medium" => Some\(StrokePt\(4\)\),\s*"thick" => Some\(StrokePt\(7\)\)/,
    );
  });

  it('says that pictures are read on this computer and how to switch it off', () => {
    expect(flat).toContain('reads the pictures in the history on your computer');
    expect(flat).toContain('clear "Make text in images searchable" in Settings, Clipboard');
  });

  it('says that going back to 0.4 leaves the history unread but unchanged', () => {
    expect(flat).toContain('does not open the new history and leaves its files as they are');
    expect(flat).toContain('Pressing "Clear all history" in 0.4 then deletes it');
  });

  it('names the files of this version and the folder of the history', () => {
    for (const phrase of [
      'Glintshot_0.5.0_aarch64.dmg',
      'Glintshot_0.5.0_x64-setup.exe',
      'app.glintshot.Glintshot/history',
      'SmartScreen',
    ]) {
      expect(text, phrase).toContain(phrase);
    }
    expect(text).not.toContain('0.3.0');
  });

  it('names the limitations that the version adds', () => {
    const limitations = read('docs/known-limitations.md');
    for (const id of [
      'L-OCR-SECRET-LINES',
      'L-OCR-SECRET-SPLIT',
      'L-QUEUE-RESTART',
      'L-EDIT-ORIGINAL',
    ]) {
      expect(text, id).toContain(id);
      expect(limitations, id).toContain(`### ${id} `);
    }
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

  it('gives the numbers that the performance file records', () => {
    const performance = read('docs/performance.md');
    for (const number of ['11.1 ms', '2.0 ms', '9.58 MB']) {
      expect(performance, number).toContain(number);
      expect(text, number).toContain(number);
    }
  });
});

const { SECRET_NAMES, VARIABLE_NAMES } = (await import(
  pathToFileURL(join(repoRoot, 'scripts', 'release-names.mjs')).href
)) as { SECRET_NAMES: string[]; VARIABLE_NAMES: string[] };
const release = parseWorkflow(workflowSource('release.yml'));
const dryRunOff = '${{ !inputs.dry_run }}';
const appleChosen = "${{ needs.preflight.outputs.macos_signing == 'apple' }}";

function stepsOf(job: string): Step[] {
  return release.jobs[job]?.steps ?? [];
}

function indexOfRun(job: string, text: string): number {
  const index = stepsOf(job).findIndex((step) => step.run?.includes(text));
  expect(index, `${text} in ${job}`).toBeGreaterThan(-1);
  return index;
}

function namesIn(source: string, context: 'secrets' | 'vars'): string[] {
  const found = [...source.matchAll(new RegExp(`\\b${context}\\.(\\w+)`, 'g'))];
  return [...new Set(found.map((match) => match[1] as string))].sort();
}

describe('release.yml', () => {
  it('builds and names Apple silicon files only', () => {
    const shipped = [
      '.github/workflows/ci.yml',
      '.github/workflows/release.yml',
      'scripts/release-check.mjs',
      'scripts/make-latest-json.mjs',
      'packaging/homebrew/glintshot.rb.template',
      'docs/release/RELEASE-NOTES-0.3.0.md',
      'docs/release/RELEASE-NOTES-0.4.0.md',
      'docs/release/RELEASE-NOTES-0.5.0.md',
      'README.md',
    ];
    for (const path of shipped) {
      expect(read(path), path).not.toMatch(
        /universal|x86_64-apple-darwin|darwin-x86_64|rustup target add/i,
      );
    }
    const builds = Object.values(release.jobs)
      .flatMap((job) => runs(job))
      .flatMap((run) => run.split('\n'))
      .filter((line) => /tauri\.js (?:build|bundle)\b/.test(line) && line.includes('app,dmg'));
    expect(builds.length).toBeGreaterThan(0);
    for (const build of builds) expect(build).toContain('--target aarch64-apple-darwin');
  });

  it('starts for a version tag or by hand, by hand as a dry run unless told otherwise', () => {
    expect(release.on).toEqual({
      push: { tags: ['v[0-9]+.[0-9]+.[0-9]+'] },
      workflow_dispatch: {
        inputs: {
          dry_run: {
            description: 'Build unsigned files and release nothing',
            type: 'boolean',
            default: true,
          },
        },
      },
    });
    expect(release.permissions).toEqual({ contents: 'read' });
    expect(release.concurrency).toBe('release-${{ github.ref }}');
  });

  it('compiles without a key, signs on other machines and publishes last', () => {
    const environment = "${{ inputs.dry_run && 'release-dry-run' || 'release' }}";
    const graph = Object.entries(release.jobs).map(([name, job]) => [
      name,
      job.needs,
      job['runs-on'],
      job.environment,
      job.permissions,
    ]);
    expect(graph).toEqual([
      ['preflight', undefined, 'ubuntu-latest', environment, undefined],
      ['verify', 'preflight', 'macos-latest', undefined, undefined],
      ['compile-macos', 'verify', 'macos-latest', undefined, undefined],
      ['compile-windows', 'verify', 'windows-latest', undefined, undefined],
      ['sign-macos', ['compile-macos', 'preflight'], 'macos-latest', environment, undefined],
      ['sign-windows', ['compile-windows', 'preflight'], 'windows-latest', environment, undefined],
      [
        'publish',
        ['preflight', 'sign-macos', 'sign-windows'],
        'ubuntu-latest',
        undefined,
        { contents: 'write' },
      ],
    ]);
  });

  it('breaks no rule', () => {
    expect(brokenRules(release)).toEqual([]);
  });

  it('pins every action to a commit and the handover actions to a commit that was read', () => {
    const steps = Object.values(release.jobs).flatMap((job) => job.steps);
    const actions = steps.flatMap(({ uses }) => (uses === undefined ? [] : [uses]));
    expect(actions.filter((uses) => !/@[0-9a-f]{40}$/.test(uses))).toEqual([]);
    const commitOf = (uses: string | undefined): string | undefined => uses?.split('@')[1];
    const downloads = actions.filter((uses) => uses.includes('download-artifact'));
    expect(new Set(downloads.map(commitOf))).toEqual(new Set([trustedCommits.download]));
    const handover = steps.filter(({ with: inputs = {} }) => inputs.archive === false);
    expect(new Set(handover.map(({ uses }) => commitOf(uses)))).toEqual(
      new Set([trustedCommits.upload]),
    );
    expect(brokenRules(release)).toEqual([]);
  });

  it.each<[string, (workflow: Workflow) => void]>([
    ['a signing job runs no build code', runIn('sign-macos', 'cargo build --locked')],
    ['a signing job runs no build code', runIn('sign-macos', 'node x/tauri.js build -- --locked')],
    ['a signing job runs no build code', runIn('sign-macos', 'pnpm build')],
    ['a signing job runs no build code', runIn('sign-windows', 'pnpm run lint')],
    ['a signing job runs no build code', runIn('sign-windows', 'npm ci')],
    ['a signing job runs no build code', runIn('preflight', 'npx tauri')],
    ['a signing job runs no build code', runIn('sign-macos', 'pnpm install --frozen-lockfile')],
    ['a signing job restores no cache', add('sign-macos', { uses: 'Swatinem/rust-cache@v2' })],
    ['a signing job restores no cache', add('sign-macos', { uses: 'actions/setup-node@v5' })],
    [
      'a signing job restores no cache',
      add('sign-windows', { uses: 'pnpm/action-setup@v4', with: { cache: true } }),
    ],
    [
      'a job without an environment names no secret',
      add('compile-macos', { run: 'true', env: { A: '${{ secrets.A }}' } }),
    ],
    [
      'a compile job names no environment',
      (workflow) => Object.assign(jobIn(workflow, 'compile-windows'), { environment: 'release' }),
    ],
    ['a build uses the lock files', runIn('compile-macos', 'node x/tauri.js build --no-bundle')],
    ['a build uses the lock files', runIn('verify', 'pnpm install')],
    [
      'a secret is only in the env of a step',
      (workflow) =>
        Object.assign(jobIn(workflow, 'sign-macos'), { env: { A: '${{ secrets.A }}' } }),
    ],
    [
      'a secret is only in the env of a step',
      add('sign-macos', { run: 'true', if: "${{ secrets.A != '' }}" }),
    ],
    [
      'the hash is compared before the first key',
      (workflow) =>
        jobIn(workflow, 'sign-windows').steps.unshift({
          if: dryRunOff,
          run: 'true',
          env: { A: '${{ secrets.A }}' },
        }),
    ],
    [
      'the hash is compared before the first key',
      add('preflight', { if: dryRunOff, run: 'true', env: { A: '${{ secrets.A }}' } }),
    ],
    ['the hash is compared before the first key', changeHashStep({ if: '${{ inputs.dry_run }}' })],
    ['the hash is compared before the first key', changeHashStep({ 'continue-on-error': true })],
    ['a download lands outside the checkout', changeDownload('sign-macos', { path: undefined })],
    ['a download lands outside the checkout', changeDownload('sign-windows', { path: 'program' })],
    [
      'a download lands outside the checkout',
      changeDownload('sign-macos', { path: '${{ runner.temp }}' }),
    ],
    [
      'a download lands outside the checkout',
      changeDownload('sign-macos', { path: '${{ runner.temp }}/../glintshot' }),
    ],
    ['a download names one artifact', changeDownload('publish', { pattern: 'release-*' })],
    ['a download names one artifact', changeDownload('publish', { name: 'release-*' })],
    ['a download names one artifact', changeDownload('sign-macos', { name: undefined })],
    ['a download names one artifact', changeDownload('publish', { 'digest-mismatch': 'warn' })],
    ['a download stays packed', changeDownload('sign-macos', { 'skip-decompress': undefined })],
    ['a download stays packed', changeDownload('publish', { 'skip-decompress': false })],
    ['a download stays packed', changeAction('sign-windows', 'actions/download-artifact', 'v4')],
    ['a download stays packed', changeAction('publish', 'actions/download-artifact', 'v7')],
    [
      'a download stays packed',
      changeAction(
        'sign-macos',
        'actions/download-artifact',
        'd3f86a106a0bac45b974a628896c90dbdf5c8093',
      ),
    ],
    ['a handover is uploaded as one tar', changeUpload('compile-macos', { archive: undefined })],
    ['a handover is uploaded as one tar', changeUpload('compile-windows', { archive: true })],
    ['a handover is uploaded as one tar', changeUpload('sign-macos', { path: 'release-files/*' })],
    [
      'a handover is uploaded as one tar',
      changeAction('compile-macos', 'actions/upload-artifact', 'v4'),
    ],
    [
      'a handover is uploaded as one tar',
      (workflow) =>
        Object.assign(
          stepWith(workflow, 'sign-windows', (step) => step.if === '${{ inputs.dry_run }}'),
          { if: undefined },
        ),
    ],
    [
      'a download is compared before anything else runs',
      (workflow) =>
        void jobIn(workflow, 'publish').steps.splice(downloadIn(workflow, 'publish') + 1, 1),
    ],
    ['a download is compared before anything else runs', changeCompare({ if: dryRunOff })],
    [
      'a download is compared before anything else runs',
      changeCompare({ 'continue-on-error': true }),
    ],
    [
      'a download is compared before anything else runs',
      changeCompare({ env: { EXPECTED: '${{ needs.sign-windows.outputs.sha256 }}' } }),
    ],
    ['a download is compared before anything else runs', changeCompare({ shell: 'bash {0}' })],
    [
      'a download is compared before anything else runs',
      changeCompareText('\nhash=', '\ntar -xf "${files[0]}"\nhash='),
    ],
    [
      'a download is compared before anything else runs',
      changeCompareText('= "$EXPECTED"\n', '= "$EXPECTED" || true\n'),
    ],
    [
      'a download is compared before anything else runs',
      changeCompareText('test -n "$EXPECTED"\n', ''),
    ],
    [
      'no step with a key runs after a failure',
      add('sign-macos', { if: 'always()', run: 'true', env: { A: '${{ secrets.A }}' } }),
    ],
    [
      'a dry run reaches no key',
      add('sign-macos', { run: 'true', env: { A: '${{ secrets.A }}' } }),
    ],
    [
      'only publish can write',
      (workflow) =>
        Object.assign(jobIn(workflow, 'verify'), { permissions: { contents: 'write' } }),
    ],
    ['only publish can write', (workflow) => Object.assign(workflow, { permissions: 'write-all' })],
    [
      'only publish creates a release, as a draft and never in a dry run',
      (workflow) => Object.assign(jobIn(workflow, 'publish'), { if: undefined }),
    ],
    [
      'only publish creates a release, as a draft and never in a dry run',
      runIn('publish', 'gh release create "$GITHUB_REF_NAME"'),
    ],
    [
      'only publish creates a release, as a draft and never in a dry run',
      runIn('sign-macos', 'gh release create "$GITHUB_REF_NAME" --draft'),
    ],
    ['no expression is inside a command', runIn('verify', 'echo ${{ github.ref_name }}')],
    ['an action is pinned to a major version', add('verify', { uses: 'actions/checkout@main' })],
    [
      'a job has a time limit',
      (workflow) => Object.assign(jobIn(workflow, 'verify'), { 'timeout-minutes': undefined }),
    ],
  ])('would break the rule "%s" (planted %#)', (rule, plant) => {
    const planted = structuredClone(release);
    plant(planted);
    expect(releaseRules[rule]?.(planted)).toHaveLength(1);
  });

  it('asks for exactly the secrets and variables of release-names.mjs', () => {
    const source = workflowSource('release.yml');
    expect(namesIn(source, 'secrets')).toEqual([...SECRET_NAMES].sort());
    expect(namesIn(source, 'vars')).toEqual([...VARIABLE_NAMES].sort());
    const check = stepsOf('preflight').find((step) => step.id === 'check');
    expect(check?.env).toEqual({
      DRY_RUN: '${{ inputs.dry_run == true }}',
      ...Object.fromEntries(
        SECRET_NAMES.map((name) => [`HAS_${name}`, `\${{ secrets.${name} != '' }}`]),
      ),
      ...Object.fromEntries(
        VARIABLE_NAMES.map((name) => [`HAS_${name}`, `\${{ vars.${name} != '' }}`]),
      ),
    });
  });

  it('verifies with every check of ci.yml on macOS and the release check', () => {
    const ci = runs(parseWorkflow(workflowSource('ci.yml')).jobs.macos);
    const builtLater = [
      'pnpm tauri build --target aarch64-apple-darwin --bundles app,dmg',
      'pnpm check:dist && pnpm check:size',
    ];
    const expected = ci.filter((command) => !builtLater.includes(command));
    expect(expected).toHaveLength(ci.length - builtLater.length);
    expect(runs(release.jobs.verify)).toEqual([
      ...expected,
      'pnpm check:dist',
      'pnpm release:check',
    ]);
  });

  it('compiles and bundles with the same release overlay', () => {
    const commands = Object.values(release.jobs)
      .flatMap((job) => runs(job))
      .flatMap((run) => run.split('\n'))
      .filter((line) => /tauri\.js (?:build|bundle)\b/.test(line));
    expect(commands).toHaveLength(7);
    for (const command of commands) {
      expect(command).toContain('--config src-tauri/tauri.release.conf.json');
    }
  });

  it('keeps the key file of the notary service only while it is needed', () => {
    const steps = stepsOf('sign-macos');
    const written = indexOfRun('sign-macos', '> "$RUNNER_TEMP/notary-key.p8"');
    const removed = indexOfRun('sign-macos', 'rm -f "$RUNNER_TEMP/notary-key.p8"');
    expect(steps[written]?.run).toMatch(/^umask 077\n/);
    expect(steps[removed]?.if).toBe('always()');
    expect(steps.map(hasKey).lastIndexOf(true)).toBeLessThan(removed);
  });

  it('reads only the outputs that the preflight declares', () => {
    const declared = Object.keys(release.jobs.preflight?.outputs ?? {});
    const read = [
      ...workflowSource('release.yml').matchAll(/needs\.preflight\.outputs\.(\w+)/g),
    ].map((match) => match[1] as string);
    expect(new Set(read)).toEqual(new Set(['version', 'macos_signing', 'windows_signing']));
    for (const name of read) expect(declared, name).toContain(name);
  });

  it('signs ad hoc without Apple signing and runs the notary and Gatekeeper steps only with it', () => {
    const steps = stepsOf('sign-macos');
    const bundle = steps[indexOfRun('sign-macos', 'if [ "$MACOS_SIGNING" != apple ]; then')];
    expect(bundle?.if).toBe(dryRunOff);
    expect(bundle?.env?.MACOS_SIGNING).toBe('${{ needs.preflight.outputs.macos_signing }}');
    const unset = (bundle?.run ?? '').split('if [ "$MACOS_SIGNING" != apple ]; then')[1] ?? '';
    const apple = Object.keys(bundle?.env ?? {}).filter((name) => name.startsWith('APPLE_'));
    expect(apple.length).toBeGreaterThan(0);
    for (const name of apple) expect(unset, name).toMatch(new RegExp(`unset [^\\n]*\\b${name}\\b`));
    for (const text of [
      '> "$RUNNER_TEMP/notary-key.p8"',
      'xcrun notarytool submit',
      'spctl -a -vv "$app"',
    ]) {
      expect(steps[indexOfRun('sign-macos', text)]?.if, text).toBe(appleChosen);
    }
  });

  it('notarizes the disk image itself, then checks the app, the archive and the image', () => {
    const order = [
      'then unset APPLE_ID APPLE_PASSWORD; fi',
      'xcrun notarytool submit',
      'codesign --verify --deep --strict "$app"',
      'release-files',
    ].map((text) => indexOfRun('sign-macos', text));
    expect(order).toEqual([...order].sort((a, b) => a - b));
    expect(stepsOf('sign-macos')[order[1] as number]?.run).toMatch(
      /notarytool submit [^\n]*--wait[^\n]*\nxcrun stapler staple /,
    );
    const checks = stepsOf('sign-macos')[order[2] as number];
    expect(checks?.if).toBe(appleChosen);
    for (const command of [
      '"$RUNNER_TEMP"/archive/*.app',
      'spctl -a -vv "$app"',
      'xcrun stapler validate "$app"',
      'codesign --verify --strict "${dmg[0]}"',
      'spctl -a -t open --context context:primary-signature -vv "${dmg[0]}"',
      'xcrun stapler validate "${dmg[0]}"',
    ]) {
      expect(checks?.run, command).toContain(command);
    }
  });

  it.each([
    ['none', [], '--bundles nsis'],
    [
      'azure',
      ['Azure.CodeSigning.Dlib.dll', 'metadata.json'],
      '--config "$RUNNER_TEMP/azure.conf.json"',
    ],
    ['signpath', ['signpath/program/glintshot-app.exe'], '--no-binary-patching'],
  ])('has the Windows steps for the provider %s', (provider, before, option) => {
    const chosen = `\${{ needs.preflight.outputs.windows_signing == '${provider}' }}`;
    const own = stepsOf('sign-windows').filter((step) => step.if === chosen);
    const bundles = own.filter((step) => step.run?.includes('tauri.js bundle'));
    expect(bundles).toHaveLength(1);
    expect(bundles[0]?.run).toContain(option);
    expect(bundles[0]?.run).toContain(`'{"bundle":{"createUpdaterArtifacts":false}}'`);
    const text = own.map((step) => step.run ?? '').join('\n');
    for (const part of before) expect(text).toContain(part);
  });

  it('sends the program and then the installer to SignPath', () => {
    const steps = stepsOf('sign-windows');
    const sent = steps.filter((step) => step.uses?.startsWith('SignPath/'));
    expect(sent.map((step) => step.with?.['output-artifact-directory'])).toEqual([
      'signpath/program',
      'signpath/installer',
    ]);
    const bundle = indexOfRun('sign-windows', '--no-binary-patching');
    expect(steps.indexOf(sent[0] as Step)).toBeLessThan(bundle);
    expect(steps.indexOf(sent[1] as Step)).toBeGreaterThan(bundle);
  });

  it('signs the installer for the updater last, for the version it announces', () => {
    const steps = stepsOf('sign-windows');
    const updater = indexOfRun('sign-windows', 'tauri.js signer sign --app-version "$VERSION"');
    const authenticode = indexOfRun('sign-windows', 'Get-AuthenticodeSignature');
    expect(authenticode).toBeLessThan(updater);
    const signPath = steps.map((step) => step.uses?.startsWith('SignPath/')).lastIndexOf(true);
    expect(signPath).toBeGreaterThan(-1);
    expect(signPath).toBeLessThan(authenticode);
    expect(steps[authenticode]?.if).toBe(
      "${{ needs.preflight.outputs.windows_signing != 'none' }}",
    );
    expect(steps[updater]?.env?.VERSION).toBe('${{ needs.preflight.outputs.version }}');
    const withUpdaterKey = steps.filter((step) => step.env?.TAURI_SIGNING_PRIVATE_KEY);
    expect(withUpdaterKey).toEqual([steps[updater]]);
  });

  it('publishes the release files only and keeps unsigned ones apart', () => {
    for (const system of ['macos', 'windows']) {
      const uploads = stepsOf(`sign-${system}`)
        .filter((step) => step.uses?.startsWith('actions/upload-artifact@'))
        .slice(-2);
      expect(uploads.map((step) => [step.if, step.with?.name, step.with?.path])).toEqual([
        ['${{ inputs.dry_run }}', `dry-run-${system}`, 'release-files/*'],
        [dryRunOff, undefined, `release-${system}.tar`],
      ]);
    }
    const downloads = stepsOf('publish').filter((step) =>
      step.uses?.startsWith('actions/download-artifact@'),
    );
    expect(downloads.map((step) => step.with?.name)).toEqual([
      'release-macos.tar',
      'release-windows.tar',
    ]);
    expect(stepsOf('publish').at(-1)?.run).toMatch(
      /--notes-file notes\.md release-files\/\* latest\.json SHA256SUMS$/,
    );
  });
});

function jobIn(workflow: Workflow, name: string): Workflow['jobs'][string] {
  const job = workflow.jobs[name];
  if (job === undefined) throw new Error(`no job ${name}`);
  return job;
}

function add(job: string, step: Step): (workflow: Workflow) => void {
  return (workflow) => void jobIn(workflow, job).steps.push(step);
}

function changeHashStep(change: Partial<Step>): (workflow: Workflow) => void {
  return (workflow) => {
    const { steps } = jobIn(workflow, 'sign-windows');
    const compare = steps.find((step) => step.env?.EXPECTED !== undefined);
    if (compare === undefined) throw new Error('no step compares the hash');
    Object.assign(compare, change);
    steps.splice(steps.findIndex(hasKey) + 1, steps.length);
  };
}

function stepWith(workflow: Workflow, job: string, wanted: (step: Step) => boolean): Step {
  const step = jobIn(workflow, job).steps.find(wanted);
  if (step === undefined) throw new Error(`no such step in ${job}`);
  return step;
}

const usesAction =
  (action: string) =>
  (step: Step): boolean =>
    step.uses?.startsWith(`${action}@`) === true;

function downloadIn(workflow: Workflow, job: string): number {
  const { steps } = jobIn(workflow, job);
  return steps.indexOf(stepWith(workflow, job, usesAction('actions/download-artifact')));
}

function changeAction(job: string, action: string, version: string): (workflow: Workflow) => void {
  return (workflow) => {
    stepWith(workflow, job, usesAction(action)).uses = `${action}@${version}`;
  };
}

function changeInputs(
  job: string,
  wanted: (step: Step) => boolean,
  change: Record<string, string | boolean | undefined>,
): (workflow: Workflow) => void {
  return (workflow) => {
    const step = stepWith(workflow, job, wanted);
    step.with = JSON.parse(JSON.stringify({ ...step.with, ...change })) as Step['with'];
  };
}

const changeDownload = (
  job: string,
  change: Record<string, string | boolean | undefined>,
): ((workflow: Workflow) => void) =>
  changeInputs(job, usesAction('actions/download-artifact'), change);

const changeUpload = (
  job: string,
  change: Record<string, string | boolean | undefined>,
): ((workflow: Workflow) => void) =>
  changeInputs(job, (step) => step.with?.archive === false, change);

const compareIn = (workflow: Workflow): Step =>
  jobIn(workflow, 'publish').steps[downloadIn(workflow, 'publish') + 1] as Step;

function changeCompare(change: Partial<Step>): (workflow: Workflow) => void {
  return (workflow) => void Object.assign(compareIn(workflow), change);
}

function changeCompareText(from: string, to: string): (workflow: Workflow) => void {
  return (workflow) => {
    const step = compareIn(workflow);
    if (!step.run?.includes(from)) throw new Error(`the comparison has no ${from}`);
    step.run = step.run.replace(from, () => to);
  };
}

function runIn(job: string, run: string): (workflow: Workflow) => void {
  return add(job, { run });
}

describe('the files that a signing job reads', () => {
  it('name no other compiler and no other program', () => {
    expect(read('rust-toolchain.toml')).not.toMatch(/^\s*path\s*=/m);
    for (const path of ['.cargo/config.toml', '.cargo/config', 'src-tauri/.cargo']) {
      expect(existsSync(join(repoRoot, path)), path).toBe(false);
    }
  });
});

describe('release-please', () => {
  const config = readJson('release-please-config.json') as {
    'skip-github-release': boolean;
    'include-component-in-tag': boolean;
    packages: Record<string, { 'release-type': string; 'extra-files': Json[] }>;
  };

  it('starts by hand only and may only prepare a pull request', () => {
    const workflow = parseWorkflow(workflowSource('release-please.yml'));
    expect(workflow.on).toEqual({ workflow_dispatch: '' });
    expect(workflow.permissions).toEqual({ contents: 'read' });
    expect(Object.values(workflow.jobs).map((job) => job.permissions)).toEqual([
      { contents: 'write', issues: 'write', 'pull-requests': 'write' },
    ]);
    expect(config['skip-github-release']).toBe(true);
    expect(config['include-component-in-tag']).toBe(false);
  });

  it('starts from the current version and changes every file that carries it', () => {
    const { version } = readJson('package.json') as { version: string };
    expect(readJson('.release-please-manifest.json')).toEqual({ '.': version });
    const crates = ['glintshot-app', 'glintshot-core', 'glintshot-platform'];
    expect(config.packages['.']?.['release-type']).toBe('node');
    expect(config.packages['.']?.['extra-files']).toEqual([
      { type: 'json', path: 'src-tauri/tauri.conf.json', jsonpath: '$.version' },
      { type: 'toml', path: 'Cargo.toml', jsonpath: '$.workspace.package.version' },
      ...crates.map((name) => ({
        type: 'toml',
        path: 'Cargo.lock',
        jsonpath: `$.package[?(@.name.value=='${name}')].version`,
      })),
    ]);
  });
});
