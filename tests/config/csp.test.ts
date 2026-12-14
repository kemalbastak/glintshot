import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const repoRoot = resolve(import.meta.dirname, '..', '..');

interface Security {
  capabilities: string[];
  freezePrototype: boolean;
  csp: string;
  devCsp: string;
}
interface TauriConf {
  app: { windows: unknown[]; withGlobalTauri: boolean; security: Security };
}

const conf = JSON.parse(
  readFileSync(resolve(repoRoot, 'src-tauri/tauri.conf.json'), 'utf8'),
) as TauriConf;
const security = conf.app.security;

function directives(csp: string): Map<string, string[]> {
  return new Map(
    csp
      .split(';')
      .map((part) => part.trim().split(/\s+/))
      .filter((tokens) => tokens.length > 0 && tokens[0] !== '')
      .map(([name, ...sources]) => [name ?? '', sources]),
  );
}

const ALLOWED_HTTP_HOSTS = new Set(['ipc.localhost', 'glintshot.localhost']);

describe('tauri.conf.json security', () => {
  it.each([
    ['csp', security.csp],
    ['devCsp', security.devCsp],
  ])('%s lists both custom-scheme origins for images and frames', (_name, csp) => {
    const parsed = directives(csp);
    for (const directive of ['img-src', 'connect-src']) {
      expect(parsed.get(directive)).toEqual(
        expect.arrayContaining(['glintshot:', 'http://glintshot.localhost']),
      );
    }
    expect(parsed.get('connect-src')).toEqual(
      expect.arrayContaining(['ipc:', 'http://ipc.localhost']),
    );
    expect(parsed.get('script-src')).toEqual(["'self'"]);
    expect(parsed.get('default-src')).toEqual(["'self'"]);
  });

  it.each([
    ['csp', security.csp],
    ['devCsp', security.devCsp],
  ])('%s has no remote http(s) origin', (_name, csp) => {
    const hosts = [...csp.matchAll(/https?:\/\/([^\s;/]+)/g)].map((match) => match[1]);
    expect(hosts.length).toBeGreaterThan(0);
    for (const host of hosts) expect(ALLOWED_HTTP_HOSTS.has(host ?? '')).toBe(true);
    expect(csp).not.toMatch(/\*|'unsafe-eval'|wss?:\/\/(?!localhost:1420)/);
  });

  it('release csp locks objects, base and framing', () => {
    const parsed = directives(security.csp);
    expect(parsed.get('object-src')).toEqual(["'none'"]);
    expect(parsed.get('base-uri')).toEqual(["'none'"]);
    expect(parsed.get('frame-ancestors')).toEqual(["'none'"]);
    expect(security.csp).not.toContain('ws://');
  });

  it('enables exactly the seven capabilities, frozen prototypes and no static windows', () => {
    expect(security.capabilities).toEqual([
      'overlay',
      'quick-card',
      'settings',
      'onboarding',
      'editor',
      'pin',
      'shelf',
    ]);
    expect(security.freezePrototype).toBe(true);
    expect(conf.app.windows).toEqual([]);
    expect(conf.app.withGlobalTauri).toBe(false);
  });
});
