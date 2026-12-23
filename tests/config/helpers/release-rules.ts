import type { Job, Step, Workflow } from './workflow';

const secret = /\bsecrets\s*[.[)]/;
const presenceOnly = /^\$\{\{ secrets\.[A-Z0-9_]+ != '' \}\}$/;
const dryRunOff = '${{ !inputs.dry_run }}';
const providerChosen =
  /^\$\{\{ needs\.preflight\.outputs\.(?:windows_signing == '(?:azure|signpath)'|macos_signing == 'apple') \}\}$/;
const compileHash = /^\$\{\{ needs\.compile-\w+\.outputs\.sha256 \}\}$/;
const signedHash = /^\$\{\{ needs\.sign-\w+\.outputs\.sha256 \}\}$/;

const buildCode: [string, RegExp][] = [
  ['cargo', /\bcargo\b/],
  ['tauri build', /\btauri(?:\.js)? build\b/],
  ['a pnpm script', /\bpnpm (?!install\b)/],
  ['npm', /\bnpm\b/],
  ['npx', /\bnpx\b/],
  ['an install with scripts', /\bpnpm install\b(?!.*--ignore-scripts)/],
];

type Rule = (workflow: Workflow) => string[];

const jobsOf = (workflow: Workflow): [string, Job][] => Object.entries(workflow.jobs);
const signingJobs = (workflow: Workflow): [string, Job][] =>
  jobsOf(workflow).filter(([, job]) => job.environment !== undefined);

function strings(value: unknown, path: string[] = []): { path: string[]; text: string }[] {
  if (typeof value === 'string') return [{ path, text: value }];
  if (value === null || typeof value !== 'object') return [];
  return Object.entries(value).flatMap(([key, inner]) => strings(inner, [...path, key]));
}

const isStepEnv = ([jobs, , steps, , env, name]: string[]): boolean =>
  jobs === 'jobs' && steps === 'steps' && env === 'env' && name !== undefined;

export const hasKey = (step: Step): boolean =>
  strings(step).some(({ text }) => secret.test(text) && !presenceOnly.test(text));

const compareLines = [
  'test -n "$EXPECTED"',
  'shopt -s dotglob nullglob',
  'files=(./*)',
  'test "${#files[@]}" -eq 1',
  'test -f "${files[0]}"',
  'test ! -L "${files[0]}"',
  `hash=$(HASH < "\${files[0]}" | cut -d ' ' -f 1)`,
  'test "$hash" = "$EXPECTED"',
];

function comparedFolder(step: Step): string | undefined {
  const [first = '', ...rest] = (step.run ?? '').split('\n');
  const compared = compareLines.every(
    (line, index) => rest[index]?.replace(/\((?:shasum -a 256|sha256sum) </, '(HASH <') === line,
  );
  return compared ? /^cd "\$RUNNER_TEMP\/([\w-]+)"$/.exec(first)?.[1] : undefined;
}

const comparesHash = (step: Step): boolean =>
  step.if === undefined &&
  step.shell === undefined &&
  step['continue-on-error'] !== true &&
  (compileHash.test(step.env?.EXPECTED ?? '') || signedHash.test(step.env?.EXPECTED ?? '')) &&
  comparedFolder(step) !== undefined;

export const trustedCommits = {
  download: '9000827ccba6bdab643e8b6fd33ac0654aef8333',
  upload: 'cf430e030ddbb5b0abf93d22962f4752f3646cd9',
};
const rawDownload = ['v8', trustedCommits.download].map(
  (version) => `actions/download-artifact@${version}`,
);
const rawUpload = ['v7', trustedCommits.upload].map(
  (version) => `actions/upload-artifact@${version}`,
);

const downloads = ({ uses = '' }: Step): boolean => /download-artifact/i.test(uses);
const uploads = ({ uses = '' }: Step): boolean => /upload-artifact/i.test(uses);
const landing = /^\$\{\{ runner\.temp \}\}\/([\w-]+)$/;
const handedOver = /^(program|release)-(macos|windows)\.tar$/;

function comparesDownload({ with: inputs = {} }: Step, next: Step | undefined): boolean {
  const [, folder] = landing.exec(String(inputs.path)) ?? [];
  const [, kind, system] = handedOver.exec(String(inputs.name)) ?? [];
  const maker = `${kind === 'program' ? 'compile' : 'sign'}-${system}`;
  return (
    folder !== undefined &&
    system !== undefined &&
    next !== undefined &&
    comparesHash(next) &&
    next.env?.EXPECTED === `\${{ needs.${maker}.outputs.sha256 }}` &&
    comparedFolder(next) === folder
  );
}

const staysOutOfHandover = ({ if: condition, with: { name = '' } = {} }: Step): boolean =>
  /^signpath-(?:program|installer)$/.test(String(name)) ||
  (condition === '${{ inputs.dry_run }}' && /^dry-run-(?:macos|windows)$/.test(String(name)));

const uploadsTar = ({ uses = '', with: inputs = {} }: Step): boolean =>
  rawUpload.includes(uses) && inputs.archive === false && handedOver.test(String(inputs.path));

const inSteps = (
  jobs: [string, Job][],
  broken: (step: Step, index: number, job: Job) => boolean,
): string[] =>
  jobs.flatMap(([name, job]) =>
    job.steps.flatMap((step, index) => (broken(step, index, job) ? [`${name} ${index}`] : [])),
  );

const restoresCache = ({ uses = '', with: inputs = {} }: Step): boolean =>
  /cache/i.test(uses) ||
  (inputs.cache !== undefined && inputs.cache !== false) ||
  (uses.startsWith('actions/setup-node@') && inputs['package-manager-cache'] !== false);

export const releaseRules: Record<string, Rule> = {
  'a signing job runs no build code': (workflow) =>
    buildCode.flatMap(([what, pattern]) =>
      inSteps(signingJobs(workflow), (step) => pattern.test(step.run ?? '')).map(
        (where) => `${where}: ${what}`,
      ),
    ),
  'a signing job restores no cache': (workflow) => inSteps(signingJobs(workflow), restoresCache),
  'a job without an environment names no secret': (workflow) =>
    jobsOf(workflow).flatMap(([name, job]) =>
      job.environment === undefined && strings(job).some(({ text }) => secret.test(text))
        ? [name]
        : [],
    ),
  'a compile job names no environment': (workflow) =>
    signingJobs(workflow).flatMap(([name]) => (name.startsWith('compile-') ? [name] : [])),
  'a build uses the lock files': (workflow) =>
    inSteps(
      jobsOf(workflow),
      ({ run = '' }) =>
        /\bpnpm install\b(?!.*--frozen-lockfile)/.test(run) ||
        /\b(?:tauri\.js build|cargo fetch)\b(?!.*--locked)/.test(run),
    ),
  'a secret is only in the env of a step': (workflow) =>
    strings(workflow).flatMap(({ path, text }) =>
      secret.test(text) && !isStepEnv(path) ? [path.join('.')] : [],
    ),
  'the hash is compared before the first key': (workflow) =>
    inSteps(
      signingJobs(workflow),
      (step, index, job) => hasKey(step) && !job.steps.slice(0, index).some(comparesHash),
    ),
  'a download lands outside the checkout': (workflow) =>
    inSteps(jobsOf(workflow), (step) => downloads(step) && !landing.test(String(step.with?.path))),
  'a download names one artifact': (workflow) =>
    inSteps(
      jobsOf(workflow),
      (step) =>
        downloads(step) &&
        !(
          handedOver.test(String(step.with?.name)) &&
          Object.keys(step.with ?? {}).every((input) =>
            ['name', 'path', 'skip-decompress'].includes(input),
          )
        ),
    ),
  'a download stays packed': (workflow) =>
    inSteps(
      jobsOf(workflow),
      (step) =>
        downloads(step) &&
        !(rawDownload.includes(step.uses ?? '') && step.with?.['skip-decompress'] === true),
    ),
  'a handover is uploaded as one tar': (workflow) =>
    inSteps(
      jobsOf(workflow),
      (step) => uploads(step) && !staysOutOfHandover(step) && !uploadsTar(step),
    ),
  'a download is compared before anything else runs': (workflow) =>
    inSteps(
      jobsOf(workflow),
      (step, index, job) => downloads(step) && !comparesDownload(step, job.steps[index + 1]),
    ),
  'no step with a key runs after a failure': (workflow) =>
    inSteps(
      jobsOf(workflow),
      (step) => hasKey(step) && /\b(?:always|failure|cancelled)\(/.test(step.if ?? ''),
    ),
  'a dry run reaches no key': (workflow) =>
    inSteps(
      jobsOf(workflow),
      (step) => hasKey(step) && step.if !== dryRunOff && !providerChosen.test(step.if ?? ''),
    ),
  'only publish can write': (workflow) =>
    [['top level', workflow] as const, ...jobsOf(workflow)].flatMap(([name, { permissions }]) =>
      name !== 'publish' && /write/.test(JSON.stringify(permissions ?? {})) ? [name] : [],
    ),
  'only publish creates a release, as a draft and never in a dry run': (workflow) =>
    jobsOf(workflow).flatMap(([name, job]) =>
      job.steps.flatMap(({ run = '' }, index) =>
        /\bgh\b/.test(run) &&
        !(
          name === 'publish' &&
          job.if === dryRunOff &&
          /^gh release create [^\n]*--draft\b/.test(run)
        )
          ? [`${name} ${index}`]
          : [],
      ),
    ),
  'no expression is inside a command': (workflow) =>
    inSteps(jobsOf(workflow), ({ run = '' }) => run.includes('${{')),
  'an action is pinned to a major version': (workflow) =>
    inSteps(
      jobsOf(workflow),
      ({ uses }) => uses !== undefined && !/^[\w.-]+\/[\w.-]+@(?:v\d+|[0-9a-f]{40})$/.test(uses),
    ),
  'a job has a time limit': (workflow) =>
    jobsOf(workflow).flatMap(([name, job]) => (Number(job['timeout-minutes']) > 0 ? [] : [name])),
};

export const brokenRules = (workflow: Workflow): string[] =>
  Object.entries(releaseRules).flatMap(([name, rule]) =>
    rule(workflow).map((where) => `${name}: ${where}`),
  );
