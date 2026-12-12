import { readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const repoRoot = resolve(import.meta.dirname, '..', '..');
const bannedClients = ['reqwest', 'ureq', 'isahc', 'surf', 'attohttpc', 'hyper', 'curl', 'minreq'];

function memberManifests(): string[] {
  const workspace = readFileSync(join(repoRoot, 'Cargo.toml'), 'utf8');
  const members = /members\s*=\s*\[([^\]]*)\]/.exec(workspace)?.[1] ?? '';
  const paths = [...members.matchAll(/"([^"]+)"/g)].map((match) => match[1] as string);
  return [join(repoRoot, 'Cargo.toml'), ...paths.map((path) => join(repoRoot, path, 'Cargo.toml'))];
}

function declaredDependencies(manifest: string): string[] {
  const names: string[] = [];
  let inDependencies = false;
  for (const raw of manifest.split('\n')) {
    const line = raw.trim();
    const header = /^\[(.+)\]$/.exec(line);
    if (header) {
      const section = header[1] as string;
      const table = /(?:^|\.)(?:dev-|build-)?dependencies\.([\w-]+)$/.exec(section);
      if (table) names.push(table[1] as string);
      inDependencies = /(?:^|\.)(?:dev-|build-)?dependencies$/.test(section);
      continue;
    }
    if (inDependencies) {
      const key = /^([\w-]+)\s*(?:=|\.)/.exec(line);
      if (key) names.push(key[1] as string);
    }
    const renamed = /\bpackage\s*=\s*"([\w-]+)"/.exec(line);
    if (renamed) names.push(renamed[1] as string);
  }
  return names;
}

describe('declaredDependencies', () => {
  it('reads inline, dotted and table dependencies and renames', () => {
    const manifest = [
      '[dependencies]',
      'serde = "1"',
      'tokio = { version = "1" }',
      'reqwest.workspace = true',
      "[target.'cfg(unix)'.dependencies]",
      'ureq = "3"',
      '[dev-dependencies.isahc]',
      'version = "1"',
      '[build-dependencies]',
      'client = { package = "surf", version = "2" }',
      '[package]',
      'name = "hyper"',
    ].join('\n');
    expect(declaredDependencies(manifest)).toEqual([
      'serde',
      'tokio',
      'reqwest',
      'ureq',
      'isahc',
      'client',
      'surf',
    ]);
  });
});

describe('workspace manifests', () => {
  it('lists the root and three members', () => {
    expect(memberManifests()).toHaveLength(4);
  });

  it.each(memberManifests())('%s declares no HTTP client crate', (path) => {
    const declared = declaredDependencies(readFileSync(path, 'utf8'));
    expect(declared.filter((name) => bannedClients.includes(name))).toEqual([]);
  });
});
