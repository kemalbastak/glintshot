import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { perfMode } from '../setup/perf';

const repoRoot = resolve(import.meta.dirname, '..', '..');
const read = (file: string): string => readFileSync(resolve(repoRoot, file), 'utf8');

describe('perfMode', () => {
  it('enforces the limits on a developer machine', () => {
    expect(perfMode({})).toBe('enforce');
    expect(perfMode({ CI: '' })).toBe('enforce');
    expect(perfMode({ CI: 'false' })).toBe('enforce');
    expect(perfMode({ CI: '0' })).toBe('enforce');
  });

  it('only reports them on a CI runner', () => {
    expect(perfMode({ CI: 'true' })).toBe('report');
    expect(perfMode({ CI: '1' })).toBe('report');
  });

  it('lets GLINTSHOT_PERF decide in both places', () => {
    expect(perfMode({ CI: 'true', GLINTSHOT_PERF: 'enforce' })).toBe('enforce');
    expect(perfMode({ GLINTSHOT_PERF: 'report' })).toBe('report');
    expect(perfMode({ CI: 'true', GLINTSHOT_PERF: 'nonsense' })).toBe('report');
  });
});

describe('the wall-clock limits of the editor', () => {
  it('reach the canvas project through its environment', () => {
    expect(read('vitest.config.ts')).toContain('GLINTSHOT_PERF: perfMode(process.env)');
  });

  it('are asserted only in enforce mode and always printed', () => {
    const test = read('tests/canvas/editor-performance.test.ts');
    expect(test).toContain("import.meta.env.GLINTSHOT_PERF === 'enforce'");
    expect(test).not.toMatch(/expect\(p95\)\.toBeLessThanOrEqual\(400\)/);
    expect(test).not.toMatch(/expect\(fps\)\.toBeGreaterThanOrEqual\(50\)/);
    expect(test).toContain('console.info');
  });
});
