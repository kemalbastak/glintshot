import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { parseWorkflow, parseYaml, runs, uses, workflowSource } from './helpers/workflow';

const source = workflowSource('ci.yml');
const workflow = parseWorkflow(source);
const jobs = workflow.jobs;

const macosOnly = new Set([
  'rustup component add llvm-tools-preview',
  'cargo llvm-cov -p glintshot-core --all-features --locked --fail-under-lines 80',
  'pnpm test:coverage',
  'pnpm exec playwright install webkit',
  'pnpm test:canvas',
  'pnpm tauri build --target aarch64-apple-darwin --bundles app,dmg',
  'pnpm check:dist && pnpm check:size',
]);
const windowsOnly = new Set(['cargo build --workspace --locked']);
const m2List = [
  'cargo test --workspace --all-features --locked --no-fail-fast',
  'pnpm test',
  'pnpm lint',
  'pnpm typecheck',
  'pnpm i18n:check',
  'pnpm check:arch',
  'cargo build --workspace --locked',
];

describe('the workflow file', () => {
  it('parses and has the expected jobs', () => {
    expect(Object.keys(workflow)).toEqual([
      'name',
      'on',
      'permissions',
      'concurrency',
      'env',
      'jobs',
    ]);
    expect(Object.keys(jobs)).toEqual(['toolchain-check', 'macos', 'windows', 'windows-smoke']);
  });

  it('keeps least privilege: read-only contents, no job-level permissions, no secrets', () => {
    expect(workflow.permissions).toEqual({ contents: 'read' });
    for (const job of Object.values(jobs)) expect(job.permissions).toBeUndefined();
    expect(source.replaceAll('run: pnpm check:secrets\n', '')).not.toMatch(/secrets\b/i);
    expect(source).not.toMatch(/\bGITHUB_TOKEN\b|\btoken:/);
  });

  it('has no release, signing, store or publishing step', () => {
    const text = Object.values(jobs)
      .flatMap((job) => [...runs(job), ...uses(job)])
      .join('\n');
    expect(text).not.toMatch(/release|publish|notari[sz]|codesign|signtool|apple_|gh /i);
  });

  it('pins every action to a version tag that the earlier jobs already use', () => {
    const known = new Set([
      ...uses(jobs.macos),
      ...uses(jobs.windows),
      ...uses(jobs['toolchain-check']),
    ]);
    for (const used of uses(jobs['windows-smoke'])) {
      expect(used).toMatch(/^[\w.-]+\/[\w.-]+@v\d+$/);
      expect(known.has(used)).toBe(true);
    }
    for (const job of Object.values(jobs)) {
      for (const used of uses(job)) expect(used).toMatch(/^[\w.-]+\/[\w.-]+@v\d+$/);
    }
  });
});

describe('the Windows job', () => {
  it('runs on windows-latest and carries the FR-M2-37 list', () => {
    expect(jobs.windows?.['runs-on']).toBe('windows-latest');
    expect(jobs.windows?.['continue-on-error']).toBeUndefined();
    for (const command of m2List) expect(runs(jobs.windows)).toContain(command);
  });

  it('equals the macOS job minus the macOS-only steps, plus the Windows build', () => {
    const windows = new Set(runs(jobs.windows));
    const macos = new Set(runs(jobs.macos));
    for (const command of macos) {
      if (!macosOnly.has(command)) expect(windows.has(command), command).toBe(true);
    }
    for (const command of windows) {
      if (!windowsOnly.has(command)) expect(macos.has(command), command).toBe(true);
    }
    for (const command of macosOnly) expect(windows.has(command), command).toBe(false);
  });
});

describe.each(['macos', 'windows'])('the licence and secret checks in the %s job', (name) => {
  it('run, and the licence check finds the crates of every target', () => {
    const commands = runs(jobs[name]);
    expect(commands).toContain('pnpm check:secrets');
    const licences = commands.indexOf('pnpm check:licenses');
    expect(licences).toBeGreaterThan(0);
    expect(commands[licences - 1]).toBe('cargo fetch --locked');
  });
});

describe('the checks of the release scripts', () => {
  it('are scripts of package.json, with the network scope in check:arch', () => {
    const path = resolve(import.meta.dirname, '..', '..', 'package.json');
    const { scripts } = JSON.parse(readFileSync(path, 'utf8')) as {
      scripts: Record<string, string>;
    };
    expect(scripts['check:licenses']).toBe('node scripts/gen-licenses.mjs --check');
    expect(scripts['check:secrets']).toBe('node scripts/check-secrets.mjs');
    expect(scripts['check:arch']).toContain('node scripts/check-network-scope.mjs');
  });
});

describe.each(['macos', 'windows'])('a failed check in the %s job', (name) => {
  const steps = jobs[name]?.steps ?? [];
  const setUp = steps.findIndex((step) => step.id === 'setup');
  const checks = steps.slice(setUp + 1);
  const after = (id: string): string => `\${{ !cancelled() && steps.${id}.outcome == 'success' }}`;

  it('hides no later check that can still run', () => {
    expect(steps[setUp]?.run).toBe('pnpm build');
    expect(checks.length).toBeGreaterThan(10);
    const needed: Record<string, string> = {
      'cargo deny check': name === 'windows' ? 'tools' : 'setup',
      'cargo audit': name === 'windows' ? 'tools' : 'setup',
      'pnpm test:canvas': 'webkit',
      'pnpm check:dist && pnpm check:size': 'bundle',
    };
    for (const step of checks) {
      if (step.uses?.startsWith('actions/upload-artifact')) continue;
      const shown = step.run ?? step.uses ?? '';
      expect(step.if, shown).toBe(after(needed[shown] ?? 'setup'));
    }
    for (const id of new Set(Object.values(needed))) {
      if (checks.some((step) => step.if === after(id))) {
        expect(steps.filter((step) => step.id === id)).toHaveLength(1);
      }
    }
  });

  it('still fails the job and keeps the bundle of a red run back', () => {
    for (const step of steps) expect(step['continue-on-error']).toBeUndefined();
    for (const step of steps.slice(0, setUp + 1)) expect(step.if).toBeUndefined();
    for (const step of checks) {
      if (step.uses?.startsWith('actions/upload-artifact')) expect(step.if).toBeUndefined();
    }
  });
});

describe('the Windows smoke job', () => {
  const smoke = jobs['windows-smoke'];

  it('never blocks the build and runs only on the CI machine', () => {
    expect(smoke?.['continue-on-error']).toBe(true);
    expect(smoke?.['runs-on']).toBe('windows-latest');
    expect(smoke?.needs).toBe('toolchain-check');
    expect(Number(smoke?.['timeout-minutes'])).toBeGreaterThan(0);
  });

  it('builds the app, installs the driver and runs the script', () => {
    const text = runs(smoke).join('\n');
    expect(text).toContain('pnpm tauri build --debug --no-bundle');
    expect(text).toContain('cargo install tauri-driver --locked');
    expect(text).toMatch(/msedgedriver/i);
    expect(text).toContain('node e2e/windows-smoke.mjs');
  });

  it('shows why the app or the driver did not start', () => {
    const text = runs(smoke).join('\n');
    expect(text).toContain('msedgedriver --version');
    expect(text).toContain('F3017226-FE2A-4295-8BDF-00C3A9A7E4C5');
    expect(text).toContain('--verbose --log-path=');
    expect(text.trimEnd().endsWith('exit $code')).toBe(true);
    const scripts = [...text.matchAll(/e2e\/[\w-]+\.ps1/g)].map(([path]) => path);
    expect(new Set(scripts)).toEqual(new Set(['e2e/windows-start.ps1', 'e2e/windows-state.ps1']));
    for (const path of scripts) {
      const script = readFileSync(resolve(import.meta.dirname, '..', '..', path), 'utf8');
      expect(script, path).not.toMatch(/^\s*#|<#/m);
    }
  });

  it('installs the driver for the installed WebView2, not the one on the image', () => {
    const commands = runs(smoke);
    const install = commands.findIndex((command) =>
      command.includes('https://msedgedriver.microsoft.com/$version/edgedriver_win64.zip'),
    );
    expect(install).toBeGreaterThan(-1);
    expect(commands[install]).toContain('$version = (Get-ItemProperty $runtime).pv');
    expect(commands[install]).toContain('Add-Content -Path $env:GITHUB_PATH -Value $driver');
    expect(commands.join('\n')).not.toContain('$env:EdgeWebDriver');
    const shown = commands.findIndex((command) => command.includes('msedgedriver --version'));
    expect(install).toBeLessThan(shown);
  });

  it('opens the debugging port with a machine policy, which an elevated app still reads', () => {
    const commands = runs(smoke);
    const policy = commands.findIndex((command) =>
      command.includes(
        String.raw`HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments`,
      ),
    );
    expect(policy).toBeGreaterThan(-1);
    expect(commands[policy]).toContain("-Name 'glintshot-app.exe'");
    expect(commands[policy]).toContain("-Value '--remote-debugging-port=0'");
    const script = commands.findIndex((command) => command.includes('node e2e/windows-smoke.mjs'));
    expect(policy).toBeLessThan(script);
  });

  it('uploads nothing', () => {
    expect(uses(smoke).some((used) => used.startsWith('actions/upload'))).toBe(false);
  });
});

describe('the workflow parser', () => {
  it('rejects a duplicate key and a tab', () => {
    expect(() => parseYaml('a: 1\na: 2\n')).toThrow('duplicate key');
    expect(() => parseYaml('a:\n\tb: 1\n')).toThrow('tab');
  });

  it('reads block scalars and flow lists', () => {
    expect(parseYaml('a:\n  run: |\n    one\n    two\n  b: [x, y]\n')).toEqual({
      a: { run: 'one\ntwo', b: ['x', 'y'] },
    });
  });
});
