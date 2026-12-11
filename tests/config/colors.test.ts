import { readFileSync, readdirSync } from 'node:fs';
import { join, relative, resolve, sep } from 'node:path';
import { describe, expect, it } from 'vitest';

const repoRoot = resolve(import.meta.dirname, '..', '..');
const srcRoot = join(repoRoot, 'src');
const allowed = new Set(['src/styles/tokens.css', 'src/annotation/style.ts']);
const scanned = /\.(?:ts|vue|css|html|json)$/;
const hexLiteral = /#(?:[0-9a-fA-F]{8}|[0-9a-fA-F]{6}|[0-9a-fA-F]{3,4})\b/g;
const colorFunction = /\b(?:rgba?|hsla?)\(/g;

function sourceFiles(dir: string, found: string[] = []): string[] {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) sourceFiles(path, found);
    else if (scanned.test(entry.name)) found.push(path);
  }
  return found;
}

function colorLiterals(text: string): string[] {
  return [...(text.match(hexLiteral) ?? []), ...(text.match(colorFunction) ?? [])];
}

const repoPath = (path: string): string => relative(repoRoot, path).split(sep).join('/');

describe('colour literals', () => {
  it('detects hex and colour functions but not ids or slots', () => {
    expect(colorLiterals('a { color: #fff; background: rgba(0,0,0,.5) }')).toEqual([
      '#fff',
      'rgba(',
    ]);
    expect(colorLiterals('<template #default><div id="#app" /></template>')).toEqual([]);
  });

  it('tokens.css is the colour source', () => {
    const tokens = readFileSync(join(srcRoot, 'styles', 'tokens.css'), 'utf8');
    expect(colorLiterals(tokens).length).toBeGreaterThan(30);
  });

  it('appear only in tokens.css and annotation/style.ts', () => {
    const offenders = sourceFiles(srcRoot)
      .filter((path) => !allowed.has(repoPath(path)))
      .flatMap((path) =>
        colorLiterals(readFileSync(path, 'utf8')).map((hit) => `${repoPath(path)}: ${hit}`),
      );
    expect(offenders).toEqual([]);
  });
});
