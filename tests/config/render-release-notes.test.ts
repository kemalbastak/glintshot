// @vitest-environment node
import { existsSync, readFileSync } from 'node:fs';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { ScriptTree, type ScriptRun } from '../setup/script-tree';

const marker = '<!-- checksums -->';
const sum = `${'0a'.repeat(32)}  Glintshot_0.3.0_universal.dmg`;

let tree: ScriptTree;

beforeEach(() => {
  tree = new ScriptTree();
});

afterEach(() => {
  tree.remove();
});

function render(notes: string, sums: string): ScriptRun {
  tree.put('notes.md', notes);
  tree.put('SHA256SUMS', sums);
  return tree.run('render-release-notes.mjs', [
    ...['--notes', tree.path('notes.md'), '--sums', tree.path('SHA256SUMS')],
    ...['--out', tree.path('out.md')],
  ]);
}

describe('render-release-notes', () => {
  it('puts the checksums where the notes ask for them', () => {
    expect(render(`## Checksums\n\n${marker}\n`, `${sum}\n`).code).toBe(0);
    expect(readFileSync(tree.path('out.md'), 'utf8')).toBe(
      `## Checksums\n\n\`\`\`text\n${sum}\n\`\`\`\n`,
    );
  });

  it.each([
    ['notes without the marker', '## Checksums\n', sum, 'has 0 places'],
    ['notes with two markers', `${marker}\n${marker}\n`, sum, 'has 2 places'],
    ['no checksum', marker, '\n', 'is not a list of SHA-256 checksums'],
    ['a line that is no checksum', marker, `${sum}\nnot found`, 'is not a list of SHA-256'],
  ])('refuses %s and writes nothing', (_, notes, sums, message) => {
    const { code, output } = render(notes, sums);
    expect(code).toBe(1);
    expect(output).toContain(message);
    expect(existsSync(tree.path('out.md'))).toBe(false);
  });
});
