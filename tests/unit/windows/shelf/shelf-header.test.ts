import { mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { nextTick } from 'vue';
import { createAppI18n } from '../../../../src/i18n';
import ShelfHeader from '../../../../src/windows/shelf/components/ShelfHeader.vue';
import { accessibleName, missingAccessibleNames } from '../../../setup/a11y';

type Props = InstanceType<typeof ShelfHeader>['$props'];

let wrapper: VueWrapper;

afterEach(() => {
  wrapper.unmount();
  vi.restoreAllMocks();
});

function header(over: Partial<Props> = {}): void {
  wrapper = mount(ShelfHeader, {
    props: {
      section: 'all',
      sections: [],
      naming: null,
      nameError: null,
      query: '',
      position: 'bottom',
      paused: false,
      moving: false,
      selectedId: 4,
      hasList: true,
      locked: false,
      queued: 0,
      hasQueueShortcut: false,
      ...over,
    },
    global: { plugins: [createAppI18n('en')] },
    attachTo: document.body,
  });
}

const named = (name: string) => {
  const found = wrapper.findAll('button').find(({ element }) => accessibleName(element) === name);
  if (!found) throw new Error(`no button is named ${name}`);
  return found;
};
const names = (selector: string): string[] =>
  wrapper.findAll(selector).map(({ element }) => accessibleName(element));
const press = (key: string) => {
  const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true });
  document.activeElement?.dispatchEvent(event);
  return nextTick();
};
const focused = (): string => accessibleName(document.activeElement ?? document.body);

describe('sections', () => {
  it('names five sections, marks the selected one and emits a click on another', async () => {
    header({ section: 'links' });
    expect(wrapper.get('[role="tablist"]').attributes('aria-label')).toBe('Sections');
    expect(names('[role="tab"]')).toEqual(['All', 'Pinned', 'Screenshots', 'Links', 'Code']);
    expect(names('[role="tab"][aria-selected="true"]')).toEqual(['Links']);
    await named('Code').trigger('click');
    expect(wrapper.emitted('section')).toEqual([['code']]);
    expect(missingAccessibleNames(wrapper.element)).toEqual([]);
  });

  it('brings the selected section into view', async () => {
    const shown: string[] = [];
    vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(function (this: Element) {
      shown.push(accessibleName(this));
    });
    header();
    await wrapper.setProps({ section: 'code' });
    expect(shown).toEqual(['Code']);
  });
});

describe('search', () => {
  it('offers to clear only a text and goes on searching', async () => {
    header();
    expect(wrapper.find('[aria-label="Clear search"]').exists()).toBe(false);
    await wrapper.setProps({ query: 'note' });
    await named('Clear search').trigger('click');
    expect(wrapper.emitted('query')).toEqual([['']]);
    expect(document.activeElement).toBe(wrapper.get('[role="combobox"]').element);
  });

  it('points at the selected item only while there is a list', async () => {
    header();
    const field = wrapper.get('[role="combobox"]');
    expect(field.attributes('aria-activedescendant')).toBe('shelf-item-4');
    expect(field.attributes('aria-controls')).toBe('shelf-list');
    await wrapper.setProps({ hasList: false, selectedId: null });
    expect(field.attributes('aria-activedescendant')).toBeUndefined();
    expect(field.attributes('aria-controls')).toBeUndefined();
  });

  it('says that saving is off only while it is off', async () => {
    header();
    expect(wrapper.text()).not.toContain('Saving is off');
    await wrapper.setProps({ paused: true });
    expect(wrapper.text()).toContain('Saving is off');
  });
});

describe('dock menu', () => {
  const open = async (over: Partial<Props> = {}) => {
    header(over);
    await named('Change panel position').trigger('click');
  };

  it('opens on the current dock and walks in a circle', async () => {
    await open({ position: 'right' });
    expect(named('Change panel position').attributes('aria-expanded')).toBe('true');
    expect(names('[role="menuitemradio"]')).toEqual(['Bottom', 'Top', 'Left', 'Right']);
    expect(names('[aria-checked="true"]')).toEqual(['Right']);
    expect(focused()).toBe('Right');
    await press('ArrowDown');
    expect(focused()).toBe('Bottom');
    await press('ArrowUp');
    await press('ArrowUp');
    expect(focused()).toBe('Left');
  });

  it('emits the picked dock, closes and returns to the search', async () => {
    await open();
    await named('Left').trigger('click');
    expect(wrapper.emitted('position')).toEqual([['left']]);
    expect(wrapper.find('[role="menu"]').exists()).toBe(false);
    expect(document.activeElement).toBe(wrapper.get('[role="combobox"]').element);
  });

  it('closes alone with Escape and returns to its button', async () => {
    const reachedWindow = vi.fn();
    window.addEventListener('keydown', reachedWindow);
    await open();
    await press('Escape');
    window.removeEventListener('keydown', reachedWindow);
    expect(wrapper.find('[role="menu"]').exists()).toBe(false);
    expect(focused()).toBe('Change panel position');
    expect(reachedWindow).not.toHaveBeenCalled();
  });

  it('closes when something else is pressed', async () => {
    await open();
    document.body.dispatchEvent(new Event('pointerdown', { bubbles: true }));
    await nextTick();
    expect(wrapper.find('[role="menu"]').exists()).toBe(false);
    expect(document.activeElement).toBe(wrapper.get('[role="combobox"]').element);
  });

  it('stays closed while the panel moves', async () => {
    await open({ moving: true });
    expect(named('Change panel position').attributes('aria-disabled')).toBe('true');
    expect(wrapper.find('[role="menu"]').exists()).toBe(false);
  });
});
