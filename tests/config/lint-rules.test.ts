import { spawnSync } from 'node:child_process';
import { readFileSync, readdirSync } from 'node:fs';
import { extname, join, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const repoRoot = resolve(import.meta.dirname, '..', '..');
const eslintBin = join(repoRoot, 'node_modules', 'eslint', 'bin', 'eslint.js');

interface LintMessage {
  ruleId: string | null;
  line: number;
  severity: number;
}

function lint(fixture: string, ignore = false): { status: number; messages: LintMessage[] } {
  const args = [eslintBin, '--format', 'json', ...(ignore ? [] : ['--no-ignore'])];
  const result = spawnSync(
    process.execPath,
    [...args, join('tests', 'config', 'fixtures', fixture)],
    { cwd: repoRoot, encoding: 'utf8' },
  );
  const reports = JSON.parse(result.stdout) as Array<{ messages: LintMessage[] }>;
  return { status: result.status ?? -1, messages: reports.flatMap((r) => r.messages) };
}

const styleFilter = /(?<![\w.])(?:-webkit-)?(?:backdrop-)?filter\s*:/g;

function styleFilters(path: string): number[] {
  const text = readFileSync(join(repoRoot, path), 'utf8');
  return [...text.matchAll(styleFilter)].map(
    ({ index }) => text.slice(0, index).split('\n').length,
  );
}

describe('lint rules', () => {
  it('planted v-html fails eslint', () => {
    const { status, messages } = lint('planted-v-html.vue');
    expect(status).toBe(1);
    expect(messages.filter((m) => m.ruleId === 'vue/no-v-html' && m.severity === 2)).toHaveLength(
      1,
    );
  });

  it('planted toLowerCase(x) on a non-literal fails eslint and literals pass', () => {
    const { status, messages } = lint('planted-lowercase.ts');
    expect(status).toBe(1);
    const hits = messages.filter((m) => m.ruleId === 'no-restricted-syntax' && m.severity === 2);
    expect(hits.map((m) => m.line)).toEqual([2, 3]);
  });

  it('each planted canvas, Konva or CSS filter fails eslint and filtering a list passes', () => {
    const { status, messages } = lint('planted-filter.ts');
    expect(status).toBe(1);
    const hits = messages.filter((m) => m.ruleId === 'no-restricted-syntax' && m.severity === 2);
    expect([...new Set(hits.map((m) => m.line))]).toEqual([5, 6, 7, 8, 9, 10, 11]);
  });

  it('finds a planted filter in a component and none in the styles of the app', () => {
    expect(styleFilters('tests/config/fixtures/planted-filter.vue')).toEqual([2, 7]);
    const sources = readdirSync(join(repoRoot, 'src'), { recursive: true, encoding: 'utf8' })
      .filter((path) => ['.vue', '.css', '.html'].includes(extname(path)))
      .map((path) => join('src', path));
    expect(sources.length).toBeGreaterThan(10);
    expect(sources.filter((path) => styleFilters(path).length > 0)).toEqual([]);
  });

  it.each(['planted-lowercase.ts', 'planted-filter.ts'])('pnpm lint ignores %s', (fixture) => {
    const { messages } = lint(fixture, true);
    expect(messages.filter((m) => m.ruleId !== null)).toEqual([]);
  });
});
