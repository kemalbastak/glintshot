import { mount } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createAppI18n, type AppLocale } from '../../../src/i18n';
import type { Platform } from '../../../src/ipc/types';
import BottomBar from '../../../src/windows/editor/components/BottomBar.vue';
import CropBar from '../../../src/windows/editor/components/CropBar.vue';
import EditorToolbar from '../../../src/windows/editor/components/EditorToolbar.vue';
import InlineToast from '../../../src/windows/editor/components/InlineToast.vue';
import { initialState, type EditorNotice } from '../../../src/windows/editor/session';
import { accessibleName, missingAccessibleNames } from '../../setup/a11y';
import { failure } from '../../setup/editor';
import { boxOf } from '../../setup/shapes';

afterEach(() => {
  document.body.replaceChildren();
});

const within = (locale: AppLocale = 'en') => ({
  global: { plugins: [createAppI18n(locale)] },
  attachTo: document.body,
});

const sliderOf = (wrapper: ReturnType<typeof toolbar>) =>
  wrapper.get<HTMLInputElement>('input[type="range"]');

function toolbar(over: Partial<typeof initialState.snapshot> = {}, locale: AppLocale = 'en') {
  return mount(EditorToolbar, {
    props: {
      snapshot: { ...initialState.snapshot, ...over },
      windowBox: boxOf(0, 0, 1000, 700),
    },
    ...within(locale),
  });
}

const names = (wrapper: { findAll(selector: string): Array<{ element: Element }> }) =>
  wrapper.findAll('button').map(({ element }) => accessibleName(element));

describe('editor toolbar', () => {
  it('holds the tools, colours, stroke and history in the order of the design', () => {
    const controls = (wrapper: ReturnType<typeof toolbar>) =>
      wrapper.findAll('button, input').map(({ element }) => accessibleName(element));
    expect(controls(toolbar())).toEqual([
      ...['Select', 'Arrow', 'Rectangle', 'Ellipse', 'Line', 'Pen', 'Text', 'Highlighter'],
      ...['Mosaic', 'Numbered step', 'Insert image', 'Crop'],
      ...['Gold', 'Red', 'Blue', 'Green', 'Black', 'Color and stroke'],
      ...['Thickness', 'Undo', 'Redo'],
    ]);
    expect(controls(toolbar({}, 'tr'))).toEqual([
      ...['Seç', 'Ok', 'Dikdörtgen', 'Elips', 'Çizgi', 'Kalem', 'Metin', 'Vurgu kalemi'],
      ...['Mozaik', 'Numaralı adım', 'Resim ekle', 'Kırp'],
      ...['Altın', 'Kırmızı', 'Mavi', 'Yeşil', 'Siyah', 'Renk ve kalınlık'],
      ...['Kalınlık', 'Geri al', 'Yinele'],
    ]);
  });

  it('offers the arrow styles after the stroke, only for a selected arrow', async () => {
    expect(toolbar({ selected: 4 }).find('[aria-label="Arrow style"]').exists()).toBe(false);
    const wrapper = toolbar({ selected: 4, selectedArrow: 'double' });
    expect(names(wrapper).slice(-6)).toEqual([
      ...['Color and stroke', 'Straight', 'Curved', 'Double-headed', 'Undo', 'Redo'],
    ]);
    const buttons = wrapper.get('[aria-label="Arrow style"]').findAll('button');
    expect(buttons.map((b) => b.attributes('aria-pressed'))).toEqual(['false', 'false', 'true']);
    for (const button of buttons) await button.trigger('click');
    expect(wrapper.emitted('arrowStyle')).toEqual([['straight'], ['curved'], ['double']]);
  });

  it('is a named toolbar without unnamed controls', () => {
    for (const [locale, name] of [
      ['en', 'Editor tools'],
      ['tr', 'Düzenleyici araçları'],
    ] as const) {
      const { element } = toolbar({}, locale).get('[role="toolbar"]');
      expect(accessibleName(element)).toBe(name);
      expect(missingAccessibleNames(element)).toEqual([]);
    }
  });

  it('shows the active tool, colour and stroke', () => {
    const style = { ...initialState.snapshot.style, color: '#ff5a5f', stroke: 7 } as const;
    const wrapper = toolbar({ tool: 'crop', style });
    const pressed = wrapper.findAll('[aria-pressed="true"]');
    expect(pressed.map(({ element }) => accessibleName(element))).toEqual(['Crop', 'Red']);
    expect(sliderOf(wrapper).element.value).toBe('7');
    expect(sliderOf(wrapper).attributes()).toMatchObject({
      min: '1',
      max: '60',
      'aria-valuetext': '7 pt',
    });
  });

  it('shows the thickness of the selected shape before the one of the style', async () => {
    const wrapper = toolbar({ selected: 4, selectedStroke: 12 });
    expect(sliderOf(wrapper).element.value).toBe('12');
    sliderOf(wrapper).element.value = '20';
    await sliderOf(wrapper).trigger('input');
    expect(wrapper.emitted('strokeInput')).toEqual([[20]]);
    expect(wrapper.emitted('stroke')).toBeUndefined();
  });

  it('emits one intent per control', async () => {
    const wrapper = toolbar({ canUndo: true, canRedo: true });
    for (const button of wrapper.findAll('button')) await button.trigger('click');
    await sliderOf(wrapper).setValue('60');
    expect(wrapper.emitted('tool')?.flat()).toEqual([
      ...['select', 'arrow', 'rect', 'ellipse', 'line', 'pen', 'text', 'highlighter'],
      ...['mosaic', 'step', 'image', 'crop'],
    ]);
    expect(wrapper.emitted('color')).toHaveLength(5);
    expect(wrapper.emitted('stroke')).toEqual([[60]]);
    expect(wrapper.emitted('undo')).toHaveLength(1);
    expect(wrapper.emitted('redo')).toHaveLength(1);
  });

  it('disables undo and redo without history', () => {
    const disabled = toolbar().findAll('button:disabled');
    expect(disabled.map(({ element }) => accessibleName(element))).toEqual(['Undo', 'Redo']);
  });
});

describe('bottom bar', () => {
  function bar(over: object = {}, locale: AppLocale = 'en') {
    const props = {
      size: { width: 1440, height: 900 },
      zoom: 0.5,
      platform: 'macos' as Platform,
      disabled: false,
      ...over,
    };
    return mount(BottomBar, { props, ...within(locale) });
  }

  it('shows the size and the zoom in the form of each language', () => {
    expect(bar().get('[data-test="size-zoom"]').text()).toBe('1440 × 900 · 50%');
    const turkish = bar({ zoom: 1 }, 'tr').get('[data-test="size-zoom"]').text();
    expect(turkish).toBe('1440 × 900 · %100');
  });

  it('has one primary button and the shortcuts of the platform', () => {
    const mac = bar();
    expect(names(mac)).toEqual([
      ...['Zoom out', 'Fit to window', 'Zoom in'],
      ...['Copy ⌘C', 'Save as… ⇧⌘S', 'Save ⌘S'],
    ]);
    expect(mac.findAll('.btn--primary').map(({ element }) => accessibleName(element))).toEqual([
      'Save ⌘S',
    ]);
    expect(names(bar({ platform: 'windows' })).slice(3)).toEqual([
      ...['Copy Ctrl+C', 'Save as… Ctrl+Shift+S', 'Save Ctrl+S'],
    ]);
    expect(missingAccessibleNames(mac.element as Element)).toEqual([]);
  });

  it('emits zoom and export intents', async () => {
    const wrapper = bar();
    for (const button of wrapper.findAll('button')) await button.trigger('click');
    expect(wrapper.emitted()).toMatchObject({
      zoomOut: [[]],
      zoomFit: [[]],
      zoomIn: [[]],
      export: [['copy'], ['saveAs'], ['save']],
    });
  });

  it('blocks only the exports while one runs', () => {
    const disabled = bar({ disabled: true }).findAll('button:disabled');
    expect(disabled).toHaveLength(3);
  });
});

describe('crop bar', () => {
  const bar = (tooSmall: boolean) =>
    mount(CropBar, {
      props: { crop: { box: boxOf(4, 5, tooSmall ? 7 : 320, 200), tooSmall } },
      ...within(),
    });

  it('shows the live size and offers Cancel and Apply', async () => {
    const wrapper = bar(false);
    expect(wrapper.text()).toContain('320 × 200 px');
    expect(names(wrapper)).toEqual(['Cancel', 'Apply']);
    for (const button of wrapper.findAll('button')) await button.trigger('click');
    expect(wrapper.emitted()).toMatchObject({ cancel: [[]], apply: [[]] });
    expect(wrapper.find('[role="status"]').text()).toBe('');
  });

  it('explains why a small crop cannot be applied', () => {
    const wrapper = bar(true);
    expect(wrapper.get('[role="status"]').text()).toBe('The crop must be at least 8 × 8 px');
    const disabled = wrapper.findAll('button:disabled');
    expect(disabled.map(({ element }) => accessibleName(element))).toEqual(['Apply']);
  });
});

describe('inline toast', () => {
  const toast = (notice: EditorNotice) => mount(InlineToast, { props: { notice }, ...within() });

  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('names the saved file, the copy and every error', () => {
    expect(toast({ kind: 'saved', fileName: 'A.png' }).text()).toContain('Saved: A.png');
    expect(toast({ kind: 'copied' }).text()).toContain('Copied to clipboard');
    const error = toast({ kind: 'error', error: failure('save-failed') });
    expect(error.get('[role="alert"]').text()).toContain("Couldn't save the image.");
    expect(missingAccessibleNames(error.element as Element)).toEqual([]);
  });

  it('goes away by its button or after 8 seconds, counted anew for each message', async () => {
    const wrapper = toast({ kind: 'copied' });
    await wrapper.get('button').trigger('click');
    expect(wrapper.emitted('dismiss')).toHaveLength(1);
    vi.advanceTimersByTime(7_000);
    await wrapper.setProps({ notice: { kind: 'saved', fileName: 'A.png' } });
    vi.advanceTimersByTime(7_000);
    expect(wrapper.emitted('dismiss')).toHaveLength(1);
    vi.advanceTimersByTime(1_000);
    expect(wrapper.emitted('dismiss')).toHaveLength(2);
    await wrapper.setProps({ notice: { kind: 'copied' } });
    wrapper.unmount();
    expect(vi.getTimerCount()).toBe(0);
  });
});
