import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const repoRoot = resolve(import.meta.dirname, '..', '..');
const performance = readFileSync(resolve(repoRoot, 'docs', 'performance.md'), 'utf8');

interface Row {
  cells: string[];
}

function section(heading: string): string {
  const start = performance.indexOf(`\n## ${heading}`);
  expect(start, heading).toBeGreaterThan(-1);
  const next = performance.indexOf('\n## ', start + 1);
  return performance.slice(start, next === -1 ? undefined : next);
}

function rows(text: string): Row[] {
  return text
    .split('\n')
    .filter((line) => line.startsWith('| ') && !/^\|[\s-|]+$/.test(line))
    .map((line) => ({
      cells: line
        .split('|')
        .slice(1, -1)
        .map((cell) => cell.trim()),
    }))
    .slice(1);
}

const mac = rows(section('All manual checks that are still open (macOS)'));
const windows = rows(section('All manual checks for a Windows PC'));
const macIds = mac.map((row) => row.cells[0] as string);
const windowsIds = windows.map((row) => row.cells[0] as string);

const expectedMac = [
  'M2-DRAG (S9)',
  'M2-PIN-MENU-10S (S13)',
  'M2-UNSAVED (S12)',
  'M2-RESERVED (S14)',
  'M2-DIALOG (S10)',
  'M2-PASTE (S11)',
  'M2-EDITOR-PERF (S8)',
  'M2-MEMORY (S13)',
  'M2-PIN-ABOVE',
  'M2-PIN-MOUSE',
  'M2-PIN-KEYS',
  'M2-WINDOW',
  'M2-FULL',
  'M2-RECAPTURE',
  'M2-NFR-TIMING (NFR-M2-1, NFR-M2-3)',
  'M2-EDITOR',
  'M2-DOCK',
  'M2-REOPEN',
  'M2-STARTUP-DIALOG',
  'M2-TAB-EDITOR',
  'M2-TAB-SHORTCUTS',
  'S1 capture half',
  'M-SWATCH',
  'S3 flash',
  'S5 fullscreen apps',
  'FR-M1-19',
  'FR-M1-33',
  'FR-M1-34',
  'M-EDIT-KEYS',
  'M-CARD-HOVER',
  'M-PANEL-FRONT',
  'D-M1-8',
  'Memory and latency, displays awake',
  'No flicker after a renewal',
  'Tab order in the real WKWebView',
  'Start with the displays asleep, then wake',
  'Card and toast on two displays',
  'Window sizes on a small display',
  'Network',
  'One-hour idle soak',
  'First-run Screen Recording flow',
  'FR-M1-41',
  'FR-M1-43',
  'FR-M1-44',
  'FR-M1-9, FR-M1-46',
  'FR-M1-46 unsupported language',
  'FR-M1-47',
  'FR-M1-12',
  'FR-M1-8',
  'FR-M1-5',
  'FR-M1-6',
  'FR-M1-10',
  'FR-M1-11 sleep and wake',
  'FR-M1-14',
  'FR-M1-21 resolution change',
  'FR-M1-40',
  'FR-M1-42',
  'FR-M1-31 to FR-M1-37, every tool',
  'NFR-M1-3 timing',
  'NFR-M1-6 timing',
];

const expectedWindows = [
  'W-WINLIST-ORDER',
  'W-CAP-SPEED',
  'W-CAP-WGC-PANIC',
  'W-DRAG-START',
  'W-DRAG-POINTER-END',
  'W-DRAG-ELEVATED',
  'W-CLIP-ALPHA',
  'W-DRAG-NO-EFFECT',
  'W-SYS-OVERLAY-PAINT',
  'W-SYS-OVERLAY-FOCUS',
  'W-PIN-FOCUS',
  'W-SYS-SLEEP',
  'W-CAP-OVERLAYS',
  'W-WIN-FIRSTSHOW',
  'W-SHORTCUT-STARTUP-FAIL',
  'W-SHORTCUT-HELD',
  'W-SHORTCUT-CAP-FOCUS',
  'W-SHORTCUT-NEEDS-MODIFIER',
  'W-SHORTCUT-CONFLICT',
  'W-DIALOG-INSERT-IMAGE',
  'W-DRAG-FAST',
  'W-DRAG-CANCEL',
  'W-DRAG-FOCUS',
  'W-DRAG-IMAGE',
  'W-DRAG-OWN',
  'W-DRAG-HELD',
  'W-DRAG-SLOW',
  'W-DRAG-BUTTONS',
  'W-DRAG-LINKED',
  'W-CLIP-BUSY',
  'W-CLIP-PASTE',
  'W-CLIP-HISTORY',
  'W-CLIP-OUTLIVE',
  'W-CLIP-MEMORY',
  'W-CAP-SIZE',
  'W-CAP-MIXED',
  'W-CAP-NEGATIVE',
  'W-CAP-WGC',
  'W-CAP-GDI',
  'W-CAP-HDR',
  'W-CAP-PROTECTED',
  'W-CAP-UNPLUG',
  'W-CAP-HANDLES',
  'W-WINLIST-BOUNDS',
  'W-WINLIST-HIDDEN',
  'W-WINLIST-ELEVATED',
  'W-WINLIST-SPEED',
  'W-WIN-OWN',
  'W-WIN-FULLSCREEN',
  'W-WIN-CORNERS',
  'W-WIN-MENUBAR',
  'W-WIN-EDITKEYS',
  'W-WIN-MAXIMIZE',
  'W-WIN-MIXED',
  'W-WIN-TASKBAR',
  'W-WIN-SCALE-CHANGE',
  'W-WIN-ALTTAB',
  'W-PIN-MOVE',
  'W-PIN-MENU',
  'W-SYS-LOCK',
  'W-SYS-DISPLAYS',
  'W-TRAY-AUTOSTART',
  'W-TRAY-SECOND',
  'W-TRAY-MENU',
  'W-TRAY-APPNAME',
  'W-TRAY-REACTIVATE',
  'W-TRAY-SOUND',
  'W-TRAY-CLOCK',
  'W-TRAY-PERMISSION',
  'W-FOLDER-SAVE',
  'W-FOLDER-DEFAULT',
  'W-FOLDER-ACCESS',
  'W-PAGE-ADDRESSES',
  'W-CI-WINDOWS',
  'W-CI-SMOKE',
];

describe('the macOS manual list', () => {
  it('holds every check once and loses none, most doubtful first', () => {
    expect(macIds).toEqual(expectedMac);
    expect(new Set(macIds).size).toBe(macIds.length);
  });

  it('starts with the real drag and the pin menu that stays open for 10 s', () => {
    expect(macIds.slice(0, 2)).toEqual(['M2-DRAG (S9)', 'M2-PIN-MENU-10S (S13)']);
  });

  it('names every M2 manual check of the packet', () => {
    for (const id of [
      'M2-WINDOW',
      'M2-FULL',
      'M2-RECAPTURE',
      'M2-EDITOR',
      'M2-PIN-ABOVE',
      'M2-DOCK',
    ]) {
      expect(macIds, id).toContain(id);
    }
    expect(macIds.join('\n')).toMatch(/M2-UNSAVED[\s\S]*M2-RESERVED[\s\S]*M2-MEMORY/);
  });

  it('has an owner and steps in every row', () => {
    for (const row of mac) {
      expect(row.cells).toHaveLength(3);
      expect(row.cells[1]).toBe('user');
      expect(row.cells[2]?.length).toBeGreaterThan(20);
    }
  });

  it('says that the real drag is not proven', () => {
    expect(mac[0]?.cells[2]).toContain('not verified');
  });
});

describe('the Windows manual list', () => {
  it('holds every check once and loses none', () => {
    expect(windowsIds).toEqual(expectedWindows);
    expect(new Set(windowsIds).size).toBe(windowsIds.length);
  });

  it('marks every row UNVERIFIED and names its requirement', () => {
    for (const row of windows) {
      expect(row.cells).toHaveLength(5);
      expect(row.cells[4]).toBe('UNVERIFIED');
      expect(row.cells[1]).toMatch(/\(FR-M2-(?:22|3[0-7])\)/);
    }
  });

  it('has one row for each of FR-M2-30 to FR-M2-37', () => {
    for (let n = 30; n <= 37; n += 1) {
      expect(
        windows.some((row) => row.cells[1]?.includes(`FR-M2-${n}`)),
        `FR-M2-${n}`,
      ).toBe(true);
    }
  });

  it('puts the doubtful rows first', () => {
    expect(windowsIds.slice(0, 3)).toEqual(['W-WINLIST-ORDER', 'W-CAP-SPEED', 'W-CAP-WGC-PANIC']);
    expect(windowsIds.indexOf('W-DRAG-START')).toBeLessThan(windowsIds.indexOf('W-CAP-SIZE'));
  });

  it('does not repeat a macOS check', () => {
    for (const id of windowsIds) expect(macIds).not.toContain(id);
  });

  it('corrects the expectation after unplugging a monitor', () => {
    const row = windows.find((candidate) => candidate.cells[0] === 'W-CAP-UNPLUG');
    expect(row?.cells[3]).toContain('wgc_failed');
    expect(row?.cells[3]).not.toMatch(/still `backend="wgc"`/);
  });
});

describe('the version 0.3 manual list for macOS', () => {
  const rows3 = rows(section('Version 0.3: manual checks on macOS'));
  const ids3 = rows3.map((row) => row.cells[0] as string);

  it('holds every check of the requirement and every row that a task handed over', () => {
    expect(ids3).toEqual([
      'M3-OCR',
      'M3-OCR-BUTTON',
      'M3-OCR-TURKISH',
      'M3-MOSAIC',
      'M3-BLUR-LOOK',
      'M3-ARROW',
      'M3-EDITOR-TAB',
      'M3-ABOUT',
      'M3-UPDATE-OFFLINE',
      'M3-UPDATE-DIRTY',
      'M3-UPDATE-INSTALL',
      'M3-UPDATE-READONLY',
      'M3-NETWORK',
      'M3-NOTARIZED',
      'M3-BREW-STYLE',
      'M3-NFR-TIMING',
    ]);
    expect(new Set(ids3).size).toBe(ids3.length);
  });

  it('has an owner, steps and an expected result in every row', () => {
    for (const row of rows3) {
      expect(row.cells, row.cells[0]).toHaveLength(4);
      expect(row.cells[1]).toBe('user');
      expect(row.cells[2]?.length).toBeGreaterThan(30);
      expect(row.cells[3]?.length).toBeGreaterThan(20);
    }
  });

  it('puts into the rows what the design added to the requirement', () => {
    const text = (id: string): string => rows3.find((row) => row.cells[0] === id)?.cells[2] ?? '';
    expect(text('M3-OCR')).toMatch(
      /dense 5K[\s\S]*`Esc`[\s\S]*second text capture[\s\S]*second display/,
    );
    expect(text('M3-UPDATE-DIRTY')).toMatch(/Dock[\s\S]*capture shortcut[\s\S]*switch/);
    expect(text('M3-ABOUT')).toContain('ten states');
  });

  it('does not repeat an id of another list', () => {
    for (const id of ids3) {
      expect(macIds).not.toContain(id);
      expect(windowsIds).not.toContain(id);
    }
  });
});

describe('the version 0.3 manual list for a Windows PC', () => {
  const rows3 = rows(section('Version 0.3: manual checks for a Windows PC'));
  const ids3 = rows3.map((row) => row.cells[0] as string);

  it('holds a row for each Windows requirement of the version', () => {
    expect(ids3).toEqual([
      'M3-OCR-WIN',
      'M3-OCR-NOPACK-WIN',
      'M3-OCR-HOTKEY-WIN',
      'M3-MOSAIC-OCR-WIN',
      'M3-BLUR-LOOK-WIN',
      'M3-ARROW-WIN',
      'M3-ABOUT-WIN',
      'M3-LINKS-WIN',
      'M3-UPDATE-WIN',
      'M3-UPDATE-FOLDER-WIN',
      'M3-UPDATE-INSTALLER-WIN',
      'M3-INSTALLER-WIN',
      'M3-WINGET-WIN',
      'M3-NETWORK-WIN',
      'M3-RELEASE-WIN',
      'M3-SMOKE-WIN',
    ]);
    for (const n of [5, 11, 25, 35, 36, 39, 43]) {
      expect(
        rows3.some((row) => row.cells[1]?.includes(`(FR-M3-${n})`)),
        `FR-M3-${n}`,
      ).toBe(true);
    }
  });

  it('marks every row UNVERIFIED and gives steps and an expected result', () => {
    for (const row of rows3) {
      expect(row.cells, row.cells[0]).toHaveLength(5);
      expect(row.cells[2]?.length).toBeGreaterThan(30);
      expect(row.cells[3]?.length).toBeGreaterThan(20);
      expect(row.cells[4]).toBe('UNVERIFIED');
    }
  });
});

describe('the numbers of NFR-M3', () => {
  const numbers = rows(section('Numbers for NFR-M3').split('\n### ')[0] ?? '');

  it('gives every requirement a number or a pending marker for each platform', () => {
    const ids = numbers.map((row) => row.cells[0]);
    expect(ids).toEqual([
      'NFR-M3-1',
      'NFR-M3-2',
      'NFR-M3-3',
      'NFR-M3-4',
      'NFR-M3-5',
      'NFR-M3-6',
      'NFR-M3-7',
      'NFR-M3-8',
      'NFR-M3-9',
      'NFR-M3-12',
      'NFR-M3-14',
      'NFR-M3-15',
      'NFR-M3-18',
      'NFR-M3-19',
      'NFR-M3-21',
      'NFR-M3-22',
    ]);
    for (const row of numbers) {
      expect(row.cells, row.cells[0]).toHaveLength(4);
      expect(row.cells[2], row.cells[0]).toMatch(/\d|PENDING \((manual|Windows)\)|`pnpm /);
      expect(row.cells[3], row.cells[0]).toMatch(/PENDING \(Windows\)|not applicable/);
    }
  });

  it('names a row of the lists wherever it says that a person has to measure', () => {
    const listed = new Set([...macIds, ...windowsIds]);
    const lists3 = [
      ...rows(section('Version 0.3: manual checks on macOS')),
      ...rows(section('Version 0.3: manual checks for a Windows PC')),
    ].map((row) => row.cells[0]);
    const text = numbers.map((row) => row.cells.join(' ')).join(' ');
    for (const [, id] of text.matchAll(/row `([^`]+)`/g)) {
      const known = listed.has(id as string) || lists3.includes(id);
      expect(known, `${id}`).toBe(true);
    }
  });
});

describe('the version 0.4 manual list for macOS', () => {
  const rows4 = rows(section('Version 0.4: manual checks on macOS'));
  const ids4 = rows4.map((row) => row.cells[0] as string);

  it('holds a row for each check of the history that a person has to make', () => {
    expect(ids4).toEqual([
      'M4-POLL',
      'M4-MARKERS',
      'M4-1PASSWORD',
      'M4-SHELF-HOTKEY',
      'M4-SHELF-DOCKS',
      'M4-PASTE-TEXTEDIT',
      'M4-PASTE-REFUSED',
      'M4-FOCUS-BACK',
      'M4-PASTEBOARD-PRIVACY',
      'M4-FILES-ACCESS',
      'M4-IDLE-8H',
      'M4-MEMORY',
      'M4-COLD-START',
      'M4-NETWORK',
    ]);
    expect(new Set(ids4).size).toBe(ids4.length);
  });

  it('has an owner, steps and an expected result in every row', () => {
    for (const row of rows4) {
      expect(row.cells, row.cells[0]).toHaveLength(4);
      expect(row.cells[1]).toBe('user');
      expect(row.cells[2]?.length).toBeGreaterThan(30);
      expect(row.cells[3]?.length).toBeGreaterThan(20);
    }
  });

  it('names the requirement of each row', () => {
    const named = (id: string): string => rows4.find((row) => row.cells[0] === id)?.cells[2] ?? '';
    for (const [id, requirement] of [
      ['M4-POLL', 'FR 1'],
      ['M4-MARKERS', 'FR 4'],
      ['M4-1PASSWORD', 'FR 5'],
      ['M4-SHELF-HOTKEY', 'FR 21'],
      ['M4-SHELF-DOCKS', 'FR 22'],
      ['M4-PASTE-TEXTEDIT', 'FR 27'],
      ['M4-PASTE-REFUSED', 'FR 28'],
      ['M4-FOCUS-BACK', 'FR 29'],
      ['M4-PASTEBOARD-PRIVACY', 'FR 37'],
      ['M4-IDLE-8H', 'NFR-M4-10'],
      ['M4-MEMORY', 'NFR-M4-5'],
      ['M4-COLD-START', 'NFR-M4-6'],
      ['M4-NETWORK', 'NFR-M4-12'],
    ] as const) {
      expect(named(id), id).toContain(requirement);
    }
  });

  it('does not repeat an id of another list', () => {
    for (const id of ids4) {
      expect(macIds).not.toContain(id);
      expect(windowsIds).not.toContain(id);
    }
  });
});

describe('the version 0.4 manual list for a Windows PC', () => {
  const rows4 = rows(section('Version 0.4: manual checks for a Windows PC'));

  it('holds a row for each Windows check of the history', () => {
    expect(rows4.map((row) => row.cells[0])).toEqual([
      'M4-CLIP-WIN',
      'M4-MARKERS-WIN',
      'M4-MANAGERS-WIN',
      'M4-SHELF-WIN',
      'M4-PASTE-WIN',
      'M4-PASTE-ELEVATED-WIN',
      'M4-FILES-WIN',
      'M4-ACL-WIN',
    ]);
  });

  it('marks every row UNVERIFIED and gives steps and an expected result', () => {
    for (const row of rows4) {
      expect(row.cells, row.cells[0]).toHaveLength(5);
      expect(row.cells[2]?.length).toBeGreaterThan(30);
      expect(row.cells[3]?.length).toBeGreaterThan(20);
      expect(row.cells[4]).toBe('UNVERIFIED');
    }
  });
});

describe('the numbers of NFR-M4', () => {
  const numbers = rows(section('Numbers for NFR-M4'));

  it('gives every requirement a number or a pending marker for each platform', () => {
    expect(numbers.map((row) => row.cells[0])).toEqual([
      'NFR-M4-1',
      'NFR-M4-4',
      'NFR-M4-5',
      'NFR-M4-6',
      'NFR-M4-7',
      'NFR-M4-8',
      'NFR-M4-10',
      'NFR-M4-12',
      'NFR-M4-13',
    ]);
    for (const row of numbers) {
      expect(row.cells, row.cells[0]).toHaveLength(4);
      expect(row.cells[2], row.cells[0]).toMatch(/\d|PENDING \((manual|Windows)\)/);
      expect(row.cells[3], row.cells[0]).toMatch(/PENDING \(Windows\)|not applicable/);
    }
  });

  it('names only rows that exist in the lists', () => {
    const listed = new Set(
      [
        ...rows(section('Version 0.4: manual checks on macOS')),
        ...rows(section('Version 0.4: manual checks for a Windows PC')),
      ].map((row) => row.cells[0]),
    );
    const text = numbers.map((row) => row.cells.join(' ')).join(' ');
    const named = [...text.matchAll(/row `([^`]+)`/g)].map((match) => match[1]);
    expect(named.length).toBeGreaterThan(0);
    for (const id of named) expect(listed.has(id), `${id}`).toBe(true);
  });

  it('records the search and the benchmark of the history', () => {
    expect(section('NFR-M4-2: search')).toContain('cargo bench -p glintshot-core --bench history');
    expect(section('Benchmarks')).toContain('| `history`');
  });
});

describe('the version 0.5 manual list for macOS', () => {
  const rows5 = rows(section('Version 0.5: manual checks on macOS'));
  const ids5 = rows5.map((row) => row.cells[0] as string);

  it('holds a row for each check of the version that a person has to make', () => {
    expect(ids5).toEqual([
      'M5-FLASH',
      'M5-COPY-SOUND',
      'M5-PREVIEW',
      'M5-SECTIONS',
      'M5-OVERLAY-TIME',
      'M5-FINISH-TIME',
      'M5-SHELF-TIME',
      'M5-PREVIEW-TIME',
      'M5-READING',
      'M5-IDLE-8H',
      'M5-NETWORK',
      'M5-COLD-START',
      'M5-PASTE-NEXT',
      'M5-VOICEOVER',
    ]);
    expect(new Set(ids5).size).toBe(ids5.length);
  });

  it('has an owner, steps and an expected result in every row', () => {
    for (const row of rows5) {
      expect(row.cells, row.cells[0]).toHaveLength(4);
      expect(row.cells[1]).toBe('user');
      expect(row.cells[2]?.length).toBeGreaterThan(30);
      expect(row.cells[3]?.length).toBeGreaterThan(20);
    }
  });

  it('names the requirement of each row', () => {
    const named = (id: string): string => rows5.find((row) => row.cells[0] === id)?.cells[2] ?? '';
    for (const [id, requirement] of [
      ['M5-FLASH', 'FR 1'],
      ['M5-COPY-SOUND', 'FR 5'],
      ['M5-PREVIEW', 'FR 18'],
      ['M5-SECTIONS', 'FR 25'],
      ['M5-OVERLAY-TIME', 'NFR-M5-1'],
      ['M5-FINISH-TIME', 'NFR-M5-2'],
      ['M5-SHELF-TIME', 'NFR-M5-4'],
      ['M5-PREVIEW-TIME', 'NFR-M5-5'],
      ['M5-READING', 'NFR-M5-7'],
      ['M5-IDLE-8H', 'NFR-M5-9'],
      ['M5-NETWORK', 'NFR-M5-11'],
      ['M5-COLD-START', 'NFR-M5-12'],
      ['M5-PASTE-NEXT', 'FR 28'],
      ['M5-VOICEOVER', 'FR 32'],
    ] as const) {
      expect(named(id), id).toContain(requirement);
    }
  });

  it('does not repeat an id of another list', () => {
    for (const id of ids5) {
      expect(macIds).not.toContain(id);
      expect(windowsIds).not.toContain(id);
    }
  });
});

describe('the version 0.5 manual list for a Windows PC', () => {
  const rows5 = rows(section('Version 0.5: manual checks for a Windows PC'));

  it('holds a row for each Windows check of the version', () => {
    expect(rows5.map((row) => row.cells[0])).toEqual([
      'M5-FLASH-WIN',
      'M5-SOUND-WIN',
      'M5-OCR-CHILD-WIN',
      'M5-KEYBOARD-WIN',
      'M5-PASTE-NEXT-WIN',
      'M5-SHELF-WIN',
    ]);
  });

  it('marks every row UNVERIFIED and gives steps and an expected result', () => {
    for (const row of rows5) {
      expect(row.cells, row.cells[0]).toHaveLength(5);
      expect(row.cells[1]).toMatch(/\(FR \d+/);
      expect(row.cells[2]?.length).toBeGreaterThan(30);
      expect(row.cells[3]?.length).toBeGreaterThan(20);
      expect(row.cells[4]).toBe('UNVERIFIED');
    }
  });
});

describe('the numbers of NFR-M5', () => {
  const numbers = rows(section('Numbers for NFR-M5'));
  const listed = new Set(
    [
      ...rows(section('Version 0.5: manual checks on macOS')),
      ...rows(section('Version 0.5: manual checks for a Windows PC')),
    ].map((row) => row.cells[0]),
  );

  it('gives every requirement a result', () => {
    expect(numbers.map((row) => row.cells[0])).toEqual([
      'NFR-M5-1',
      'NFR-M5-2',
      'NFR-M5-3',
      'NFR-M5-4',
      'NFR-M5-5',
      'NFR-M5-6',
      'NFR-M5-7',
      'NFR-M5-8',
      'NFR-M5-9',
      'NFR-M5-10',
      'NFR-M5-11',
      'NFR-M5-12',
      'NFR-M5-12',
      'NFR-M5-13',
    ]);
    for (const row of numbers) {
      expect(row.cells, row.cells[0]).toHaveLength(6);
      expect(row.cells[2], row.cells[0]).toMatch(/^(?:pass|PENDING \(manual\), rows? `M5-)/);
    }
  });

  it('names a row for every pending result, and only rows that exist', () => {
    for (const row of numbers) {
      if (!row.cells[2]?.startsWith('PENDING')) continue;
      const named = [...(row.cells[2] ?? '').matchAll(/`(M5-[A-Z0-9-]+)`/g)];
      expect(named.length, row.cells[0]).toBeGreaterThan(0);
    }
    const mentioned = [...performance.matchAll(/`(M5-[A-Z0-9-]+)`/g)].map((match) => match[1]);
    expect(mentioned.length).toBeGreaterThan(0);
    for (const id of mentioned) expect(listed.has(id), `${id}`).toBe(true);
  });

  it('is the table that the notes of the release link to', () => {
    const notes = readFileSync(
      resolve(repoRoot, 'docs', 'release', 'RELEASE-NOTES-0.5.0.md'),
      'utf8',
    );
    expect(notes).toContain('Numbers for NFR-M5');
  });
});

describe('the check for Windows since version 0.4', () => {
  it('gives the command with both variables and the LLVM path', () => {
    const text = section('Spike S15: type check for Windows on the dev Mac');
    for (const part of [
      'LIBSQLITE3_SYS_USE_PKG_CONFIG=1',
      'SQLITE3_LIB_DIR=/nonexistent',
      'cargo check --workspace --locked --target x86_64-pc-windows-msvc',
      '/opt/homebrew/opt/llvm/bin',
    ]) {
      expect(text, part).toContain(part);
    }
  });
});

describe('what the documents claim', () => {
  const readme = readFileSync(resolve(repoRoot, 'README.md'), 'utf8');
  const limits = readFileSync(resolve(repoRoot, 'docs', 'known-limitations.md'), 'utf8');

  it('says that the workflow of version 0.2 ran and that the Windows smoke job did not reach the app', () => {
    expect(readme).toMatch(/ran on 2026-12-13/);
    expect(performance).toContain('The job did not reach the app on 2026-12-13');
  });

  it('describes Windows as implemented but unverified, not as working', () => {
    expect(readme).toContain('Implemented, not verified');
    expect(limits).toContain('### L-WIN-RUNTIME — Windows is implemented but unverified');
    expect(`${readme}${limits}`).not.toMatch(/Windows (?:works|is supported|support is complete)/i);
  });

  it('describes the drag out on macOS as waiting for its manual check', () => {
    expect(readme).toMatch(/implemented and waiting for its manual check/);
    expect(limits).toContain('waiting for the');
  });
});
