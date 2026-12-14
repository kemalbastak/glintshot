// @vitest-environment node
import { spawnSync } from 'node:child_process';
import {
  chmodSync,
  cpSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  renameSync,
  statSync,
  symlinkSync,
  unlinkSync,
} from 'node:fs';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { ScriptTree } from '../setup/script-tree';
import { parseWorkflow, workflowSource, type Step } from './helpers/workflow';

const release = parseWorkflow(workflowSource('release.yml'));

function stepOf(job: string, wanted: (step: Step) => boolean): Step {
  const step = release.jobs[job]?.steps.find(wanted);
  if (step === undefined) throw new Error(`no such step in ${job}`);
  return step;
}

const macosFiles = ['Glintshot.app.tar.gz', 'Glintshot.app.tar.gz.sig', 'Glintshot_universal.dmg'];
const windowsFiles = ['Glintshot_x64-setup.exe', 'Glintshot_x64-setup.exe.sig'];
const handovers = [
  {
    name: 'program-macos.tar',
    maker: 'compile-macos',
    taker: 'sign-macos',
    files: ['target/universal-apple-darwin/release/glintshot-app'],
  },
  {
    name: 'program-windows.tar',
    maker: 'compile-windows',
    taker: 'sign-windows',
    files: ['target/release/glintshot-app.exe'],
  },
  {
    name: 'release-macos.tar',
    maker: 'sign-macos',
    taker: 'publish',
    files: macosFiles.map((name) => `release-files/${name}`),
  },
  {
    name: 'release-windows.tar',
    maker: 'sign-windows',
    taker: 'publish',
    files: windowsFiles.map((name) => `release-files/${name}`),
  },
];

describe.skipIf(process.platform === 'win32').each(handovers)(
  'the handover $name',
  ({ name, maker, taker, files }) => {
    const first = files[0] as string;
    const upload = stepOf(maker, (step) => step.with?.path === name);
    const download = stepOf(taker, (step) => step.with?.name === name);
    const folder = String(download.with?.path).replace('${{ runner.temp }}', 'temp');
    const compare = stepOf(
      taker,
      (step) => step.env?.EXPECTED === `\${{ needs.${maker}.outputs.sha256 }}`,
    );
    let tree: ScriptTree;

    beforeEach(() => {
      tree = new ScriptTree();
      for (const path of ['maker', 'taker', folder]) {
        mkdirSync(tree.path(path), { recursive: true });
      }
      for (const file of files) {
        tree.put(`maker/${file}`, `content of ${file}`);
        chmodSync(tree.path(`maker/${file}`), 0o755);
      }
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

    function handOver(): string {
      expect(release.jobs[maker]?.outputs).toEqual({
        sha256: '${{ steps.pack.outputs.sha256 }}',
      });
      const pack = stepOf(maker, (step) => step.id === 'pack');
      expect(run(pack, 'maker')).toBe(0);
      cpSync(tree.path(`maker/${String(upload.with?.path)}`), tree.path(`${folder}/${name}`));
      const [, hash = ''] =
        /^sha256=([0-9a-f]{64})\n$/.exec(readFileSync(tree.path('output'), 'utf8')) ?? [];
      expect(hash).not.toBe('');
      return hash;
    }

    const arrived = (): string[] =>
      readdirSync(tree.path('taker'), { recursive: true, encoding: 'utf8' })
        .filter((path) => !statSync(tree.path(`taker/${path}`)).isDirectory())
        .sort();

    it('arrives whole, whatever the name of the downloaded file is', () => {
      const hash = handOver();
      renameSync(tree.path(`${folder}/${name}`), tree.path(`${folder}/-another name`));
      expect(run(compare, 'taker', hash)).toBe(0);
      expect(arrived()).toEqual([...files].sort());
      for (const file of files) {
        expect(readFileSync(tree.path(`taker/${file}`), 'utf8')).toBe(`content of ${file}`);
        expect(statSync(tree.path(`taker/${file}`)).mode & 0o111).toBe(0o111);
      }
    });

    it.each<[string, (hash: string) => string]>([
      ['has another hash', () => '0'.repeat(64)],
      ['comes without a hash', () => ''],
      [
        'is a link',
        (hash) => {
          renameSync(tree.path(`${folder}/${name}`), tree.path('elsewhere.tar'));
          symlinkSync(tree.path('elsewhere.tar'), tree.path(`${folder}/${name}`));
          return hash;
        },
      ],
      [
        'has a hidden file beside it',
        (hash) => {
          tree.put(`${folder}/.planted`, 'planted');
          return hash;
        },
      ],
    ])('is refused when it %s', (_, change) => {
      expect(run(compare, 'taker', change(handOver()))).not.toBe(0);
      expect(arrived()).toEqual([]);
    });

    it('is refused when it holds a link instead of a file', () => {
      tree.put('secret', 'a file of the machine that takes it');
      unlinkSync(tree.path(`maker/${first}`));
      symlinkSync(tree.path('secret'), tree.path(`maker/${first}`));
      expect(run(compare, 'taker', handOver())).not.toBe(0);
      expect(arrived()).not.toContain(first);
    });

    if (name === 'release-macos.tar') {
      it.runIf(process.platform === 'darwin')(
        'holds no second file for the macOS attributes of a file',
        () => {
          const mark = ['-w', 'com.example.mark', 'set', tree.path(`maker/${first}`)];
          expect(spawnSync('xattr', mark).status).toBe(0);
          handOver();
          expect(readFileSync(tree.path(`maker/${name}`)).includes('._')).toBe(false);
        },
      );
    }
  },
);
