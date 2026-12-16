import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

const script = resolve(import.meta.dirname, '..', '..', 'scripts', 'check-known-limitations.mjs');
const repoRoot = resolve(import.meta.dirname, '..', '..');

const removedIds = [
  'E14.1-11',
  'E14.1-12',
  'E14.2-4',
  'E14.2-6',
  'L-MENU-EDIT',
  'L-EDITOR-V03',
  'L-OCR-ROW',
  'L-R-M1-11',
];
const requiredIds = [
  'E14.1-3',
  ...Array.from({ length: 21 }, (_, index) => `E14.3-${index + 1}`),
  'E14.4-1',
  'E14.4-3',
  'E14.4-5',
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
  'L-CG-OBSOLETE',
  'L-OCR-ANNOTATIONS',
  'L-OCR-LANG',
  'L-UPDATE-FIRST',
  'L-UNSIGNED-WIN',
  'L-MOSAIC-STRENGTH',
  'L-WIN-UNINSTALLER',
  'L-HIST-UNKNOWN-APP',
  'L-QUEUE-RESTART',
  'L-OCR-SECRET-LINES',
  'L-OCR-SECRET-SPLIT',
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

describe('the limitations that version 0.3 adds', () => {
  const text = readFileSync(join(repoRoot, 'docs', 'known-limitations.md'), 'utf8');
  const performance = readFileSync(join(repoRoot, 'docs', 'performance.md'), 'utf8');
  const entryOf = (id: string): string => {
    const start = text.indexOf(`### ${id} `);
    expect(start, id).toBeGreaterThan(-1);
    const end = text.indexOf('\n### ', start + 1);
    return text.slice(start, end === -1 ? undefined : end).replace(/\s+/g, ' ');
  };

  it.each([
    'L-CG-OBSOLETE',
    'L-OCR-ANNOTATIONS',
    'L-OCR-LANG',
    'L-UPDATE-FIRST',
    'L-UNSIGNED-WIN',
    'L-MOSAIC-STRENGTH',
    'L-WIN-UNINSTALLER',
  ])('%s names the test or the manual row that backs it', (id) => {
    const entry = entryOf(id);
    const rows = [...entry.matchAll(/`((?:M3-[A-Z0-9-]+)|S1 capture half)`/g)].map((m) => m[1]);
    const tests = [...entry.matchAll(/`((?:tests|crates)\/[^`]+|[a-z_]+_[a-z_]+)`/g)];
    expect(rows.length + tests.length, id).toBeGreaterThan(0);
    for (const row of rows) expect(performance, `${id}: ${row}`).toContain(`| ${row} `);
  });

  it('says what to use for secrets and what a mosaic keeps', () => {
    const entry = entryOf('L-MOSAIC-STRENGTH');
    for (const sentence of [
      'Pixelate and Blur show averaged blocks.',
      'Large text can stay readable, and short numbers in a known font can be worked out by trying every possibility.',
      'Solid hides fully. Use it for passwords, numbers and anything secret.',
    ]) {
      expect(entry).toContain(sentence);
    }
  });

  it('names the language limits of the engines', () => {
    const entry = entryOf('L-OCR-LANG');
    for (const phrase of ['Turkish is confirmed on macOS 26 only', 'İstanbul', 'language pack']) {
      expect(entry).toContain(phrase);
    }
  });

  it('extends the Windows entries with the items of 0.3', () => {
    const runtime = entryOf('L-WIN-RUNTIME');
    for (const phrase of ['Windows.Media.Ocr', 'The installer', 'The updater', 'link opener']) {
      expect(runtime).toContain(phrase);
    }
    expect(entryOf('L-WIN-UNVERIFIED-LIST')).toContain('M3-');
  });

  it('names the one copy of a capture that text recognition can leave behind', () => {
    const entry = entryOf('L-EDIT-ORIGINAL');
    expect(entry).toContain('held by an engine thread that never returns');
    expect(entry).toContain('An update archive is not a capture');
  });

  it('says that continuous integration ran and still verifies nothing on Windows', () => {
    const readme = readFileSync(join(repoRoot, 'README.md'), 'utf8');
    for (const doc of [text, performance, readme].map((file) => file.replace(/\s+/g, ' '))) {
      expect(doc).not.toMatch(/CI (?:workflow )?(?:has )?never run|nothing was pushed/i);
      expect(doc).not.toMatch(/workflow in `\.github\/workflows\/ci\.yml` has never run/);
    }
  });
});

describe('the limitations that version 0.4 handles', () => {
  const text = readFileSync(join(repoRoot, 'docs', 'known-limitations.md'), 'utf8');
  const performance = readFileSync(join(repoRoot, 'docs', 'performance.md'), 'utf8');
  const handled = [
    'E14.4-5',
    ...Array.from({ length: 21 }, (_, index) => `E14.3-${index + 1}`).filter(
      (id) => id !== 'E14.3-10',
    ),
  ];
  const entryOf = (id: string): string => {
    const start = text.indexOf(`### ${id} `);
    expect(start, id).toBeGreaterThan(-1);
    const end = text.indexOf('\n### ', start + 1);
    return text.slice(start, end === -1 ? undefined : end);
  };

  it('leaves no entry with an open target of 0.4', () => {
    expect(text).not.toContain('Target: v0.4');
  });

  it('keeps the copies of background programs as a limitation', () => {
    expect(entryOf('E14.3-10')).toContain('Target: not scheduled');
  });

  it.each(handled)('%s is handled and names tests that exist', (id) => {
    const entry = entryOf(id);
    expect(entry, id).toMatch(/^Target: handled in 0\.4/m);
    const line = /^Test: (.+)$/m.exec(entry)?.[1];
    expect(line, `${id} has a Test line`).toBeDefined();
    for (const group of (line ?? '').split(';')) {
      const [path, ...names] = [...group.matchAll(/`([^`]+)`/g)].map((match) => match[1] as string);
      expect(path, `${id}: ${group}`).toBeDefined();
      expect(existsSync(join(repoRoot, path as string)), `${id}: ${path}`).toBe(true);
      const source = readFileSync(join(repoRoot, path as string), 'utf8');
      expect(names.length, `${id}: ${path}`).toBeGreaterThan(0);
      for (const name of names) expect(source, `${id}: ${name} in ${path}`).toContain(name);
    }
  });

  it('names only manual rows that exist in the lists', () => {
    const ids = new Set([...text.matchAll(/`(M4-[A-Z0-9-]+)`/g)].map((match) => match[1]));
    expect(ids.size).toBeGreaterThan(0);
    for (const id of ids) expect(performance, `${id}`).toContain(`| ${id} `);
  });

  it('says that the history keeps a capture as it was before the edit', () => {
    const entry = entryOf('L-EDIT-ORIGINAL').replace(/\s+/g, ' ');
    expect(entry).toContain('The clipboard history.');
    expect(entry).toContain('before any edit in the editor');
  });

  it('names the app that cannot be told and the switch that turns the exclusion off', () => {
    const entry = entryOf('L-HIST-UNKNOWN-APP').replace(/\s+/g, ' ');
    expect(entry).toContain('more than 1 second');
    expect(entry).toContain("Don't save items copied from password managers");
  });
});

describe('the limitations that version 0.5 adds', () => {
  const text = readFileSync(join(repoRoot, 'docs', 'known-limitations.md'), 'utf8');
  const entryOf = (id: string): string => {
    const start = text.indexOf(`### ${id} `);
    expect(start, id).toBeGreaterThan(-1);
    const end = text.indexOf('\n### ', start + 1);
    return text.slice(start, end === -1 ? undefined : end);
  };

  it('has no entry that waits for version 0.5', () => {
    expect(text).not.toMatch(/^Target: (?:M5|v0\.5)/m);
  });

  it.each(['L-QUEUE-RESTART', 'L-OCR-SECRET-LINES', 'L-OCR-SECRET-SPLIT'])(
    '%s names tests that exist',
    (id) => {
      const line = /^Test: (.+)$/m.exec(entryOf(id))?.[1];
      expect(line, `${id} has a Test line`).toBeDefined();
      for (const group of (line ?? '').split(';')) {
        const [path, ...names] = [...group.matchAll(/`([^`]+)`/g)].map(
          (match) => match[1] as string,
        );
        expect(existsSync(join(repoRoot, path as string)), `${id}: ${path}`).toBe(true);
        const source = readFileSync(join(repoRoot, path as string), 'utf8');
        expect(names.length, `${id}: ${path}`).toBeGreaterThan(0);
        for (const name of names) expect(source, `${id}: ${name} in ${path}`).toContain(name);
      }
    },
  );

  it('says that the picture of a hidden text is still stored and how to stop reading', () => {
    const entry = entryOf('L-OCR-SECRET-LINES').replace(/\s+/g, ' ');
    expect(entry).toContain('The picture itself is saved as it is');
    expect(entry).toContain('Make text in images searchable');
  });

  it('names the rows of the Windows list for the additions of 0.5', () => {
    const performance = readFileSync(join(repoRoot, 'docs', 'performance.md'), 'utf8');
    const runtime = entryOf('L-WIN-RUNTIME');
    const ids = [...runtime.matchAll(/`(M5-[A-Z0-9-]+)`/g)].map((match) => match[1]);
    expect(ids.length).toBeGreaterThan(0);
    for (const id of ids) expect(performance, id).toContain(`| ${id} `);
  });
});
