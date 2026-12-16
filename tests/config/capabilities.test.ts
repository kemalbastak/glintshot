import { readFileSync, readdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const tauriDir = resolve(import.meta.dirname, '..', '..', 'src-tauri');
const capabilityDir = resolve(tauriDir, 'capabilities');

interface Capability {
  identifier: string;
  windows: string[];
  permissions: string[];
}

const capabilities: Capability[] = readdirSync(capabilityDir)
  .filter((file) => file.endsWith('.json'))
  .sort()
  .map((file) => JSON.parse(readFileSync(resolve(capabilityDir, file), 'utf8')) as Capability);

const buildCommands = [
  ...readFileSync(resolve(tauriDir, 'build.rs'), 'utf8').matchAll(/"([a-z_]+)"/g),
].map((match) => match[1] ?? '');

const permissionId = (command: string): string => `allow-${command.replaceAll('_', '-')}`;

const FORBIDDEN = [
  'fs:',
  'dialog:',
  'clipboard-manager:',
  'global-shortcut:',
  'autostart:',
  'updater:',
  'opener:',
  'shell:',
  'core:window:',
  'core:webview:',
];
const EVENTS = ['core:event:allow-listen', 'core:event:allow-unlisten'];
const SHARED = ['allow-app-info', 'allow-report-frontend-error'];
const EXPECTED: Record<string, string[]> = {
  overlay: [
    'allow-overlay-ready',
    'allow-overlay-painted',
    'allow-overlay-cancel',
    'allow-overlay-claim-selection',
    'allow-overlay-finish',
    'allow-insert-image-pick',
    'allow-remember-tool-state',
  ],
  'quick-card': [
    'allow-quick-card-ready',
    'allow-quick-card-action',
    'allow-quick-card-hover',
    'allow-quick-card-layout',
    'allow-quick-card-hide',
    'allow-quick-card-drag',
    'allow-toast-action',
    'allow-toast-dismiss',
  ],
  settings: [
    'allow-settings-get',
    'allow-settings-update',
    'allow-pick-save-folder',
    'allow-shortcut-recording',
    'allow-permission-status',
    'allow-open-screen-recording-settings',
    'allow-updater-state',
    'allow-updater-check',
    'allow-updater-download',
    'allow-updater-install',
    'allow-clipboard-overview',
    'allow-clipboard-clear',
    'allow-running-apps',
    'allow-pick-excluded-app',
    'allow-open-pasteboard-settings',
    'allow-open-link',
  ],
  editor: [
    'allow-editor-open',
    'allow-editor-painted',
    'allow-editor-dirty',
    'allow-editor-export',
    'allow-editor-close',
    'allow-insert-image-pick',
    'allow-remember-tool-state',
  ],
  onboarding: [
    'allow-permission-status',
    'allow-request-screen-recording',
    'allow-open-screen-recording-settings',
    'allow-onboarding-close',
    'allow-onboarding-restart',
  ],
  pin: [
    'allow-pin-open',
    'allow-pin-drag-start',
    'allow-pin-zoom',
    'allow-pin-menu',
    'allow-pin-action',
  ],
  shelf: [
    'allow-shelf-ready',
    'allow-shelf-close',
    'allow-shelf-open-settings',
    'allow-shelf-painted',
    'allow-shelf-hidden',
    'allow-shelf-items',
    'allow-shelf-file-status',
    'allow-shelf-paste',
    'allow-shelf-pin',
    'allow-shelf-delete',
    'allow-shelf-reveal',
    'allow-shelf-preview',
    'allow-shelf-preview-frame',
    'allow-shelf-copy-text',
    'allow-shelf-edit',
    'allow-shelf-resize',
    'allow-shelf-set-position',
    'allow-shelf-section-create',
    'allow-shelf-section-rename',
    'allow-shelf-section-delete',
    'allow-shelf-section-move',
    'allow-shelf-set-section',
    'allow-shelf-queue-toggle',
    'allow-shelf-queue-clear',
    'allow-shelf-queue-paste',
  ],
};

function matches(pattern: string, label: string): boolean {
  const escaped = pattern.replace(/[.+?^${}()|[\]\\]/g, '\\$&').replaceAll('*', '.*');
  return new RegExp(`^${escaped}$`).test(label);
}

describe('capabilities', () => {
  it('has one file per window kind', () => {
    expect(capabilities.map((c) => c.identifier).sort()).toEqual(Object.keys(EXPECTED).sort());
  });

  it.each(Object.entries(EXPECTED))('%s grants exactly its design permissions', (id, own) => {
    const capability = capabilities.find((c) => c.identifier === id);
    expect([...(capability?.permissions ?? [])].sort()).toEqual(
      [...EVENTS, ...own, ...SHARED].sort(),
    );
  });

  it('grants no plugin, window or webview permission to any window', () => {
    for (const capability of capabilities) {
      for (const permission of capability.permissions) {
        expect(
          FORBIDDEN.some((prefix) => permission.startsWith(prefix)),
          permission,
        ).toBe(false);
        expect(permission.startsWith('core:') ? EVENTS.includes(permission) : true).toBe(true);
        expect(permission).not.toMatch(/^clipboard-manager:allow-read/);
      }
    }
    const overlay = capabilities.find((c) => c.identifier === 'overlay');
    expect(overlay?.permissions.some((p) => p.includes('dialog'))).toBe(false);
  });

  it.each([
    'overlay-0',
    'overlay-1',
    'overlay-42',
    'quick-card',
    'settings',
    'onboarding',
    'editor-1',
    'editor-42',
    'pin-1',
    'pin-42',
    'shelf',
    'shelf-2',
  ])('window %s is matched by exactly one capability', (label) => {
    const matched = capabilities.filter((c) => c.windows.some((w) => matches(w, label)));
    expect(matched).toHaveLength(1);
  });

  it.each(['editor', 'pin'])('gives a malformed %s label its own capability only', (kind) => {
    const mod = readFileSync(resolve(tauriDir, 'src/commands/mod.rs'), 'utf8');
    for (const label of [`${kind}-x`, `${kind}-`, `${kind}-01`]) {
      const matched = capabilities.filter((c) => c.windows.some((w) => matches(w, label)));
      expect(matched.map((c) => c.identifier)).toEqual([kind]);
      expect(mod).toContain(`"${label}",`);
    }
  });

  it.each([
    'main',
    'rogue',
    'Settings',
    'editor',
    'editors-1',
    'Editor-1',
    'pin',
    'pins-1',
    'Pin-1',
    'Shelf',
    'shelf-1',
    'shelf-3',
    'shelf ',
  ])('unknown window %s gets no capability', (label) => {
    expect(capabilities.filter((c) => c.windows.some((w) => matches(w, label)))).toHaveLength(0);
  });

  it('maps every app permission to a build.rs command and every command to a window', () => {
    expect(buildCommands).toHaveLength(71);
    const granted = new Set(
      capabilities.flatMap((c) => c.permissions).filter((p) => p.startsWith('allow-')),
    );
    expect([...granted].sort()).toEqual(buildCommands.map(permissionId).sort());
  });

  it('uses the permission identifiers generated by tauri-build', () => {
    const manifests = JSON.parse(
      readFileSync(resolve(tauriDir, 'gen/schemas/acl-manifests.json'), 'utf8'),
    ) as Record<string, { permissions: Record<string, unknown> }>;
    const generated = Object.keys(manifests['__app-acl__']?.permissions ?? {});
    for (const command of buildCommands) expect(generated).toContain(permissionId(command));
  });
});
