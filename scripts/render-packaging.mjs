import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { CheckFailure, readOptions, runAsScript } from './cli.mjs';
import { isSemver } from './semver.mjs';

const manifestKeys = ['PackageIdentifier', 'PackageVersion', 'ManifestType', 'ManifestVersion'];
const caskFile = {
  template: 'homebrew/glintshot.rb.template',
  output: 'homebrew/glintshot.rb',
};
const wingetFiles = [
  {
    template: 'winget/version.yaml.template',
    output: 'winget/Glintshot.Glintshot.yaml',
    keys: [...manifestKeys, 'DefaultLocale'],
  },
  {
    template: 'winget/defaultLocale.en-US.yaml.template',
    output: 'winget/Glintshot.Glintshot.locale.en-US.yaml',
    keys: [
      ...manifestKeys,
      'PackageLocale',
      'Publisher',
      'PackageName',
      'License',
      'ShortDescription',
    ],
  },
  {
    template: 'winget/installer.yaml.template',
    output: 'winget/Glintshot.Glintshot.installer.yaml',
    keys: [
      ...manifestKeys,
      'Installers',
      'Architecture',
      'InstallerType',
      'InstallerUrl',
      'InstallerSha256',
    ],
    isInstaller: true,
  },
];

function decidedLicence(root) {
  const npm = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8')).license;
  const manifest = readFileSync(join(root, 'Cargo.toml'), 'utf8');
  const section = /^\[workspace\.package\]$([\s\S]*?)(?=^\[|(?![\s\S]))/m.exec(manifest)?.[1] ?? '';
  const cargo = /^license\s*=\s*"([^"]+)"/m.exec(section)?.[1];
  if (!npm || !cargo || npm === 'UNLICENSED') {
    throw new CheckFailure('licence not decided: set "license" in package.json and Cargo.toml');
  }
  if (npm !== cargo) {
    throw new CheckFailure(`package.json and Cargo.toml name different licences: ${npm}, ${cargo}`);
  }
  return npm;
}

function releaseFile(path, { owner, repo, version }) {
  return {
    sha256: createHash('sha256').update(readFileSync(path)).digest('hex'),
    address: `https://github.com/${owner}/${repo}/releases/download/v${version}/${encodeURIComponent(basename(path))}`,
  };
}

function fill(folder, { template, output }, values) {
  const text = readFileSync(join(folder, template), 'utf8').replace(
    /@([A-Z0-9_]+)@/g,
    (token, name) => values[name] ?? token,
  );
  const left = /@[A-Z0-9_]+@/.exec(text);
  if (left) throw new CheckFailure(`${template}: the token ${left[0]} is left`);
  return { template, output, text };
}

function requireRelease({ template, text }, { sha256, address }, version) {
  const hashes = text.match(/\b[0-9a-fA-F]{64}\b/g) ?? [];
  if (hashes.length === 0 || hashes.some((hash) => hash !== sha256)) {
    throw new CheckFailure(`${template}: the hash is not the one of the given file`);
  }
  const downloads =
    text
      .replaceAll('#{version}', version)
      .match(/https?:\/\/[^\s"']+\/releases\/download\/[^\s"']+/g) ?? [];
  const other = downloads.find((download) => download !== address);
  if (downloads.length === 0 || other !== undefined) {
    throw new CheckFailure(`${template}: the download is ${other ?? 'missing'}, not ${address}`);
  }
}

function requireWinget({ template, text }, keys) {
  if (text.includes('\t')) throw new CheckFailure(`${template}: has a tab`);
  const missing = keys.filter((key) => !new RegExp(`^\\s*(?:- )?${key}:`, 'm').test(text));
  if (missing.length > 0) throw new CheckFailure(`${template}: ${missing.join(', ')} is missing`);
}

function renderCask(folder, root, release, file, values) {
  const cask = fill(folder, caskFile, { ...values, SHA256: file.sha256 });
  requireRelease(cask, file, release.version);
  const { identifier } = JSON.parse(readFileSync(join(root, 'src-tauri/tauri.conf.json'), 'utf8'));
  if (!cask.text.includes(`"~/Library/Application Support/${identifier}"`)) {
    throw new CheckFailure(`${cask.template}: zap does not name the data folder of the app`);
  }
  return [cask];
}

function renderWinget(folder, root, release, file, values) {
  const filled = { ...values, SHA256: file.sha256, LICENSE: decidedLicence(root) };
  return wingetFiles.map((manifest) => {
    const rendered = fill(folder, manifest, filled);
    requireWinget(rendered, manifest.keys);
    if (manifest.isInstaller) requireRelease(rendered, file, release.version);
    return rendered;
  });
}

function main() {
  const options = readOptions(['version', 'owner', 'repo', 'out'], ['dmg', 'exe', 'templates']);
  const { root, version, owner, repo, out, dmg, exe } = options;
  if (!isSemver(version)) throw new CheckFailure(`${version} is not a semver version`);
  for (const name of [owner, repo]) {
    if (!/^[\w.-]+$/.test(name)) throw new CheckFailure(`${name} is not a GitHub name`);
  }
  if (!dmg && !exe) throw new CheckFailure('missing option --dmg or --exe');

  const folder = options.templates ?? join(root, 'packaging');
  const values = { VERSION: version, OWNER: owner, REPO: repo };
  const files = [
    ...(dmg ? renderCask(folder, root, options, releaseFile(dmg, options), values) : []),
    ...(exe ? renderWinget(folder, root, options, releaseFile(exe, options), values) : []),
  ];
  for (const { output, text } of files) {
    const path = join(out, output);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, text);
  }
  return `${files.length} files in ${out}`;
}

await runAsScript(import.meta.url, main);
