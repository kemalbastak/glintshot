import { clearMocks, mockConvertFileSrc } from '@tauri-apps/api/mocks';
import { mount } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createAppI18n } from '../../../../src/i18n';
import type { ShelfItem } from '../../../../src/ipc/types';
import { providePlatform } from '../../../../src/windows/platform';
import ShelfCard from '../../../../src/windows/shelf/components/ShelfCard.vue';
import { imageItem, maskedItem, NOW, shelfItem } from '../../../setup/shelf-window';

type Props = InstanceType<typeof ShelfCard>['$props'];

beforeEach(() => mockConvertFileSrc('macos'));
afterEach(() => {
  clearMocks();
  vi.unstubAllGlobals();
});

function card(item: ShelfItem, over: Partial<Props> = {}) {
  return mount(ShelfCard, {
    props: {
      item,
      layout: 'card',
      side: 200,
      selected: false,
      revealedText: null,
      index: null,
      queued: null,
      status: null,
      now: NOW,
      place: 1,
      total: 3,
      ...over,
    },
    global: { plugins: [createAppI18n('en'), providePlatform('macos')] },
  });
}

const link = shelfItem({ kind: 'link', preview: 'https://v2.tauri.app/start' });
const file = shelfItem({ kind: 'file', preview: 'design-v2.pdf', chars: 1, fileCount: 1 });
const present = { id: 1, missing: false, bytes: 2_400_000 };
const missing = { id: 1, missing: true, bytes: null };

interface Case {
  name: string;
  item: ShelfItem;
  props?: Partial<Props>;
  texts: string[];
  onCard?: string[];
  onRow?: string[];
  option: string;
}

const cases: Case[] = [
  {
    name: 'text',
    item: shelfItem(),
    texts: ['Text', 'Meeting notes', 'Notes', '3 min ago'],
    onCard: ['13 characters'],
    option: 'Text, Meeting notes, Notes, 3 min ago',
  },
  {
    name: 'rich text',
    item: shelfItem({ kind: 'richText', chars: 1 }),
    texts: ['Text', 'Meeting notes'],
    onCard: ['1 character'],
    option: 'Text, Meeting notes, Notes, 3 min ago',
  },
  {
    name: 'code',
    item: shelfItem({ kind: 'code', preview: 'if a {\n  b\n}' }),
    texts: ['Code', 'if a {\n  b\n}'],
    option: 'Code, if a { b }, Notes, 3 min ago',
  },
  {
    name: 'link without a title',
    item: link,
    texts: ['v2.tauri.app', 'https://v2.tauri.app/start'],
    onCard: ['Link'],
    option: 'Link, https://v2.tauri.app/start, Notes, 3 min ago',
  },
  {
    name: 'link with a title',
    item: { ...link, title: 'Tauri docs' },
    texts: ['Tauri docs', 'https://v2.tauri.app/start'],
    option: 'Link, Tauri docs, Notes, 3 min ago',
  },
  {
    name: 'image',
    item: imageItem(),
    texts: ['Image', '1120 × 680'],
    option: 'Image, 1120 × 680, Notes, 3 min ago',
  },
  {
    name: 'reduced screenshot',
    item: imageItem({ kind: 'screenshot', reduced: true }),
    texts: ['Screenshot', '1120 × 680 · reduced'],
    option: 'Screenshot, 1120 × 680 · reduced, Notes, 3 min ago',
  },
  {
    name: 'color',
    item: shelfItem({ kind: 'color', preview: 'rgb(242, 181, 68)' }),
    texts: ['Color', 'rgb(242, 181, 68)'],
    option: 'Color, rgb(242, 181, 68), Notes, 3 min ago',
  },
  {
    name: 'file',
    item: file,
    props: { status: present },
    texts: ['PDF', 'design-v2.pdf', '2.4 MB'],
    onCard: ['File'],
    option: 'File, design-v2.pdf, Notes, 3 min ago',
  },
  {
    name: 'several files',
    item: { ...file, fileCount: 3 },
    props: { status: { ...present, bytes: null } },
    texts: ['design-v2.pdf', 'and 2 more'],
    option: 'File, design-v2.pdf, Notes, 3 min ago',
  },
  {
    name: 'missing file',
    item: file,
    props: { status: missing },
    texts: ['design-v2.pdf', 'Missing'],
    option: 'File, design-v2.pdf, Notes, 3 min ago, Missing',
  },
  {
    name: 'masked',
    item: maskedItem(),
    texts: ['•••• 42'],
    onCard: ['IBAN', 'Sensitive data hidden', 'Hold ⌥ to reveal'],
    onRow: ['IBAN hidden'],
    option: 'IBAN, hidden, ends with 42',
  },
  {
    name: 'sensitive text that is not masked',
    item: shelfItem({ sensitive: 'card', preview: '4111 1111' }),
    texts: ['Card number', '4111 1111'],
    option: 'Card number, 4111 1111, Notes, 3 min ago',
  },
  {
    name: 'truncated text',
    item: shelfItem({ truncated: true }),
    texts: ['First 1 MB saved'],
    option: 'Text, Meeting notes, Notes, 3 min ago, First 1 MB saved',
  },
  {
    name: 'pinned text of an unknown app',
    item: shelfItem({ pinned: true, app: null, usedAt: NOW - 5 }),
    texts: ['just now'],
    option: 'Text, Meeting notes, just now, pinned',
  },
  {
    name: 'queued text',
    item: shelfItem(),
    props: { queued: 2 },
    texts: ['2'],
    option: 'Text, Meeting notes, Notes, 3 min ago, Queued 2',
  },
  {
    name: 'queued masked',
    item: maskedItem(),
    props: { queued: 100 },
    texts: ['100'],
    option: 'IBAN, hidden, ends with 42, Queued 100',
  },
];

describe.each(['card', 'row'] as const)('shelf %s', (layout) => {
  it.each(cases)('shows $name', ({ item, props, texts, onCard = [], onRow = [], option }) => {
    const wrapper = card(item, { layout, ...props });
    const own = layout === 'card' ? onCard : onRow;
    for (const text of [...texts, ...own]) expect(wrapper.element.textContent).toContain(text);
    expect(wrapper.attributes('aria-label')).toBe(option);
  });

  it('keeps everything about a masked item but its tail out of the page', () => {
    const { element } = card(maskedItem(), { layout });
    const html = element.outerHTML;
    const leaky = card(maskedItem({ preview: 'TR33-SENTINEL', title: 'SENTINEL' }), { layout });
    expect(leaky.element.outerHTML).toBe(html);
  });

  it('shows the revealed text and keeps the name hidden', async () => {
    const wrapper = card(maskedItem(), { layout, revealedText: 'TR33-REVEALED' });
    expect(wrapper.text()).toContain('TR33-REVEALED');
    expect(wrapper.text()).not.toContain('•••• 42');
    expect(wrapper.attributes('aria-label')).toBe('IBAN, hidden, ends with 42');
    await wrapper.setProps({ revealedText: null });
    expect(wrapper.element.outerHTML).not.toContain('REVEALED');
  });

  it('shows markup as text', () => {
    const preview = '<img src=x onerror=alert(1)>';
    const wrapper = card(shelfItem({ preview }), { layout });
    expect(wrapper.text()).toContain(preview);
    expect(wrapper.find('img').exists()).toBe(false);
  });

  it('loads nothing for a link', () => {
    const loaded = vi.fn();
    vi.stubGlobal('fetch', loaded);
    const wrapper = card(link, { layout });
    expect(wrapper.findAll('[src], [href], link, iframe')).toHaveLength(0);
    expect(loaded).not.toHaveBeenCalled();
  });

  it('shows the thumbnail and an icon once it cannot be loaded', async () => {
    const wrapper = card(imageItem({ id: 7 }), { layout });
    const thumb = wrapper.get('img');
    expect(thumb.attributes('src')).toBe('glintshot://localhost/clip/7/thumb');
    await thumb.trigger('error');
    expect(wrapper.find('img').exists()).toBe(false);
    expect(wrapper.text()).toContain('1120 × 680');
  });

  it('replaces app and time with the number of the key', () => {
    const wrapper = card(shelfItem(), { layout, index: 3 });
    expect(wrapper.get('kbd').text()).toBe('3');
    expect(wrapper.text()).not.toContain('min ago');
  });
});

describe('shelf sources', () => {
  it('write no markup from content', () => {
    const sources = import.meta.glob<string>('../../../../src/windows/shelf/**/*.{ts,vue}', {
      query: '?raw',
      import: 'default',
      eager: true,
    });
    expect(Object.keys(sources).length).toBeGreaterThan(8);
    const markup = /v-html|innerHTML|outerHTML|insertAdjacentHTML/;
    expect(Object.keys(sources).filter((path) => markup.test(sources[path] ?? ''))).toEqual([]);
  });
});

describe('shelf card', () => {
  it.each([
    ['archive.tar.gz', 'GZ'],
    ['photo.jpeg', 'JPEG'],
    ['anim.gif', 'GIF'],
    ['page.xhtml', ''],
    ['Makefile', ''],
    ['.env', ''],
    ['trailing.', ''],
  ])('puts the ending of %s on the badge as "%s"', (preview, badge) => {
    const wrapper = card({ ...file, preview });
    expect(wrapper.get('[data-test="badge"]').text()).toBe(badge);
    expect(wrapper.get('[data-test="badge"]').find('svg').exists()).toBe(badge === '');
  });

  it.each([
    ['HTTPS://user:pw@Example.com:8443/a?b=@c', 'Example.com:8443'],
    ['mailto:someone', 'mailto:someone'],
  ])('titles the address %s with %s', (preview, host) => {
    expect(
      card({ ...link, preview })
        .get('.card__title')
        .text(),
    ).toBe(host);
  });

  it('shows no size for a folder', () => {
    const wrapper = card({ ...file, preview: 'src' }, { status: { ...present, bytes: null } });
    expect(wrapper.text()).toMatch(/src$/);
  });

  it.each([
    [59_999, 'just now'],
    [60_000, '1 min ago'],
    [3_600_000, '1 hour ago'],
    [86_400_000, '1 day ago'],
    [-5_000, 'just now'],
  ])('tells the age of an item used %i ms ago', (elapsed, text) => {
    expect(card(shelfItem({ usedAt: NOW - elapsed })).text()).toContain(text);
  });

  it('is an option with its place in the list', () => {
    const wrapper = card(shelfItem(), { selected: true, place: 4, total: 5000 });
    expect(wrapper.attributes()).toMatchObject({
      role: 'option',
      id: 'shelf-item-1',
      'aria-selected': 'true',
      'aria-posinset': '4',
      'aria-setsize': '5000',
    });
  });
});
