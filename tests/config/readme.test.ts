import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const repoRoot = resolve(import.meta.dirname, '..', '..');
const read = (file: string): string => readFileSync(resolve(repoRoot, file), 'utf8');
const readme = read('README.md');

function section(text: string, heading: string): string {
  const start = text.indexOf(`\n${heading}\n`);
  expect(start, heading).toBeGreaterThan(-1);
  const level = /^#+/.exec(heading)?.[0].length ?? 2;
  const next = text.slice(start + 1).search(new RegExp(`\\n#{1,${level}} `));
  return text.slice(start, next === -1 ? undefined : start + 1 + next);
}

function recordedHeaderNames(): string[] {
  const source = read('src-tauri/tests/updater.rs');
  const line = /let names = \[([^\]]+)\]\.map\(str::to_owned\)/.exec(source)?.[1] ?? '';
  return [...line.matchAll(/"([^"]+)"/g)].map((match) => match[1] as string);
}

describe('the Privacy section of the README', () => {
  const privacy = section(readme, '## Privacy');

  it('has the host list heading and says that the hosts are not observed yet', () => {
    const hosts = section(privacy, '### GitHub release hosts');
    expect(hosts.replace(/\s+/g, ' ')).toContain(
      'Their names have not been observed on a real run',
    );
    expect(hosts).toContain('M3-NETWORK');
  });

  it('lists the headers that the loopback test records, and no others', () => {
    const recorded = recordedHeaderNames();
    expect(recorded).toEqual(['accept', 'host', 'user-agent']);
    const table = section(privacy, '### Headers of a request');
    const listed = [...table.matchAll(/^\| `([a-z-]+)`/gm)].map((match) => match[1]);
    expect(listed).toEqual(recorded);
    expect(table).toContain('tauri-plugin-updater/2.14.1');
  });

  it('says what is requested and how to switch it off', () => {
    const text = privacy.replace(/\s+/g, ' ');
    for (const phrase of [
      'Glintshot only contacts GitHub to check for updates; you can turn this off',
      'no body, no cookie, no account and no installation id',
      'Check for updates automatically',
      'Download updates automatically',
    ]) {
      expect(text, phrase).toContain(phrase);
    }
  });

  it('names no host that nobody observed', () => {
    const hosts = [...privacy.matchAll(/\b[a-z0-9-]+(?:\.[a-z0-9-]+)*\.(?:com|net|io|org)\b/g)];
    const named = new Set(hosts.map((match) => match[0]));
    expect([...named].filter((name) => name !== 'github.com')).toEqual([]);
  });
});

describe('the statements of the documents', () => {
  it('gives the install steps and the notes about SmartScreen and the bootstrapper', () => {
    const install = section(readme, '## Install').replace(/\s+/g, ' ');
    for (const phrase of [
      'Glintshot_0.4.0_aarch64.dmg',
      'Apple silicon',
      'Intel Macs are not supported',
      'brew install --cask kemalbastak/glintshot/glintshot',
      'winget install Glintshot.Glintshot',
      'SmartScreen',
      'Microsoft bootstrapper',
    ]) {
      expect(install, phrase).toContain(phrase);
    }
  });

  it('says no Windows feature works and keeps the macOS checks open', () => {
    const verified = section(readme, '## What is verified');
    expect(verified).toContain('Implemented, not verified');
    expect(verified).not.toMatch(/Windows (?:works|is supported|support is complete)/i);
  });

  it.each(['README.md', 'SECURITY.md', 'CONTRIBUTING.md'])(
    '%s keeps no removed statement',
    (file) => {
      const text = read(file).replace(/\s+/g, ' ');
      expect(text).not.toMatch(/makes? no network connections|There is no updater/);
      expect(text).not.toContain('L-OCR-ROW');
      expect(text).not.toContain('L-EDITOR-V03');
    },
  );

  it('keeps open questions 1 and 6 and adds none for version 0.3', () => {
    const markers = read('docs/open-question-markers.md');
    expect(markers).toMatch(/^\| 1 {2,}\|/m);
    expect(markers).toMatch(/^\| 6 {2,}\|/m);
    expect(markers).not.toMatch(/OQ-M3/);
  });
});

describe('the clipboard history in the README', () => {
  const history = section(section(readme, '## Privacy'), '### What stays on your disk').replace(
    /\s+/g,
    ' ',
  );
  const limits = read('crates/glintshot-core/src/history/limits.rs');
  const constant = (name: string): number =>
    Number((new RegExp(`${name}: \\w+ = ([\\d_]+);`).exec(limits)?.[1] ?? '').replaceAll('_', ''));
  const withComma = (value: number): string => value.toLocaleString('en-US');

  it('names the folder, the switch, Clear and the uninstall', () => {
    for (const phrase of [
      'The clipboard history is on by default',
      'app.glintshot.Glintshot/history',
      '%APPDATA%\\app.glintshot.Glintshot\\history',
      'Save clipboard history',
      'Clear all history',
      'delete the data folder',
      'Excluded apps',
    ]) {
      expect(history, phrase).toContain(phrase);
    }
  });

  it('gives the limits of the code and the default of the settings', () => {
    const settings = read('crates/glintshot-core/src/settings/schema.rs');
    const days = /retention_days: Some\((\d+)\)/.exec(settings)?.[1];
    const megabytes = constant('TEXT_MAX_BYTES') / 1_048_576;
    const gigabytes = constant('IMAGE_BUDGET_BYTES') / 1_073_741_824;
    const megapixels =
      Number(
        /MAX_IMAGE_PIXELS: u64 = ([\d_]+);/
          .exec(read('crates/glintshot-core/src/image_probe.rs'))?.[1]
          ?.replaceAll('_', ''),
      ) / 1_000_000;
    expect(history).toContain(`at most ${withComma(constant('MAX_ITEMS'))} items`);
    expect(history).toContain(`older than ${days} days`);
    expect(history).toContain(`up to ${gigabytes} GB`);
    expect(history).toContain(`Text over ${megabytes} MB is cut at ${megabytes} MB`);
    expect(history).toContain(`over ${megapixels} megapixels`);
  });

  it('keeps the no network wording of the privacy section', () => {
    const privacy = section(readme, '## Privacy').replace(/\s+/g, ' ');
    expect(privacy).toContain(
      'Glintshot only contacts GitHub to check for updates; you can turn this off',
    );
    expect(history).toContain('makes no network connection');
  });

  it('lists the password managers of the settings text', () => {
    const settings = read('src/locales/en.json');
    const listed = /"settings.clipboard.skipManagersHelp": "([^"]+)"/.exec(settings)?.[1] ?? '';
    for (const name of listed.replace(' and ', ', ').replace(/\.$/, '').split(', ')) {
      expect(history, name).toContain(name);
    }
  });
});
