import { mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, describe, expect, it } from 'vitest';
import { createAppI18n } from '../../../../src/i18n';
import type { Platform } from '../../../../src/ipc/types';
import { providePlatform } from '../../../../src/windows/platform';
import ShelfActions from '../../../../src/windows/shelf/components/ShelfActions.vue';
import { accessibleName } from '../../../setup/a11y';
import { imageItem, shelfItem } from '../../../setup/shelf-window';

type Props = InstanceType<typeof ShelfActions>['$props'];

let wrapper: VueWrapper;

afterEach(() => wrapper.unmount());

function actions(over: Partial<Props> = {}, platform: Platform = 'macos'): void {
  wrapper = mount(ShelfActions, {
    props: {
      item: shelfItem(),
      error: null,
      orientation: 'horizontal',
      overlay: false,
      queued: null,
      ...over,
    },
    global: { plugins: [createAppI18n('en'), providePlatform(platform)] },
    attachTo: document.body,
  });
}

const names = (selector: string): string[] =>
  wrapper.findAll(selector).map(({ element }) => accessibleName(element));
const pressAll = async (): Promise<void> => {
  for (const button of wrapper.findAll('button')) await button.trigger('click');
};
const everyAction = [
  [{ kind: 'paste', plain: false }],
  [{ kind: 'paste', plain: true }],
  [{ kind: 'pin' }],
  [{ kind: 'assign' }],
  [{ kind: 'queue' }],
  [{ kind: 'delete' }],
  [{ kind: 'close' }],
];

describe('shelf actions', () => {
  it('has one button per action', async () => {
    actions();
    expect(names('button')).toEqual([
      'Paste',
      'Paste as plain text',
      'Pin',
      'Add to section',
      'Add to queue',
      'Delete',
      'Close',
    ]);
    await pressAll();
    expect(wrapper.emitted('press')).toEqual(everyAction);
  });

  it.each([
    ['macos', ['Enter', '⇧Enter', '⌘P', '⌘S', '⌘K', '⌘⌫', 'Esc']],
    ['windows', ['Enter', 'Shift+Enter', 'Ctrl+P', 'Ctrl+S', 'Ctrl+K', 'Ctrl+Backspace', 'Esc']],
  ] as const)('shows the keys of %s', (platform, keys) => {
    actions({}, platform);
    const shown = wrapper.findAll('button [aria-hidden="true"]').map((key) => key.text());
    expect(shown).toEqual(keys);
  });

  it('names the section of the item in full', () => {
    const sectionName = 'A long name of a section';
    actions({ item: shelfItem({ section: 3 }), sectionName });
    expect(names('button')[3]).toBe(`Section: ${sectionName}`);
    expect(wrapper.findAll('.actions__label')[3]?.text()).toBe(sectionName);
  });

  it('offers to unpin a pinned item', () => {
    actions({ item: shelfItem({ pinned: true }) });
    expect(names('button')[2]).toBe('Unpin');
  });

  it.each([false, true])(
    'offers to take a queued item out of the queue, preview open: %s',
    (preview) => {
      actions({ queued: 2, preview });
      expect(names('button')).toContain('Remove from queue');
      expect(names('button')).not.toContain('Add to queue');
    },
  );

  it.each([
    ['macos', '⌘E'],
    ['windows', 'Ctrl+E'],
  ] as const)(
    'opens a picture of the list in the editor and shows the key of %s',
    async (platform, key) => {
      actions({ item: imageItem() }, platform);
      const edit = wrapper
        .findAll('button')
        .find(({ element }) => accessibleName(element) === 'Open in editor');
      expect(edit?.get('[aria-hidden="true"]').text()).toBe(key);
      await edit?.trigger('click');
      expect(wrapper.emitted('press')).toEqual([[{ kind: 'edit' }]]);
    },
  );

  it.each<[string, Props['item'], string[], unknown[][]]>([
    [
      'no item',
      null,
      ['Paste', 'Paste as plain text', 'Pin', 'Add to section', 'Add to queue', 'Delete'],
      everyAction.slice(6),
    ],
    [
      'an image',
      imageItem(),
      ['Paste as plain text'],
      [everyAction[0], [{ kind: 'edit' }], ...everyAction.slice(2)] as unknown[][],
    ],
  ])('does nothing for what %s cannot do', async (_name, item, disabled, emitted) => {
    actions({ item });
    expect(names('[aria-disabled="true"]')).toEqual(disabled);
    await pressAll();
    expect(wrapper.emitted('press')).toEqual(emitted);
  });

  it('walks between the buttons with the arrows and stops at the ends', async () => {
    actions();
    const [first] = wrapper.findAll('button');
    (first?.element as HTMLElement).focus();
    const reached: string[] = [];
    for (const key of ['ArrowLeft', 'ArrowRight', 'ArrowRight', 'ArrowLeft']) {
      const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true });
      document.activeElement?.dispatchEvent(event);
      expect(event.defaultPrevented).toBe(true);
      reached.push(accessibleName(document.activeElement ?? document.body));
    }
    expect(reached).toEqual(['Paste', 'Paste as plain text', 'Pin', 'Paste as plain text']);
  });

  it.each<[string, Props['item'], string, unknown]>([
    ['a picture', imageItem(), 'Open in editor', { kind: 'edit' }],
    ['a text', shelfItem(), 'Copy text', { kind: 'copyText' }],
  ])(
    'adds what the preview of %s can do and closes only the preview',
    async (_name, item, label, action) => {
      actions({ item, preview: true });
      const own = ['Paste', 'Paste as plain text', label, 'Pin', 'Add to queue', 'Delete', 'Close'];
      expect(names('button')).toEqual(own);
      await pressAll();
      expect(wrapper.emitted('press')).toContainEqual([action]);
      expect(wrapper.emitted('press')?.at(-1)).toEqual([{ kind: 'preview' }]);
    },
  );

  it('leaves the arrows to the preview', async () => {
    actions({ preview: true });
    const [first] = wrapper.findAll('button');
    (first?.element as HTMLElement).focus();
    const event = new KeyboardEvent('keydown', {
      key: 'ArrowRight',
      bubbles: true,
      cancelable: true,
    });
    document.activeElement?.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(false);
    expect(accessibleName(document.activeElement ?? document.body)).toBe('Paste');
  });

  it('shows an error in place of the buttons', () => {
    actions({ error: "Couldn't delete this item. Try again." });
    expect(wrapper.get('[role="alert"]').text()).toBe("Couldn't delete this item. Try again.");
    expect(wrapper.findAll('button')).toHaveLength(0);
  });
});
