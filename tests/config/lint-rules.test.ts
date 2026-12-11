import { spawnSync } from 'node:child_process';
import { join, resolve } from 'node:path';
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

  it('the planted fixtures are ignored by pnpm lint', () => {
    const { messages } = lint('planted-lowercase.ts', true);
    expect(messages.filter((m) => m.ruleId !== null)).toEqual([]);
  });
});
