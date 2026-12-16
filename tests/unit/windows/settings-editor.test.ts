import { flushPromises, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { MosaicMode, SettingsPatchView, SettingsView } from '../../../src/ipc/types';
import { missingAccessibleNames } from '../../setup/a11y';
import { settingsView } from '../../setup/settings';
import { settingsWindow } from '../../setup/settings-window';

let page: ReturnType<typeof settingsWindow>;
let wrapper: VueWrapper;

beforeEach(() => {
  page = settingsWindow();
});

afterEach(() => page.close());

async function open(view?: SettingsView): Promise<void> {
  wrapper = await page.open('#editor', view);
}

function labelled<E extends Element>(label: string) {
  return wrapper.get<E>(`[aria-label="${label}"]`);
}

const group = (label: string) =>
  labelled(label)
    .findAll('button')
    .map((button) => [
      button.text(),
      button.attributes('aria-pressed'),
      button.attributes('aria-disabled') ?? null,
    ]);

function option(label: string, name: string) {
  const found = labelled(label)
    .findAll('button')
    .find((button) => button.text() === name);
  if (!found) throw new Error(`no option ${name} in ${label}`);
  return found;
}

function toggle(label: string) {
  const found = wrapper.findAll('label').find((l) => l.text() === label);
  if (!found) throw new Error(`no toggle labelled ${label}`);
  return found.get<HTMLInputElement>('input');
}

const hex = () => labelled<HTMLInputElement>('Custom color');
const size = () => labelled<HTMLSelectElement>('Font size');
const slider = () => labelled<HTMLInputElement>('Intensity');
const stroke = () => labelled<HTMLInputElement>('Thickness');
const shownIntensity = () => wrapper.findAll('output').at(-1)?.text();
const swatches = () =>
  labelled('Colors')
    .findAll('button')
    .filter((button) => button.attributes('aria-pressed') === 'true')
    .map((button) => button.attributes('aria-label'));

describe('editor tab', () => {
  it('shows the stored values and writes nothing', async () => {
    await open();
    expect(swatches()).toEqual(['Gold']);
    expect(hex().element.value).toBe('#F2B544');
    expect(stroke().attributes()).toMatchObject({
      type: 'range',
      min: '1',
      max: '60',
      step: '1',
      'aria-valuetext': '4 pt',
    });
    expect(stroke().element.value).toBe('4');
    expect(size().element.value).toBe('18');
    expect(
      size()
        .findAll('option')
        .map((o) => o.text()),
    ).toEqual(['14 pt', '18 pt', '24 pt', '32 pt']);
    expect(group('Arrow style')).toEqual([
      ['Straight', 'false', null],
      ['Curved', 'true', null],
      ['Double-headed', 'false', null],
    ]);
    expect(group('Mosaic type')).toEqual([
      ['Pixelate', 'true', null],
      ['Blur', 'false', null],
      ['Solid', 'false', null],
    ]);
    expect(slider().attributes()).toMatchObject({ type: 'range', min: '1', max: '10', step: '1' });
    expect(slider().element.value).toBe('6');
    expect(slider().element.disabled).toBe(false);
    expect(shownIntensity()).toBe('6');
    expect(wrapper.text()).not.toContain('0.3');
    expect(
      ['Remember last tool and color', 'Close editor after saving', 'Save at 2× on Retina displays']
        .map(toggle)
        .map((box) => box.element.checked),
    ).toEqual([true, true, true]);
    expect(missingAccessibleNames(wrapper.element as Element)).toEqual([]);
    expect(page.patches()).toEqual([]);
  });

  it('shows other stored values', async () => {
    await open(
      settingsView({
        editor: {
          defaultColor: '#4C9AFF',
          strokeWidth: 60,
          fontSizePt: 20,
          arrowStyle: 'straight',
          mosaic: { mode: 'solid', intensity: 9 },
          rememberLastTool: false,
          closeAfterSave: false,
          saveRetina2x: false,
        },
      }),
    );
    expect(swatches()).toEqual(['Blue']);
    expect(stroke().element.value).toBe('60');
    expect(size().element.value).toBe('20');
    expect(
      size()
        .findAll('option')
        .map((o) => o.text()),
    ).toEqual(['14 pt', '18 pt', '20 pt', '24 pt', '32 pt']);
    expect(option('Arrow style', 'Straight').attributes('aria-pressed')).toBe('true');
    expect(option('Mosaic type', 'Solid').attributes('aria-pressed')).toBe('true');
    expect(slider().element.value).toBe('9');
    expect(slider().element.disabled).toBe(true);
    expect(toggle('Close editor after saving').element.checked).toBe(false);
  });

  const changes: Array<[string, () => Promise<unknown>, SettingsPatchView, () => unknown]> = [
    [
      'color',
      () => labelled('Red').trigger('click'),
      { op: 'setDefaultColor', value: '#FF5A5F' },
      swatches,
    ],
    [
      'custom color',
      () => hex().setValue('#12ab9F'),
      { op: 'setDefaultColor', value: '#12ab9F' },
      () => hex().element.value,
    ],
    [
      'stroke width',
      () => stroke().setValue('12'),
      { op: 'setStrokeWidth', value: 12 },
      () => stroke().element.value,
    ],
    [
      'font size',
      () => size().setValue('32'),
      { op: 'setFontSize', value: 32 },
      () => size().element.value,
    ],
    [
      'arrow style',
      () => option('Arrow style', 'Straight').trigger('click'),
      { op: 'setArrowStyle', value: 'straight' },
      () => group('Arrow style'),
    ],
    [
      'mosaic intensity',
      () => slider().setValue('9'),
      { op: 'setMosaicIntensity', value: 9 },
      () => [slider().element.value, shownIntensity()],
    ],
    [
      'remember last tool',
      () => toggle('Remember last tool and color').setValue(false),
      { op: 'setRememberLastTool', value: false },
      () => toggle('Remember last tool and color').element.checked,
    ],
    [
      'close after saving',
      () => toggle('Close editor after saving').setValue(false),
      { op: 'setCloseAfterSave', value: false },
      () => toggle('Close editor after saving').element.checked,
    ],
    [
      'retina',
      () => toggle('Save at 2× on Retina displays').setValue(false),
      { op: 'setSaveRetina2x', value: false },
      () => toggle('Save at 2× on Retina displays').element.checked,
    ],
  ];

  it.each(changes)('%s applies at once and persists once', async (_name, change, patch, shown) => {
    await open();
    const before = shown();
    let finish: () => void = () => undefined;
    page.responses.settings_update = () =>
      new Promise((_resolve, reject) => {
        finish = () => reject({ code: 'internal', messageKey: 'error.internal', params: {} });
      });
    await change();
    await flushPromises();
    expect(page.patches()).toEqual([patch]);
    expect(shown()).not.toEqual(before);

    finish();
    await flushPromises();
    expect(shown()).toEqual(before);
    expect(page.alerts()).toEqual(['Something went wrong.']);
  });

  it('follows settings changed elsewhere', async () => {
    await open();
    await hex().setValue('red');
    const view = settingsView({ editor: { defaultColor: '#12AB9F', strokeWidth: 2 } });
    page.events.broadcast('settings:changed', view);
    await flushPromises();
    expect(swatches()).toEqual([]);
    expect(hex().attributes('aria-invalid')).toBe('false');
    expect(hex().element.value).toBe('#12AB9F');
    expect(stroke().element.value).toBe('2');
    expect(page.patches()).toEqual([]);
  });

  it.each([
    ['Arrow style', 'Double-headed', { op: 'setArrowStyle', value: 'double' }],
    ['Mosaic type', 'Blur', { op: 'setMosaicMode', value: 'blur' }],
    ['Mosaic type', 'Solid', { op: 'setMosaicMode', value: 'solid' }],
  ] as const)('%s: choosing %s sends one patch', async (label, name, patch) => {
    await open();
    page.responses.settings_update = () => new Promise(() => undefined);
    await option(label, name).trigger('click');
    await flushPromises();
    expect(option(label, name).attributes('aria-pressed')).toBe('true');
    expect(page.patches()).toEqual([patch]);
  });

  it('the intensity rests while Solid is chosen and comes back with its value', async () => {
    const inMode = (mode: MosaicMode) =>
      settingsView({ editor: { mosaic: { mode, intensity: 4 } } });
    await open(inMode('blur'));
    page.responses.settings_update = ({ patch }) => inMode((patch as { value: MosaicMode }).value);
    for (const [name, resting] of [
      ['Solid', true],
      ['Pixelate', false],
    ] as const) {
      await option('Mosaic type', name).trigger('click');
      await flushPromises();
      expect(slider().element.disabled, name).toBe(resting);
      expect(slider().element.value, name).toBe('4');
    }
    expect(page.patches()).toEqual([
      { op: 'setMosaicMode', value: 'solid' },
      { op: 'setMosaicMode', value: 'pixelate' },
    ]);
  });

  it('always says what each mosaic hides', async () => {
    await open();
    const hint = document.getElementById(
      labelled('Mosaic type').attributes('aria-describedby') ?? '',
    );
    expect(hint?.textContent).toBe(
      'Pixelate and Blur show averaged blocks. Large text can stay readable, and short numbers in a known font can be worked out by trying. Solid hides fully. Use it for passwords, numbers and anything secret.',
    );
  });

  it('choosing the current option again writes nothing', async () => {
    await open();
    await stroke().setValue('4');
    await labelled('Gold').trigger('click');
    await flushPromises();
    expect(page.patches()).toEqual([]);
  });

  it('the slider shows its value while it moves and stores it when it is let go', async () => {
    await open();
    for (const value of ['7', '8', '9']) {
      slider().element.value = value;
      await slider().trigger('input');
      expect(shownIntensity()).toBe(value);
    }
    await flushPromises();
    expect(page.patches()).toEqual([]);
    await slider().trigger('change');
    await flushPromises();
    expect(page.patches()).toEqual([{ op: 'setMosaicIntensity', value: 9 }]);
  });

  it('a drag of the thickness is written once', async () => {
    await open();
    for (let pt = 5; pt <= 44; pt += 1) {
      stroke().element.value = String(pt);
      await stroke().trigger('input');
    }
    await stroke().trigger('change');
    await flushPromises();
    expect(page.patches()).toEqual([{ op: 'setStrokeWidth', value: 44 }]);
  });

  it('refuses a color that is not hex and stores nothing', async () => {
    await open();
    await hex().setValue('red');
    await flushPromises();
    expect(hex().attributes('aria-invalid')).toBe('true');
    const explained = document.getElementById(hex().attributes('aria-describedby') ?? '');
    expect(explained?.textContent).toBe('Use the format #RRGGBB');
    expect(page.patches()).toEqual([]);
  });
});
