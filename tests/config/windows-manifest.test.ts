import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const tauriRoot = resolve(import.meta.dirname, '..', '..', 'src-tauri');
const manifest = readFileSync(resolve(tauriRoot, 'windows-app-manifest.xml'), 'utf8');
const buildScript = readFileSync(resolve(tauriRoot, 'build.rs'), 'utf8');
const tauriConf = readFileSync(resolve(tauriRoot, 'tauri.conf.json'), 'utf8');

function unbalancedTag(xml: string): string | null {
  const stack: string[] = [];
  for (const match of xml.matchAll(/<(\/?)([\w:]+)((?:[^>"]|"[^"]*")*?)(\/?)>/g)) {
    const [, closing, name, , selfClosing] = match;
    if (selfClosing) continue;
    if (!closing) {
      stack.push(name as string);
    } else if (stack.pop() !== name) {
      return name as string;
    }
  }
  return stack.length === 0 ? null : (stack.at(-1) as string);
}

describe('windows-app-manifest.xml', () => {
  it('is balanced and has one assembly root', () => {
    expect(unbalancedTag(manifest)).toBeNull();
    expect(manifest.match(/<assembly\b/g)).toHaveLength(1);
    expect(manifest).toContain('manifestVersion="1.0"');
  });

  it('declares Per-Monitor-V2 awareness, with the older value as the fallback', () => {
    expect(manifest).toMatch(
      /<dpiAwareness xmlns="http:\/\/schemas\.microsoft\.com\/SMI\/2016\/WindowsSettings">PerMonitorV2(?:,PerMonitor)?<\/dpiAwareness>/,
    );
    expect(manifest).toMatch(
      /<dpiAware xmlns="http:\/\/schemas\.microsoft\.com\/SMI\/2005\/WindowsSettings">true\/pm<\/dpiAware>/,
    );
    expect(manifest).toContain('<application xmlns="urn:schemas-microsoft-com:asm.v3">');
  });

  it('keeps the Common Controls v6 dependency that the default manifest of tauri-build has', () => {
    expect(manifest).toContain('name="Microsoft.Windows.Common-Controls"');
    expect(manifest).toContain('version="6.0.0.0"');
    expect(manifest).toContain('publicKeyToken="6595b64144ccf1df"');
  });

  it('asks for no administrator rights and says so', () => {
    expect(manifest).not.toMatch(
      /requestedExecutionLevel[^>]*(?:requireAdministrator|highestAvailable)/,
    );
    expect(manifest).toMatch(/<requestedExecutionLevel level="asInvoker" uiAccess="false" \/>/);
    expect(manifest.match(/requestedExecutionLevel/g)).toHaveLength(1);
  });
});

describe('build.rs', () => {
  it('replaces the default manifest with this one, once', () => {
    expect(buildScript).toContain('include_str!("windows-app-manifest.xml")');
    expect(buildScript).toContain('tauri_build::WindowsAttributes::new()');
    expect(buildScript.match(/\.app_manifest\(/g)).toHaveLength(2);
    expect(buildScript).toMatch(
      /\.windows_attributes\(\s*tauri_build::WindowsAttributes::new\(\)\s*\.app_manifest\(include_str!\("windows-app-manifest\.xml"\)\)/,
    );
  });

  it('keeps the command list of the permission manifest', () => {
    expect(buildScript).toContain(
      '.app_manifest(tauri_build::AppManifest::new().commands(COMMANDS))',
    );
  });

  it('reruns when the manifest file changes', () => {
    expect(buildScript).toContain('cargo:rerun-if-changed=windows-app-manifest.xml');
  });
});

describe('tauri.conf.json', () => {
  it('has no second place that sets the DPI mode', () => {
    expect(tauriConf).not.toMatch(/dpi/i);
  });
});
