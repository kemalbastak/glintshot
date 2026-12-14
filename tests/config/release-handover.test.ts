// @vitest-environment node
import { spawnSync } from 'node:child_process';
import {
  chmodSync,
  cpSync,
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  renameSync,
  statSync,
  symlinkSync,
} from 'node:fs';
import { dirname } from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { ScriptTree } from '../setup/script-tree';
import { parseWorkflow, workflowSource, type Step } from './helpers/workflow';

const release = parseWorkflow(workflowSource('release.yml'));

function stepOf(job: string, wanted: (step: Step) => boolean): Step {
  const step = release.jobs[job]?.steps.find(wanted);
  if (step === undefined) throw new Error(`no such step in ${job}`);
  return step;
}

const comparing = (maker: string) => (step: Step) =>
  step.env?.EXPECTED === `\${{ needs.${maker}.outputs.sha256 }}`;

describe.skipIf(process.platform === 'win32')('the files that release.yml hands over', () => {
  let tree: ScriptTree;

  beforeEach(() => {
    tree = new ScriptTree();
    for (const folder of ['maker', 'taker', 'temp']) mkdirSync(tree.path(folder));
  });

  afterEach(() => {
    tree.remove();
  });

  function run(step: Step, machine: 'maker' | 'taker', expected = ''): number | null {
    const shell = ['--noprofile', '--norc', '-eo', 'pipefail', '-c', step.run ?? ''];
    return spawnSync('bash', shell, {
      cwd: tree.path(machine),
      env: {
        ...process.env,
        EXPECTED: expected,
        GITHUB_OUTPUT: tree.path('output'),
        GITHUB_WORKSPACE: tree.path(machine),
        RUNNER_TEMP: tree.path('temp'),
      },
    }).status;
  }

  function writtenHash(job: string, id: string): string {
    expect(release.jobs[job]?.outputs).toEqual({ sha256: `\${{ steps.${id}.outputs.sha256 }}` });
    expect(
      run(
        stepOf(job, (step) => step.id === id),
        'maker',
      ),
    ).toBe(0);
    const [, hash = ''] =
      /^sha256=([0-9a-f]{64})\n$/.exec(readFileSync(tree.path('output'), 'utf8')) ?? [];
    expect(hash).not.toBe('');
    return hash;
  }

  describe.each([
    ['macos', 'target/universal-apple-darwin/release/glintshot-app'],
    ['windows', 'target/release/glintshot-app.exe'],
  ])('the %s program', (system, program) => {
    const take = (expected: string): number | null =>
      run(stepOf(`sign-${system}`, comparing(`compile-${system}`)), 'taker', expected);

    function handOver(): string {
      const hash = writtenHash(`compile-${system}`, 'pack');
      mkdirSync(tree.path('temp/program'));
      cpSync(tree.path('maker/program.tar'), tree.path('temp/program/program.tar'));
      return hash;
    }

    it('arrives where the bundler looks for it, and nothing else does', () => {
      tree.put(`maker/${program}`, 'the program');
      chmodSync(tree.path(`maker/${program}`), 0o755);
      const hash = handOver();
      tree.put('temp/program/node_modules/tauri.js', 'planted');
      expect(take(hash)).toBe(0);
      expect(readFileSync(tree.path(`taker/${program}`), 'utf8')).toBe('the program');
      expect(statSync(tree.path(`taker/${program}`)).mode & 0o111).toBe(0o111);
      expect(readdirSync(tree.path('taker'))).toEqual(['target']);
    });

    it('is refused when its hash is another one or missing', () => {
      tree.put(`maker/${program}`, 'the program');
      handOver();
      expect(take('0'.repeat(64))).not.toBe(0);
      expect(take('')).not.toBe(0);
      expect(existsSync(tree.path(`taker/${program}`))).toBe(false);
    });

    it('is refused when it is a link to another file', () => {
      tree.put('secret', 'a file of the signing machine');
      mkdirSync(dirname(tree.path(`maker/${program}`)), { recursive: true });
      symlinkSync(tree.path('secret'), tree.path(`maker/${program}`));
      expect(take(handOver())).not.toBe(0);
      expect(existsSync(tree.path(`taker/${program}`))).toBe(false);
    });
  });

  describe.each([
    ['macos', ['Glintshot.app.tar.gz', 'Glintshot.app.tar.gz.sig', 'Glintshot_universal.dmg']],
    ['windows', ['Glintshot_x64-setup.exe', 'Glintshot_x64-setup.exe.sig']],
  ])('the signed %s files', (system, names) => {
    const first = names[0] as string;

    function publishAfter(change: (folder: string) => void): number | null {
      for (const name of names) tree.put(`maker/release-files/${name}`, `signed ${name}`);
      const hash = writtenHash(`sign-${system}`, 'files');
      const folder = `temp/release-${system}`;
      cpSync(tree.path('maker/release-files'), tree.path(folder), { recursive: true });
      change(folder);
      return run(stepOf('publish', comparing(`sign-${system}`)), 'taker', hash);
    }

    it('are all published', () => {
      expect(publishAfter(() => undefined)).toBe(0);
      expect(readdirSync(tree.path('taker/release-files')).sort()).toEqual([...names].sort());
    });

    it.each<[string, (folder: string) => void]>([
      ['one was replaced', (folder) => tree.put(`${folder}/${first}`, 'unsigned')],
      ['one was added', (folder) => tree.put(`${folder}/Another.dmg`, 'unsigned')],
      [
        'one has another name',
        (folder) =>
          renameSync(tree.path(`${folder}/${first}`), tree.path(`${folder}/${first}.old`)),
      ],
    ])('are refused when %s', (_, change) => {
      expect(publishAfter(change)).not.toBe(0);
      expect(existsSync(tree.path(`taker/release-files/${first}`))).toBe(false);
    });
  });
});
