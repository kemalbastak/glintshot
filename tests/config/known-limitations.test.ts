import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

const script = resolve(import.meta.dirname, '..', '..', 'scripts', 'check-known-limitations.mjs');
const repoRoot = resolve(import.meta.dirname, '..', '..');

const removedIds = ['E14.1-11', 'E14.1-12', 'E14.2-4', 'E14.2-6', 'L-MENU-EDIT', 'L-EDITOR-V03'];
const requiredIds = [
  'E14.1-3',
  ...Array.from({ length: 21 }, (_, index) => `E14.3-${index + 1}`),
  'E14.4-1',
  'E14.4-3',
  'E14.4-5',
  'L-R-M1-11',
  'L-WIN-RUNTIME',
  'L-HW-QA',
  'L-SETTINGS-CMDW',
  'L-WIN-UNVERIFIED-LIST',
  'L-WIN-MODES',
  'L-DRAG-OUT-WIN',
  'L-DRAG-OUT-MAC',
  'L-DRAG-FOLDER',
  'L-CAPS',
  'L-EDIT-ORIGINAL',
  'L-LAYER-ORDER',
  'L-HANDLE-AREA',
  'L-RESERVED-KEYS',
  'L-TERMINATE-PROMPT',
  'L-KEY-PHYSICAL',
  'L-KEY-COPY-COMBO',
  'L-KEY-AZERTY',
];

let root: string;

beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), 'glintshot-limits-'));
});

afterEach(() => {
  rmSync(root, { recursive: true, force: true });
});

function writeLimitations(content: string): void {
  const target = join(root, 'docs', 'known-limitations.md');
  mkdirSync(dirname(target), { recursive: true });
  writeFileSync(target, content);
}

function entry(id: string, target = 'Target: v0.4'): string {
  return `### ${id} — Title of ${id}\n\n${target}\n\nText.\n`;
}

function fullDocument(skip: string[] = []): string {
  return `# Known limitations\n\n${requiredIds
    .filter((id) => !skip.includes(id))
    .map((id) => entry(id))
    .join('\n')}`;
}

function run(args: string[]): { status: number; out: string } {
  const result = spawnSync(process.execPath, [script, ...args], { encoding: 'utf8' });
  return { status: result.status ?? -1, out: `${result.stdout}${result.stderr}` };
}

describe('check-known-limitations', () => {
  it('passes when every id has a heading with a target', () => {
    writeLimitations(fullDocument());
    const result = run(['--root', root]);
    expect(result.status).toBe(0);
    expect(result.out).toContain('0 missing');
  });

  it.each(requiredIds)('fails and names %s when its heading is missing', (id) => {
    writeLimitations(fullDocument([id]));
    const result = run(['--root', root]);
    expect(result.status).toBe(1);
    expect(result.out).toContain(id);
  });

  it('does not accept E14.3-1 for the heading of E14.3-10', () => {
    writeLimitations(fullDocument(['E14.3-1']));
    expect(run(['--root', root]).status).toBe(1);
  });

  it('fails when an entry has no target milestone', () => {
    const broken = fullDocument().replace(
      entry('L-HW-QA'),
      `### L-HW-QA — Title\n\nNo milestone here.\n`,
    );
    writeLimitations(broken);
    const result = run(['--root', root]);
    expect(result.status).toBe(1);
    expect(result.out).toContain('L-HW-QA');
  });

  it('fails when the file is missing and says so', () => {
    const result = run(['--root', root]);
    expect(result.status).toBe(1);
    expect(result.out).toContain('does not exist');
  });

  it('fails when the target line has no milestone', () => {
    writeLimitations(fullDocument().replace(entry('L-HW-QA'), entry('L-HW-QA', 'Target:')));
    const result = run(['--root', root]);
    expect(result.status).toBe(1);
    expect(result.out).toContain('L-HW-QA');
  });

  it('fails when a heading has no title', () => {
    writeLimitations(fullDocument().replace('### L-HW-QA — Title of L-HW-QA', '### L-HW-QA — '));
    const result = run(['--root', root]);
    expect(result.status).toBe(1);
    expect(result.out).toContain('L-HW-QA');
  });

  it('does not take the target line of a later section for an entry', () => {
    const broken = fullDocument().replace(
      entry('L-HW-QA'),
      '### L-HW-QA — Title\n\nNo milestone here.\n\n## Another section\n\nTarget: v0.4\n',
    );
    writeLimitations(broken);
    const result = run(['--root', root]);
    expect(result.status).toBe(1);
    expect(result.out).toContain('L-HW-QA');
  });

  it.each(removedIds)('does not ask for %s any more', (id) => {
    writeLimitations(fullDocument());
    expect(run(['--root', root]).out).not.toContain(id);
    expect(readFileSync(script, 'utf8')).not.toContain(`'${id}'`);
  });

  it('finds none of the removed entries in the repository documentation', () => {
    const text = readFileSync(join(repoRoot, 'docs', 'known-limitations.md'), 'utf8');
    for (const id of removedIds) expect(text).not.toContain(`### ${id} `);
  });

  it('passes on the repository documentation', () => {
    const result = run(['--root', repoRoot]);
    expect(result.out).toContain('0 missing');
    expect(result.status).toBe(0);
  });
});

describe('the restart rule for updates', () => {
  const text = readFileSync(join(repoRoot, 'docs', 'known-limitations.md'), 'utf8');
  const start = text.indexOf('### E14.4-3 ');
  const rule = text.slice(start, text.indexOf('\n### ', start + 1)).replace(/\s+/g, ' ');

  it.each([
    'after "Restart to update"',
    'while both update switches are on',
    'a quit that cancels a capture installs nothing',
    'Quit from the Dock and a log-out end Glintshot without installing',
    'The next start deletes the downloaded update',
    'Glintshot ends without a message',
    'PENDING (Windows)',
    '`tauri_current_app*`',
    '`tauri_updated_app*`',
    '`%TEMP%`',
  ])('says: %s', (statement) => {
    expect(rule).toContain(statement);
  });

  it('says that the install at a quit is off as long as it is', () => {
    const updater = readFileSync(join(repoRoot, 'src-tauri', 'src', 'updater.rs'), 'utf8');
    const isOff = updater.includes('INSTALL_ON_QUIT_VERIFIED: bool = false;');
    expect(rule.includes('is still turned off')).toBe(isOff);
  });
});
