import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

const script = resolve(import.meta.dirname, '..', '..', 'scripts', 'check-dist.mjs');

let root: string;

beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), 'glintshot-dist-'));
});

afterEach(() => {
  rmSync(root, { recursive: true, force: true });
});

function put(relative: string, content: string | Uint8Array): void {
  const target = join(root, relative);
  mkdirSync(dirname(target), { recursive: true });
  writeFileSync(target, content);
}

function cleanDist(): void {
  put('dist/src/windows/settings/index.html', '<script src="../../../assets/a.js"></script>');
  put('dist/assets/a.js', 'const u="http://glintshot.localhost/frame/1/2";');
  put('dist/assets/a.css', '@font-face{src:url(./InterVariable-Ab12_x.woff2)}');
  put('dist/assets/InterVariable-Ab12_x.woff2', new Uint8Array([0x77, 0x4f, 0x46, 0x32]));
  put('dist/assets/JetBrainsMono-Regular-Cd34.woff2', new Uint8Array([0x77, 0x4f, 0x46, 0x32]));
}

function run(): { status: number; out: string } {
  const result = spawnSync(process.execPath, [script, '--root', root], { encoding: 'utf8' });
  return { status: result.status ?? -1, out: `${result.stdout}${result.stderr}` };
}

describe('check-dist', () => {
  it('passes on a local-only build with both fonts', () => {
    cleanDist();
    expect(run().status).toBe(0);
  });

  it.each([
    ['dist/src/windows/settings/index.html', '<link href="https://fonts.googleapis.com/css2">'],
    ['dist/assets/b.css', '@import url(//fonts.gstatic.com/s/inter.woff2);'],
    ['dist/assets/b.js', 'fetch("https://example.com")'],
  ])('fails when %s references a remote url', (file, content) => {
    cleanDist();
    put(file, content);
    const result = run();
    expect(result.status).toBe(1);
    expect(result.out).toContain(file.replace('dist/', ''));
  });

  it('accepts the documentation links inside vue and konva error messages', () => {
    cleanDist();
    put(
      'dist/assets/b.js',
      'a(`https://vuejs.org/error-reference/#runtime-${r}`);b("see https://konvajs.org/docs/posts/Tainted_Canvas.html.")',
    );
    expect(run().status).toBe(0);
    put('dist/assets/b.js', 'fetch("https://konvajs.org/docs/posts/other.json")');
    expect(run().status).toBe(1);
  });

  it('accepts addresses in the licence texts only if the file is the generated one', () => {
    const texts = JSON.stringify({ packages: [], texts: ['see https://example.com/licence'] });
    const asset = 'dist/assets/third-party-licenses-Ab12_x.json';
    cleanDist();
    put(asset, texts);
    expect(run().status).toBe(1);
    put('src/assets/third-party-licenses.json', texts);
    expect(run().status).toBe(0);
    put(asset, texts.replace('example.com', 'example.org'));
    expect(run().out).toContain('third-party-licenses-Ab12_x.json');
    put(asset, texts);
    put('dist/assets/copy.json', texts);
    expect(run().out).toContain('copy.json');
  });

  it('scans binary assets for font cdn hosts', () => {
    cleanDist();
    put('dist/assets/x.png', new TextEncoder().encode('\u0000fonts.gstatic.com\u0000'));
    expect(run().status).toBe(1);
  });

  it.each([
    ['InterVariable', 'InterVariable-Ab12_x.woff2'],
    ['JetBrainsMono-Regular', 'JetBrainsMono-Regular-Cd34.woff2'],
  ])('fails when %s is missing', (font, file) => {
    cleanDist();
    rmSync(join(root, 'dist', 'assets', file));
    const result = run();
    expect(result.status).toBe(1);
    expect(result.out).toContain(font);
  });

  it('fails without a dist directory', () => {
    expect(run().status).toBe(1);
  });
});
