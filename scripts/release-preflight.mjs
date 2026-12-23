import { appendFileSync, existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { CheckFailure, readOptions, runAsScript } from './cli.mjs';
import { VARIABLE_NAMES } from './release-names.mjs';
import { isSemver } from './semver.mjs';

const always = ['TAURI_SIGNING_PRIVATE_KEY', 'TAURI_SIGNING_PRIVATE_KEY_PASSWORD'];
const appleCertificate = [
  'APPLE_CERTIFICATE',
  'APPLE_CERTIFICATE_PASSWORD',
  'APPLE_SIGNING_IDENTITY',
  'APPLE_TEAM_ID',
];
const appleId = ['APPLE_ID', 'APPLE_PASSWORD'];
const apiKey = ['APPLE_API_ISSUER', 'APPLE_API_KEY', 'APPLE_API_PRIVATE_KEY'];
const appleNames = [...appleCertificate, ...appleId, ...apiKey];
const windowsProviders = {
  signpath: ['SIGNPATH_API_TOKEN', ...VARIABLE_NAMES],
  azure: [
    'AZURE_TENANT_ID',
    'AZURE_CLIENT_ID',
    'AZURE_CLIENT_SECRET',
    'AZURE_TRUSTED_SIGNING_ENDPOINT',
    'AZURE_TRUSTED_SIGNING_ACCOUNT',
    'AZURE_TRUSTED_SIGNING_PROFILE',
  ],
};

const isSet = (name) => process.env[`HAS_${name}`] === 'true';
const missing = (names) => names.filter((name) => !isSet(name));
const isComplete = (names) => missing(names).length === 0;

function windowsSigning() {
  return Object.keys(windowsProviders).find((name) => isComplete(windowsProviders[name])) ?? 'none';
}

function macosSigning() {
  const notarized = [appleId, apiKey].some(isComplete);
  return isComplete(appleCertificate) && notarized ? 'apple' : 'none';
}

function missingNames() {
  const notary = [appleId, apiKey].some(isComplete) ? [] : missing(apiKey);
  const apple = appleNames.some(isSet) ? [...missing(appleCertificate), ...notary] : [];
  const halfConfigured =
    windowsSigning() === 'none'
      ? Object.values(windowsProviders).filter((all) => all.some(isSet))
      : [];
  return [...missing(always), ...apple, ...halfConfigured.flatMap(missing)];
}

function reader(root) {
  const text = (path) =>
    existsSync(join(root, path)) ? readFileSync(join(root, path), 'utf8') : '';
  return { text, json: (path) => JSON.parse(text(path) || '{}') };
}

function versionProblems({ text, json }, version) {
  const workspace = text('Cargo.toml').split('[workspace.package]')[1]?.split('\n[')[0] ?? '';
  const versions = {
    'package.json': json('package.json').version,
    'Cargo.toml': /^version\s*=\s*"([^"]*)"/m.exec(workspace)?.[1],
  };
  return Object.entries(versions)
    .filter(([, other]) => other !== version)
    .map(([path, other]) => `${path} has ${other ?? 'no version'}, tauri.conf.json ${version}`);
}

function repositoryProblems({ text, json }) {
  const address = `https://github.com/${process.env.GITHUB_REPOSITORY}`;
  const { pubkey, endpoints = [] } =
    json('src-tauri/tauri.release.conf.json').plugins?.updater ?? {};
  const inApp = /\bREPOSITORY: Option<&str> = Some\("([^"]*)"\)/.exec(
    text('src-tauri/src/links.rs'),
  )?.[1];
  return [
    !pubkey && 'the release overlay has no plugins.updater.pubkey',
    endpoints.join() !== `${address}/releases/latest/download/latest.json` &&
      `plugins.updater.endpoints of the release overlay is not the one of ${address}`,
    inApp !== address && `REPOSITORY in src-tauri/src/links.rs is not ${address}`,
    !text('LICENSE').trim() && 'LICENSE is missing',
  ];
}

function tagProblem(version) {
  const { GITHUB_REF_TYPE: type, GITHUB_REF_NAME: name } = process.env;
  if (type !== 'tag') return `a release needs a tag, not the ${type} ${name}`;
  return name !== `v${version}` && `the tag ${name} is not v${version}`;
}

function main() {
  const files = reader(readOptions([]).root);
  const isDryRun = process.env.DRY_RUN === 'true';
  const { version } = files.json('src-tauri/tauri.conf.json');
  if (!isSemver(version)) throw new CheckFailure('src-tauri/tauri.conf.json has no semver version');
  const notes = `docs/release/RELEASE-NOTES-${version}.md`;
  const problems = [
    ...missingNames().map((name) => `${name} is not set`),
    ...repositoryProblems(files),
    ...versionProblems(files, version),
    !files.text(notes).trim() && `${notes} is missing`,
    !isDryRun && tagProblem(version),
  ].filter(Boolean);
  if (problems.length > 0 && !isDryRun) throw new CheckFailure(['no release yet:', ...problems]);
  if (process.env.GITHUB_OUTPUT) {
    const [macos, windows] = isDryRun ? ['none', 'none'] : [macosSigning(), windowsSigning()];
    appendFileSync(
      process.env.GITHUB_OUTPUT,
      `version=${version}\nmacos_signing=${macos}\nwindows_signing=${windows}\n`,
    );
  }
  if (problems.length === 0) return `${version} can be released`;
  return ['dry run, a release would stop here:', ...problems].join('\n  ');
}

await runAsScript(import.meta.url, main);
