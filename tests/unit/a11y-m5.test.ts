import { clearMocks } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import ColorStrokePopover from '../../src/annotation-ui/ColorStrokePopover.vue';
import { createAppI18n } from '../../src/i18n';
import type { ShelfView } from '../../src/ipc/types';
import StrokeSlider from '../../src/components/StrokeSlider.vue';
import { accessibleName, missingAccessibleNames, spokenDuring } from '../setup/a11y';
import { settingsView } from '../setup/settings';
import { settingsWindow } from '../setup/settings-window';
import {
  imageItem,
  picturePreview,
  shelfItem,
  shelfItems,
  shelfPage,
  shelfWindow,
} from '../setup/shelf-window';

let ends: Array<() => void> = [];

afterEach(() => {
  for (const end of ends) end();
  ends = [];
  document.body.replaceChildren();
  clearMocks();
  vi.unstubAllGlobals();
});

const ROLES: Readonly<Record<string, string>> = {
  BUTTON: 'button',
  range: 'slider',
  checkbox: 'checkbox',
  text: 'textbox',
};
const roleOf = (node: Element): string =>
  node.getAttribute('role') ??
  ROLES[node instanceof HTMLInputElement ? node.type : node.tagName] ??
  '';
const STATES = [
  'aria-valuetext',
  'aria-valuenow',
  'aria-selected',
  'aria-checked',
  'aria-pressed',
  'aria-expanded',
  'aria-haspopup',
  'aria-invalid',
];

function stateOf(node: Element): string[] {
  const checked = node instanceof HTMLInputElement && node.type === 'checkbox' && node.checked;
  const told = STATES.flatMap((name) => {
    const value = node.getAttribute(name);
    return value === null ? [] : [`${name.slice(5)} ${value}`];
  });
  return [...(checked ? ['checked'] : []), ...told];
}

type Told = [role: string, name: string, ...state: string[]];
const told = (node: Element): Told => [roleOf(node), accessibleName(node), ...stateOf(node)];
const toldBy = (selector: string): Told[] => [...document.querySelectorAll(selector)].map(told);
const describedBy = (node: Element | null): string =>
  document.getElementById(node?.getAttribute('aria-describedby') ?? '')?.textContent ?? '';

async function shelf(over: Partial<ShelfView> = {}): Promise<ReturnType<typeof shelfWindow>> {
  const opened = shelfWindow();
  ends.push(opened.close);
  await opened.open(over);
  return opened;
}

describe('role, name and value of the new controls', () => {
  const inBody = (wrapper: VueWrapper): VueWrapper => {
    ends.push(() => wrapper.unmount());
    return wrapper;
  };
  const global = { plugins: [createAppI18n('en')] };

  it('the slider says its thickness and its sample says nothing', () => {
    const wrapper = inBody(
      mount(StrokeSlider, { props: { label: 'Thickness', value: 12 }, attachTo: document.body }),
    );
    expect(toldBy('input')).toEqual([['slider', 'Thickness', 'valuetext 12 pt']]);
    expect(wrapper.get('[data-test="stroke-sample"]').attributes('aria-hidden')).toBe('true');
  });

  it('the popover has a field and a slider after its colours', async () => {
    const monitor = { x: 0, y: 0, width: 1728, height: 1117 };
    const props = { color: '#F2B544', stroke: 4, monitor };
    const wrapper = inBody(mount(ColorStrokePopover, { props, global, attachTo: document.body }));
    await wrapper.get('[aria-expanded]').trigger('click');
    expect(toldBy('input')).toEqual([
      ['textbox', 'Custom color', 'invalid false'],
      ['slider', 'Thickness', 'valuetext 4 pt'],
    ]);
    expect(missingAccessibleNames(document.body)).toEqual([]);
  });

  it('a switch of the settings is tied to the text that explains it', async () => {
    vi.stubGlobal('matchMedia', () => ({
      matches: true,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
    }));
    const settings = settingsWindow();
    ends.push(settings.close);
    await settings.open('#general');
    const switchNamed = (name: string): Element | null =>
      [...document.querySelectorAll('input[type="checkbox"]')].find(
        (box) => accessibleName(box) === name,
      ) ?? null;
    const shutter = switchNamed('Show shutter animation');
    expect(shutter && told(shutter)).toEqual(['checkbox', 'Show shutter animation', 'checked']);
    expect(describedBy(shutter)).toContain('reduce motion');
    const sound = switchNamed('Play shutter sound');
    expect(sound && roleOf(sound)).toBe('checkbox');
    expect(missingAccessibleNames(document.body)).toEqual([]);

    await settings.button('Clipboard').trigger('click');
    await flushPromises();
    expect(describedBy(switchNamed('Make text in images searchable'))).not.toBe('');
    expect(switchNamed('Play a sound when something is copied')).not.toBeNull();
    expect(missingAccessibleNames(document.body)).toEqual([]);
  });

  it('the sections, their menus and the field for a name', async () => {
    const opened = await shelf({ sections: [{ id: 3, name: 'Work' }] });
    expect(toldBy('[role="tablist"]')).toEqual([['tablist', 'Sections']]);
    expect(toldBy('[role="tab"]').at(-1)).toEqual(['tab', 'Work', 'selected false']);
    await opened.click('New section');
    expect(toldBy('.popover input')).toEqual([['textbox', 'Section name', 'invalid false']]);
    await opened.press('Escape');
    await opened.press('s', { metaKey: true });
    expect(toldBy('[role="menu"], [role^="menuitem"]')).toEqual([
      ['menu', 'Add to section'],
      ['menuitemradio', 'Work', 'checked false'],
      ['menuitemradio', 'No section', 'checked true'],
      ['menuitem', 'New section…'],
    ]);
    expect(missingAccessibleNames(document.body)).toEqual([]);
  });

  it('the chip, its menu and the card of a queued item', async () => {
    const opened = await shelf({ queue: [2, 1] });
    const chip = 'Paste queue, 2 items';
    expect(told(opened.control(chip).element)).toEqual([
      'button',
      chip,
      'expanded false',
      'haspopup menu',
    ]);
    await opened.click(chip);
    expect(toldBy('[role="menu"], [role^="menuitem"]')).toEqual([
      ['menu', chip],
      ['menuitem', 'Paste next'],
      ['menuitem', 'Clear queue'],
      ['menuitem', 'Assign a shortcut'],
    ]);
    const cards = toldBy('[role="option"]').map(([, name]) => /Queued \d+$/.exec(name)?.[0]);
    expect(cards).toEqual(['Queued 2', 'Queued 1', undefined]);
    expect(missingAccessibleNames(document.body)).toEqual([]);
  });

  it('the preview, its content and its buttons', async () => {
    const opened = await shelf({ page: shelfPage([imageItem({ app: 'Safari' })]) });
    opened.responses.shelf_preview = () => picturePreview('done', 'words');
    await opened.press(' ');
    expect(toldBy('[role="region"], [role="region"] [role="group"]')).toEqual([
      ['region', 'Image, Safari'],
      ['group', 'Image'],
    ]);
    const buttons = toldBy('[role="region"] button');
    expect(buttons.map(([role]) => role)).toEqual(buttons.map(() => 'button'));
    expect(buttons.map(([, name]) => name)).toContain('Copy text');
    expect(missingAccessibleNames(document.body)).toEqual([]);
  });
});

describe('what a screen reader is told', () => {
  const pictures = { page: shelfPage([imageItem(), imageItem({ id: 2 }), shelfItem({ id: 3 })]) };

  it('a moved slider speaks only for itself', async () => {
    const wrapper = mount(StrokeSlider, {
      props: { label: 'Thickness', value: 12 },
      attachTo: document.body,
    });
    ends.push(() => wrapper.unmount());
    const slider = wrapper.get<HTMLInputElement>('input');
    expect(await spokenDuring(() => slider.setValue('13'))).toEqual([]);
    expect(slider.attributes('aria-valuetext')).toBe('13 pt');
  });

  it('the preview says its position, then only what is new, and that it closed', async () => {
    const opened = await shelf(pictures);
    const reading = () => picturePreview('reading');
    opened.responses.shelf_preview = reading;
    expect(await spokenDuring(() => opened.press(' '))).toEqual(['1 of 3', 'Reading text…']);
    opened.responses.shelf_preview = () => picturePreview('empty');
    expect(await spokenDuring(() => opened.textRead(1))).toEqual(['No text found']);
    opened.responses.shelf_preview = () => picturePreview('empty');
    const moved = await spokenDuring(() => opened.press('ArrowRight'));
    expect(moved).toEqual(['2 of 3', 'No text found']);
    expect(await spokenDuring(() => opened.press(' '))).toEqual(['Preview closed']);
  });

  it('each change of the list, the section and the queue is said once', async () => {
    const opened = await shelf({ page: shelfPage(shelfItems(3)) });
    opened.responses.shelf_items = () => shelfPage(shelfItems(3));
    const add = { metaKey: true };
    expect(await spokenDuring(() => opened.press('ArrowRight'))).toEqual([]);
    expect(opened.search().attributes('aria-activedescendant')).toBe('shelf-item-2');
    expect(await spokenDuring(() => opened.press('Tab'))).toEqual(['Pinned: 3 items']);
    opened.responses.shelf_queue_toggle = () => [1];
    expect(await spokenDuring(() => opened.press('k', add))).toEqual(['Queued 1']);
    opened.responses.shelf_queue_toggle = () => {
      throw { code: 'limit-reached', messageKey: 'shelf.queue.full', params: {} };
    };
    expect(await spokenDuring(() => opened.press('k', add))).toEqual([
      'The paste queue is full (100 items). Paste or clear some first.',
    ]);
    opened.responses.shelf_queue_clear = () => [];
    await opened.click('Paste queue, 1 item');
    expect(await spokenDuring(() => opened.click('Clear queue'))).toEqual([
      'Removed from the queue',
    ]);
  });
});

describe('the settings of this version', () => {
  it('names every control of the shortcut and the editor tab', async () => {
    const settings = settingsWindow();
    ends.push(settings.close);
    await settings.open('#shortcuts', settingsView());
    expect(document.body.textContent).toContain('Paste next from queue');
    expect(missingAccessibleNames(document.body)).toEqual([]);
    await settings.button('Editor').trigger('click');
    await flushPromises();
    expect(toldBy('[aria-label="Thickness"]')).toContainEqual([
      'slider',
      'Thickness',
      expect.stringMatching(/^valuetext \d+ pt$/),
    ]);
    expect(missingAccessibleNames(document.body)).toEqual([]);
  });
});
