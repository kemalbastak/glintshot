import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

const repoRoot = resolve(import.meta.dirname, '..', '..');
const script = join(repoRoot, 'scripts', 'i18n-check.mjs');

let root: string;

beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), 'glintshot-i18n-'));
});

afterEach(() => {
  rmSync(root, { recursive: true, force: true });
});

function put(relative: string, content: string): void {
  const target = join(root, relative);
  mkdirSync(dirname(target), { recursive: true });
  writeFileSync(target, content);
}

function catalogs(en: Record<string, unknown>, tr: Record<string, unknown> = en): void {
  put('src/locales/en.json', JSON.stringify(en));
  put('src/locales/tr.json', JSON.stringify(tr));
}

function run(cwd = root, args = ['--root', root]): { status: number; out: string } {
  const result = spawnSync(process.execPath, [script, ...args], { cwd, encoding: 'utf8' });
  return { status: result.status ?? -1, out: `${result.stdout}${result.stderr}` };
}

const base = { 'action.save': 'Save', 'tray.quit': 'Quit', 'toast.tooLarge': 'Too large' };

describe('i18n-check', () => {
  it('passes when every referenced key exists and tr matches en', () => {
    catalogs(base);
    put(
      'src/components/A.vue',
      `<template><b>{{ t('action.save') }} {{ $t("action.save") }}</b></template>`,
    );
    put('src/a.ts', "const k = { messageKey: 'toast.tooLarge' };\nt(`tool.${id}`);\n");
    put('crates/core/src/tray.rs', 'fn f(t: &T) { t.t("tray.quit"); }\n');
    expect(run().status).toBe(0);
  });

  it('fails on a planted key missing from en.json in a vue or ts reference', () => {
    catalogs(base);
    put('src/components/A.vue', `<template>{{ t('action.planted') }}</template>`);
    const result = run();
    expect(result.status).toBe(1);
    expect(result.out).toContain('action.planted');
  });

  it.each([
    ['labelKey', "const a = { labelKey: 'toast.action.missing' };"],
    ['GlintError', "new GlintError('internal', 'error.missing', {});"],
    ['toast literal', "type K = 'toast.missing';"],
    ['te call', "te('common.missing');"],
  ])('fails on a missing key referenced through %s', (_, code) => {
    catalogs(base);
    put('src/ipc/x.ts', code);
    expect(run().status).toBe(1);
  });

  it('fails on a missing key referenced from Rust', () => {
    catalogs(base);
    put('src-tauri/src/tray.rs', 'fn f() { t.t_with("tray.header", &[]); }\n');
    const result = run();
    expect(result.status).toBe(1);
    expect(result.out).toContain('tray.header');
  });

  it('ignores vue expressions and Rust test modules', () => {
    catalogs(base);
    put('src/components/T.vue', '<template><p v-if="toast.action">{{ toast.key }}</p></template>');
    put(
      'crates/core/src/i18n.rs',
      'fn f() {}\n#[cfg(test)]\nmod tests {\n    fn g() { t.t("missing.key"); }\n}\n',
    );
    expect(run().status).toBe(0);
  });

  it('fails when tr.json drifts from en.json', () => {
    catalogs(base, { 'action.save': 'Kaydet', 'tray.quit': 'Çık', 'extra.key': 'x' });
    const result = run();
    expect(result.status).toBe(1);
    expect(result.out).toContain('toast.tooLarge');
    expect(result.out).toContain('extra.key');
  });

  it('only warns for other locales', () => {
    catalogs(base);
    put('src/locales/de.json', JSON.stringify({ 'action.save': 'Speichern' }));
    const result = run();
    expect(result.status).toBe(0);
    expect(result.out).toMatch(/warning.*de\.json/i);
  });

  it.each([
    ['nested object', '{"a":{"b":"c"}}'],
    ['non-string value', '{"a.b":1}'],
    ['invalid json', '{'],
  ])('fails when en.json holds %s', (_, content) => {
    put('src/locales/en.json', content);
    put('src/locales/tr.json', '{}');
    expect(run().status).toBe(1);
  });

  it('passes on the repository catalogs and sources', () => {
    expect(run(repoRoot, []).status).toBe(0);
  });
});
