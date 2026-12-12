import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { mount } from '@vue/test-utils';
import { describe, expect, it } from 'vitest';
import type { Box } from '../../../src/annotation';
import { createAppI18n } from '../../../src/i18n';
import { GlintError } from '../../../src/ipc/errors';
import ErrorBanner from '../../../src/windows/overlay/components/ErrorBanner.vue';
import SelectionChrome from '../../../src/windows/overlay/components/SelectionChrome.vue';
import SizeLabel from '../../../src/windows/overlay/components/SizeLabel.vue';
import WindowHighlight from '../../../src/windows/overlay/components/WindowHighlight.vue';

const monitor: Box = { x: 0, y: 0, width: 1000, height: 800 };
const accentLine = ['1.5px', 'solid', 'var(--color-accent)'];
const componentDir = resolve(import.meta.dirname, '../../../src/windows/overlay');
const source = (file: string): string => readFileSync(resolve(componentDir, file), 'utf8');
const en = () => ({ global: { plugins: [createAppI18n('en')] } });

function boxOf(element: Element): Box {
  const { left, top, width, height } = (element as HTMLElement).style;
  const [x = NaN, y = NaN, w = NaN, h = NaN] = [left, top, width, height].map(parseFloat);
  return { x, y, width: w, height: h };
}

describe('selection chrome', () => {
  it('chrome-css-vars-8-handles', () => {
    const rect = { x: 400, y: 210, width: 560, height: 340 };
    const wrapper = mount(SelectionChrome, { props: { rect, monitor } });
    const outline = wrapper.get('.outline');
    expect(boxOf(outline.element)).toEqual(rect);
    const line = (outline.element as HTMLElement).style;
    expect([line.outlineWidth, line.outlineStyle, line.outlineColor]).toEqual(accentLine);

    const handles = wrapper.findAll('.handle');
    expect(handles).toHaveLength(8);
    for (const { element } of handles) {
      const { style } = element as HTMLElement;
      expect([style.width, style.height, style.borderRadius]).toEqual([
        '10px',
        '10px',
        'var(--r-2)',
      ]);
      expect(style.background).toBe('var(--handle-fill)');
      expect([style.borderWidth, style.borderStyle, style.borderColor]).toEqual(accentLine);
    }
    const centres = handles.map(({ element }) => {
      const box = boxOf(element);
      return `${box.x + 5},${box.y + 5}`;
    });
    expect(new Set(centres)).toEqual(
      new Set([
        '400,210',
        '680,210',
        '960,210',
        '960,380',
        '960,550',
        '680,550',
        '400,550',
        '400,380',
      ]),
    );
  });

  it('dims everything but the selection without overlaps', () => {
    const rect = { x: 100, y: 50, width: 300, height: 200 };
    const wrapper = mount(SelectionChrome, { props: { rect, monitor } });
    const dims = wrapper.findAll('.scrim');
    for (const { element } of dims) {
      expect((element as HTMLElement).style.background).toBe('var(--scrim)');
    }
    const boxes = dims.map(({ element }) => boxOf(element));
    const covering = (x: number, y: number): number =>
      boxes.filter((b) => x >= b.x && x < b.x + b.width && y >= b.y && y < b.y + b.height).length;
    for (let x = 0; x < monitor.width; x += 50) {
      for (let y = 0; y < monitor.height; y += 50) {
        const selected = x >= 100 && x < 400 && y >= 50 && y < 250;
        expect(covering(x, y), `${x},${y}`).toBe(selected ? 0 : 1);
      }
    }
  });

  it('dims the whole monitor without a selection', () => {
    const wrapper = mount(SelectionChrome, { props: { rect: null, monitor } });
    expect(wrapper.findAll('.scrim').map(({ element }) => boxOf(element))).toEqual([monitor]);
    expect(wrapper.findAll('.handle')).toHaveLength(0);
  });
});

describe('window highlight', () => {
  it('outlines and undims the window like a selection, without handles', () => {
    const rect = { x: 100, y: 50, width: 300, height: 200 };
    const highlight = mount(WindowHighlight, { props: { rect, monitor } });
    const selected = mount(SelectionChrome, { props: { rect, monitor } });
    expect(highlight.attributes('aria-hidden')).toBe('true');
    expect(highlight.findAll('.handle')).toHaveLength(0);
    for (const part of ['.outline', '.scrim']) {
      const styles = (wrapper: typeof highlight | typeof selected) =>
        wrapper.findAll(part).map(({ element }) => (element as HTMLElement).style.cssText);
      expect(styles(highlight).length, part).toBeGreaterThan(0);
      expect(styles(highlight), part).toEqual(styles(selected));
    }
  });
});

describe('size label', () => {
  const label = (selection: Box, scale: number) =>
    mount(SizeLabel, { props: { selection, scale, monitor }, ...en() });

  it('shows physical pixels and flips inside near the top edge', () => {
    const above = label({ x: 400, y: 420, width: 1120, height: 680 }, 2);
    expect(above.text()).toBe('1120 × 680 px');
    expect(boxOf(above.element)).toMatchObject({ x: 200, y: 176 });
    const flipped = label({ x: 400, y: 62, width: 1120, height: 680 }, 2);
    expect(boxOf(flipped.element)).toMatchObject({ x: 206, y: 37 });
  });

  it('size-chip-art2-colours', () => {
    const css = source('components/SizeLabel.vue');
    expect(css).toMatch(/background:\s*var\(--surface-sunken\)/);
    expect(css).toMatch(/color:\s*var\(--text-primary\)/);
    expect(css).toMatch(/border-radius:\s*var\(--r-6\)/);
    expect(css).toMatch(/font-size:\s*13px/);
    expect(css).toMatch(/font-weight:\s*600/);
  });
});

describe('overlay text', () => {
  it('keeps chrome out of text selection and text fields selectable', () => {
    const css = source('OverlayApp.vue');
    expect(css).toMatch(/\.overlay\s*\{[^}]*-webkit-user-select:\s*none;[^}]*user-select:\s*none;/);
    expect(css).toMatch(
      /\.overlay\s+:is\(input,\s*textarea\)\s*\{[^}]*-webkit-user-select:\s*text;/,
    );
  });

  it('announces an error in the active locale', () => {
    const error = new GlintError('too-large', 'error.too-large', {});
    const wrapper = mount(ErrorBanner, {
      props: { error },
      global: { plugins: [createAppI18n('tr')] },
    });
    expect(wrapper.get('[role="alert"]').text()).toBe('Görüntü çok büyük.');
  });
});
