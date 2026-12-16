import { clearMocks, mockConvertFileSrc } from '@tauri-apps/api/mocks';
import { mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createAppI18n } from '../../../../src/i18n';
import type { ShelfItem } from '../../../../src/ipc/types';
import { providePlatform } from '../../../../src/windows/platform';
import ShelfList from '../../../../src/windows/shelf/components/ShelfList.vue';
import { NOW, shelfItem, shelfItems, stubListSize } from '../../../setup/shelf-window';

type Props = InstanceType<typeof ShelfList>['$props'];

let wrapper: VueWrapper;
let resize: ReturnType<typeof stubListSize>;

beforeEach(() => {
  mockConvertFileSrc('macos');
  resize = stubListSize(1000, 200);
});

afterEach(() => {
  wrapper.unmount();
  clearMocks();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function list(items: ShelfItem[], over: Partial<Props> = {}) {
  wrapper = mount(ShelfList, {
    props: {
      items,
      total: items.length,
      selectedId: items[0]?.id ?? null,
      orientation: 'horizontal',
      revealed: null,
      statuses: new Map(),
      queue: new Map(),
      numbered: false,
      now: NOW,
      revision: 0,
      ...over,
    },
    global: { plugins: [createAppI18n('en'), providePlatform('macos')] },
  });
  await wrapper.vm.$nextTick();
}

const shownIds = (): number[] =>
  wrapper.findAll('[role="option"]').map((option) => Number(option.attributes('id')?.slice(11)));
const card = (id: number) => wrapper.get(`#shelf-item-${id}`);
const box = (): HTMLElement => wrapper.get<HTMLElement>('[role="listbox"]').element;
const track = (): CSSStyleDeclaration => (box().firstElementChild as HTMLElement).style;

async function scroll(to: number, edge: 'scrollLeft' | 'scrollTop' = 'scrollLeft') {
  box()[edge] = to;
  await wrapper.get('[role="listbox"]').trigger('scroll');
}

const range = (first: number, last: number): number[] =>
  Array.from({ length: last - first + 1 }, (_, n) => first + n);

describe('shelf list', () => {
  it('is a listbox that names its direction', async () => {
    await list(shelfItems(2));
    expect(wrapper.attributes()).toMatchObject({
      id: 'shelf-list',
      role: 'listbox',
      'aria-orientation': 'horizontal',
    });
  });

  it('renders at most 60 of 5,000 cards on a 6K display', async () => {
    resize = stubListSize(5968, 160);
    await list(shelfItems(5000));
    expect(shownIds().length).toBeGreaterThan(34);
    expect(shownIds().length).toBeLessThanOrEqual(60);
    const queue = new Map(range(1, 100).map((id) => [id * 50, id]));
    await wrapper.setProps({ queue });
    expect(shownIds().length).toBeLessThanOrEqual(60);
    await scroll(500_000);
    expect(shownIds().length).toBeLessThanOrEqual(60);
  });

  it('renders the window around the scroll position and keeps the selected card', async () => {
    await list(shelfItems(5000));
    expect(shownIds()).toEqual(range(1, 9));
    await scroll(212 * 100);
    expect(shownIds()).toEqual([1, ...range(96, 109)]);
    expect(card(1).attributes('aria-selected')).toBe('true');
    expect(card(100).attributes('aria-posinset')).toBe('100');
    expect(card(100).attributes('aria-setsize')).toBe('5000');
  });

  it('renders nothing for no items and one card for one', async () => {
    await list([]);
    expect(shownIds()).toEqual([]);
    await wrapper.setProps({ items: shelfItems(1), total: 1, selectedId: 1 });
    expect(shownIds()).toEqual([1]);
  });

  it('renders more cards when it becomes wider', async () => {
    await list(shelfItems(100));
    await resize({ width: 2000 });
    expect(shownIds()).toEqual(range(1, 14));
  });

  it.each([
    [100, '160px'],
    [200, '200px'],
    [400, '280px'],
  ])('gives the cards of a list %i px high a side of %s', async (height, side) => {
    resize = stubListSize(1000, height);
    await list(shelfItems(3));
    const { inlineSize, blockSize } = wrapper.get<HTMLElement>('#shelf-item-1').element.style;
    expect([inlineSize, blockSize]).toEqual([side, side]);
  });

  it('stacks rows of two heights', async () => {
    resize = stubListSize(348, 300);
    const items = shelfItems(50).map((item) =>
      item.id % 2 === 0 ? { ...item, kind: 'color' as const } : item,
    );
    await list(items, { orientation: 'vertical' });
    expect(card(1).attributes('style')).toContain('80px');
    expect(card(2).attributes('style')).toContain('60px');
    expect(shownIds()).toEqual(range(1, 8));
    await scroll(1560, 'scrollTop');
    expect(shownIds()).toEqual([1, ...range(17, 28)]);
    expect(track().paddingBlockStart).toBe('1248px');
  });

  it('brings the selected card into view and no further', async () => {
    await list(shelfItems(100));
    await wrapper.setProps({ selectedId: 4 });
    expect(box().scrollLeft).toBe(0);
    await wrapper.setProps({ selectedId: 5 });
    expect(box().scrollLeft).toBe(80);
    await wrapper.setProps({ selectedId: 50 });
    expect(box().scrollLeft).toBe(49 * 212 + 200 + 32 - 1000);
    await wrapper.setProps({ selectedId: 2 });
    expect(box().scrollLeft).toBe(212);
  });

  it('stays at the same card when a new one comes first', async () => {
    const items = shelfItems(100);
    await list(items, { selectedId: 11 });
    await scroll(2130);
    const fresh = [shelfItem({ id: 500 }), ...items];
    await wrapper.setProps({ items: fresh, total: 101 });
    expect(box().scrollLeft).toBe(2130 + 212);
    await wrapper.setProps({ items: fresh.filter(({ id }) => id !== 11 && id !== 2), total: 99 });
    expect(box().scrollLeft).toBe(2130);
  });

  it('goes back to the start for the answer of another search', async () => {
    await list(shelfItems(100));
    await scroll(2120);
    await wrapper.setProps({ items: shelfItems(90), revision: 1 });
    expect(box().scrollLeft).toBe(0);
    expect(shownIds()[0]).toBe(1);
  });

  it('asks for more once the last loaded card is near', async () => {
    await list(shelfItems(50), { total: 5000 });
    expect(wrapper.emitted('more')).toBeUndefined();
    await scroll(212 * 45);
    expect(wrapper.emitted('more')).toHaveLength(1);
    await scroll(212 * 45.5);
    expect(wrapper.emitted('more')).toHaveLength(1);
    await wrapper.setProps({ items: shelfItems(100) });
    await scroll(212 * 95);
    expect(wrapper.emitted('more')).toHaveLength(2);
  });

  it('selects with a click, pastes with a double click and keeps the focus', async () => {
    await list(shelfItems(3));
    await card(2).trigger('click');
    expect(wrapper.emitted('select')).toEqual([[2]]);
    await card(3).trigger('dblclick');
    expect(wrapper.emitted('paste')).toEqual([[3]]);
    const pressed = new MouseEvent('mousedown', { bubbles: true, cancelable: true });
    card(2).element.dispatchEvent(pressed);
    expect(pressed.defaultPrevented).toBe(true);
  });

  it('names the rendered files', async () => {
    const items = shelfItems(30).map((item) =>
      item.id % 5 === 0 ? { ...item, kind: 'file' as const } : item,
    );
    await list(items);
    expect(wrapper.emitted('files')?.at(-1)).toEqual([[5]]);
    await scroll(212 * 12);
    expect(wrapper.emitted('files')?.at(-1)).toEqual([[10, 15, 20]]);
  });

  it('numbers the first nine loaded cards, wherever the list is', async () => {
    await list(shelfItems(50), { numbered: true });
    expect(wrapper.findAll('kbd').map((key) => key.text())).toEqual([...'123456789']);
    await scroll(212 * 20);
    expect(wrapper.findAll('kbd').map((key) => key.text())).toEqual(['1']);
  });

  it('reveals only the item that was asked for', async () => {
    const masked = { sensitive: 'iban', masked: true, tail: '42', preview: null } as const;
    const items = shelfItems(2).map((item) => ({ ...item, ...masked }));
    await list(items, { revealed: { id: 2, text: 'TR33' } });
    expect(card(1).text()).not.toContain('TR33');
    expect(card(2).text()).toContain('TR33');
  });

  it('turns a vertical wheel into a horizontal scroll', async () => {
    await list(shelfItems(50));
    await wrapper.trigger('wheel', { deltaY: 40, deltaX: 0 });
    expect(box().scrollLeft).toBe(40);
    await wrapper.trigger('wheel', { deltaY: 10, deltaX: 30 });
    expect(box().scrollLeft).toBe(40);
  });
});
