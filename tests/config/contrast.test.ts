import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const tokensCss = readFileSync(
  resolve(import.meta.dirname, '..', '..', 'src', 'styles', 'tokens.css'),
  'utf8',
);
const base = tokensCss.slice(0, Math.max(0, tokensCss.indexOf('@supports')) || undefined);

function token(name: string): string {
  const match = new RegExp(`${name}\\s*:\\s*([^;]+);`).exec(base);
  const raw = match?.[1]?.trim();
  if (raw === undefined) throw new Error(`token ${name} missing`);
  const reference = /^var\((--[\w-]+)\)$/.exec(raw);
  return reference?.[1] === undefined ? raw : token(reference[1]);
}

function luminance(hex: string): number {
  const channels = [1, 3, 5].map((at) => parseInt(hex.slice(at, at + 2), 16) / 255);
  const [r = 0, g = 0, b = 0] = channels.map((v) =>
    v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4,
  );
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function ratio(foreground: string, background: string): number {
  const a = luminance(token(foreground));
  const b = luminance(token(background));
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
}

const textOnSurfaces: Array<[string, string[]]> = [
  [
    '--text-primary',
    [
      '--surface-panel',
      '--surface-chrome',
      '--surface-control',
      '--surface-selected',
      '--surface-sunken',
      '--surface-canvas',
    ],
  ],
  [
    '--text-secondary',
    ['--surface-panel', '--surface-chrome', '--surface-control', '--surface-selected'],
  ],
  [
    '--text-secondary-alt',
    ['--surface-panel', '--surface-chrome', '--surface-control', '--surface-selected'],
  ],
  ['--text-tertiary', ['--surface-panel', '--surface-chrome']],
  ['--text-muted', ['--surface-panel', '--surface-chrome', '--surface-control']],
  ['--danger-text', ['--surface-panel', '--surface-chrome', '--surface-control']],
  ['--warning-text', ['--surface-panel', '--surface-chrome', '--surface-control']],
  ['--link', ['--surface-panel', '--surface-chrome', '--surface-control', '--surface-selected']],
  ['--success', ['--surface-panel', '--surface-chrome']],
  ['--color-accent', ['--surface-panel', '--surface-chrome', '--color-accent-tint']],
  ['--color-on-accent', ['--color-accent', '--color-accent-hover']],
];

const uiOnSurfaces: Array<[string, string[]]> = [
  ['--text-muted', ['--surface-panel']],
  ['--text-primary', ['--surface-control', '--surface-selected']],
  ['--handle-fill', ['--surface-sunken']],
  [
    '--color-accent',
    [
      '--surface-panel',
      '--surface-chrome',
      '--surface-control',
      '--surface-selected',
      '--surface-sunken',
      '--surface-canvas',
    ],
  ],
];

describe('token contrast', () => {
  it('computes the WCAG ratio', () => {
    expect(ratio('--handle-fill', '--annot-black')).toBeGreaterThan(18);
  });

  it.each(textOnSurfaces)('text %s reaches 4.5:1', (foreground, backgrounds) => {
    for (const background of backgrounds) {
      expect(
        ratio(foreground, background),
        `${foreground} on ${background}`,
      ).toBeGreaterThanOrEqual(4.5);
    }
  });

  it.each(uiOnSurfaces)('ui %s reaches 3:1', (foreground, backgrounds) => {
    for (const background of backgrounds) {
      expect(
        ratio(foreground, background),
        `${foreground} on ${background}`,
      ).toBeGreaterThanOrEqual(3);
    }
  });
});
