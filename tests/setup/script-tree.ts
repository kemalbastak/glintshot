import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';

const scripts = resolve(import.meta.dirname, '..', '..', 'scripts');

export interface ScriptRun {
  code: number | null;
  output: string;
}

export class ScriptTree {
  readonly root = mkdtempSync(join(tmpdir(), 'glintshot script '));

  path(relative: string): string {
    return join(this.root, relative);
  }

  put(relative: string, content: string | Uint8Array): void {
    const target = this.path(relative);
    mkdirSync(dirname(target), { recursive: true });
    writeFileSync(target, content);
  }

  run(script: string, options: string[] = [], env: Record<string, string> = {}): ScriptRun {
    const result = spawnSync(
      process.execPath,
      [join(scripts, script), '--root', this.root, ...options],
      { encoding: 'utf8', env: { ...process.env, ...env } },
    );
    return { code: result.status, output: `${result.stdout}${result.stderr}` };
  }

  remove(): void {
    rmSync(this.root, { recursive: true, force: true });
  }
}
