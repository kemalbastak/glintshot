import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, truncateSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

const script = resolve(import.meta.dirname, '..', '..', 'scripts', 'check-bundle-size.mjs');
const limit = 15_000_000;

let root: string;

beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), 'glintshot-size-'));
});

afterEach(() => {
  rmSync(root, { recursive: true, force: true });
});

function putDmg(relative: string, size: number): void {
  const target = join(root, relative);
  mkdirSync(dirname(target), { recursive: true });
  writeFileSync(target, '');
  truncateSync(target, size);
}

function run(): { status: number; out: string } {
  const result = spawnSync(process.execPath, [script, '--root', root], { encoding: 'utf8' });
  return { status: result.status ?? -1, out: `${result.stdout}${result.stderr}` };
}

describe('check-bundle-size', () => {
  it('passes for a dmg under the limit and reports its size', () => {
    putDmg('target/release/bundle/dmg/Glintshot_0.1.0_aarch64.dmg', 9_000_000);
    const result = run();
    expect(result.status).toBe(0);
    expect(result.out).toContain('Glintshot_0.1.0_aarch64.dmg');
  });

  it('passes for a dmg exactly at the limit', () => {
    putDmg('target/release/bundle/dmg/a.dmg', limit);
    expect(run().status).toBe(0);
  });

  it('fails for a dmg one byte over the limit', () => {
    putDmg('target/release/bundle/dmg/a.dmg', limit + 1);
    const result = run();
    expect(result.status).toBe(1);
    expect(result.out).toContain('a.dmg');
  });

  it('finds the output of a build for one target', () => {
    putDmg('target/aarch64-apple-darwin/release/bundle/dmg/u.dmg', limit + 1);
    expect(run().status).toBe(1);
  });

  it('fails when any dmg is over the limit', () => {
    putDmg('target/release/bundle/dmg/small.dmg', 1000);
    putDmg('target/aarch64-apple-darwin/release/bundle/dmg/big.dmg', limit + 1);
    expect(run().status).toBe(1);
  });

  it('ignores files that are not a dmg', () => {
    putDmg('target/release/bundle/dmg/bundle_dmg.sh', limit + 1);
    putDmg('target/release/bundle/dmg/small.dmg', 1000);
    expect(run().status).toBe(0);
  });

  it('fails when there is no dmg', () => {
    expect(run().status).toBe(1);
  });
});
