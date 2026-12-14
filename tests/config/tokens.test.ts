import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const repoRoot = resolve(import.meta.dirname, '..', '..');
const styles = (name: string): string =>
  readFileSync(resolve(repoRoot, 'src', 'styles', name), 'utf8');

const upperHex = (hex: string): string => hex.toLocaleUpperCase('en-US');

function declarations(css: string): Map<string, string[]> {
  const found = new Map<string, string[]>();
  for (const match of css.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)) {
    const [, name, value] = match;
    if (name === undefined || value === undefined) continue;
    const normalized = value.trim().replace(/#[0-9a-f]{3,8}\b/gi, upperHex);
    found.set(name, [...(found.get(name) ?? []), normalized]);
  }
  return found;
}

function splitSupports(css: string): { base: string; supports: string } {
  const at = css.indexOf('@supports');
  return at < 0 ? { base: css, supports: '' } : { base: css.slice(0, at), supports: css.slice(at) };
}

const designTokens: Record<string, string> = {
  '--accent': '#F2B544',
  '--color-accent': 'var(--accent)',
  '--color-accent-tint': '#2A2620',
  '--color-accent-hover': '#FFD27A',
  '--color-on-accent': '#16171B',
  '--surface-chrome': '#1B1C21',
  '--surface-panel': '#1F2026',
  '--surface-control': '#2C2E36',
  '--surface-selected': '#33353D',
  '--surface-sunken': '#16171B',
  '--surface-canvas': '#141519',
  '--surface-segment-on': '#45474F',
  '--border-strong': '#3A3C44',
  '--border-subtle': '#2E3038',
  '--border-panel': '#33353D',
  '--grip': '#4A4C55',
  '--text-primary': '#ECECEF',
  '--text-secondary': '#B8B9C0',
  '--text-secondary-alt': '#C9CAD0',
  '--text-tertiary': '#D6D7DC',
  '--text-muted': '#9A9BA3',
  '--text-disabled': '#6B6D75',
  '--danger-border': '#5A2F35',
  '--danger-text': '#FF8A90',
  '--warning-text': '#FFB27A',
  '--link': '#6EA8FE',
  '--success': '#3DD68C',
  '--annot-gold': '#F2B544',
  '--annot-red': '#FF5A5F',
  '--annot-blue': '#4C9AFF',
  '--annot-green': '#3DD68C',
  '--annot-black': '#111214',
  '--swatch-ring': '#55575F',
  '--handle-fill': '#FFFFFF',
  '--close-bg': 'rgba(22, 23, 27, 0.75)',
  '--scrim': 'rgba(10, 11, 14, 0.55)',
  '--r-2': '2px',
  '--r-3': '3px',
  '--r-4': '4px',
  '--r-5': '5px',
  '--r-6': '6px',
  '--r-8': '8px',
  '--r-10': '10px',
  '--r-12': '12px',
  '--r-14': '14px',
  '--r-16': '16px',
  '--r-22': '22px',
  '--r-pill': '999px',
  '--shadow-toolbar': '0 12px 30px rgba(0, 0, 0, 0.45)',
  '--shadow-card': '0 18px 40px rgba(0, 0, 0, 0.45)',
  '--font-ui': "'Inter', system-ui, sans-serif",
  '--font-mono': "'JetBrains Mono', ui-monospace, monospace",
  '--hit-36': '36px',
  '--hit-40': '40px',
  '--hit-44': '44px',
  '--motion-in': '160ms',
  '--motion-out': '120ms',
  '--motion-ease': 'cubic-bezier(0.2, 0, 0, 1)',
};

const listedHex = [
  '#ECECEF',
  '#9A9BA3',
  '#B8B9C0',
  '#1B1C21',
  '#1F2026',
  '#2C2E36',
  '#33353D',
  '#16171B',
  '#3A3C44',
  '#2E3038',
  '#F2B544',
  '#FF5A5F',
  '#4C9AFF',
  '#3DD68C',
  '#111214',
  '#141519',
  '#45474F',
  '#4A4C55',
  '#2A2620',
  '#5A2F35',
  '#FF8A90',
  '#FFB27A',
  '#6EA8FE',
  '#6B6D75',
];

describe('tokens.css', () => {
  it('accent-single-source', () => {
    const css = styles('tokens.css');
    const { base, supports } = splitSupports(css);
    expect(declarations(css).get('--accent')).toEqual(['#F2B544']);
    const baseDecls = declarations(base);
    expect(baseDecls.get('--color-accent')).toEqual(['var(--accent)']);
    expect(baseDecls.get('--color-accent-tint')).toEqual(['#2A2620']);
    expect(baseDecls.get('--color-accent-hover')).toEqual(['#FFD27A']);
    expect(supports).toMatch(/^@supports \(color: color-mix\(in srgb, red 50%, blue\)\)/);
    expect(declarations(supports).get('--color-accent-tint')).toEqual([
      'color-mix(in srgb, var(--accent) 9%, var(--surface-sunken))',
    ]);
  });

  it('listed-hex-present', () => {
    const css = styles('tokens.css');
    const missing = listedHex.filter((hex) => !new RegExp(`${hex}\\b`, 'i').test(css));
    expect(missing).toEqual([]);
  });

  it('declares every design token once in the base block with its design value', () => {
    const base = declarations(splitSupports(styles('tokens.css')).base);
    for (const [name, value] of Object.entries(designTokens)) {
      expect(base.get(name), name).toEqual([value]);
    }
  });

  it('only uses logical properties for box offsets', () => {
    const physical =
      /\b(?:margin|padding|border)-(?:left|right|top|bottom)\b|(?:^|[\s;{])(?:left|right|top|bottom)\s*:|text-align:\s*(?:left|right)/m;
    for (const name of ['tokens.css', 'fonts.css', 'base.css']) {
      expect(styles(name), name).not.toMatch(physical);
    }
  });
});

describe('fonts.css', () => {
  it('declares both bundled faces from local files only', () => {
    const css = styles('fonts.css');
    const faces = [...css.matchAll(/@font-face\s*\{([^}]*)\}/g)].map((m) => m[1] ?? '');
    expect(faces).toHaveLength(2);
    const inter = faces.find((f) => f.includes("font-family: 'Inter'"));
    const mono = faces.find((f) => f.includes("font-family: 'JetBrains Mono'"));
    expect(inter).toContain("url('../assets/fonts/InterVariable.woff2') format('woff2')");
    expect(inter).toContain('font-weight: 100 900');
    expect(inter).toContain('font-display: block');
    expect(mono).toContain("url('../assets/fonts/JetBrainsMono-Regular.woff2') format('woff2')");
    expect(mono).toContain('font-weight: 400');
    expect(css).not.toMatch(/https?:|\/\/|local\(/);
  });
});

describe('base.css', () => {
  it('imports tokens and fonts and sets the global focus-visible ring', () => {
    const css = styles('base.css');
    expect(css).toContain("@import './tokens.css';");
    expect(css).toContain("@import './fonts.css';");
    const ring = /:focus-visible\s*\{([^}]*)\}/.exec(css)?.[1] ?? '';
    expect(ring).toContain('outline: 2px solid var(--color-accent)');
    expect(ring).toContain('outline-offset: 2px');
  });

  it('uses the ui font and token colours on the document', () => {
    const css = styles('base.css');
    expect(css).toMatch(/font-family:\s*var\(--font-ui\)/);
    expect(css).toMatch(/color:\s*var\(--text-primary\)/);
  });
});
