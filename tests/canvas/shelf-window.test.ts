import { clearMocks, mockConvertFileSrc } from '@tauri-apps/api/mocks';
import { commands, page, userEvent } from 'vitest/browser';
import { afterEach, describe, expect, it } from 'vitest';
import '../../src/styles/base.css';
import { createAppI18n, type AppI18n } from '../../src/i18n';
import type {
  Platform,
  ShelfItem,
  ShelfPosition,
  ShelfPreview,
  ShelfView,
} from '../../src/ipc/types';
import { providePlatform } from '../../src/windows/platform';
import ShelfApp from '../../src/windows/shelf/ShelfApp.vue';
import { accessibleName } from '../setup/a11y';
import { mountInBrowser } from '../setup/browser-mount';
import { frameCanvas, noiseFrame } from '../setup/canvas';
import { pseudoI18n } from '../setup/pseudo-locale';
import {
  imageItem,
  maskedItem,
  picturePreview,
  shelfItem,
  shelfPage,
  shelfPreview,
  shelfView,
} from '../setup/shelf-window';
import { routeTauriEvents } from '../setup/tauri-events';

declare module 'vitest/browser' {
  interface BrowserCommands {
    reduceMotion(isReduced: boolean): Promise<void>;
  }
}

type Args = Record<string, unknown>;

interface Shelf {
  host: HTMLElement;
  calls: Array<{ name: string; args: Args }>;
  emit: ReturnType<typeof routeTauriEvents>['emitTo'];
}

const items = [
  shelfItem({ pinned: true }),
  shelfItem({ id: 2, kind: 'code', truncated: true }),
  shelfItem({ id: 3, kind: 'link', preview: 'https://example.com/a/very/long/way' }),
  shelfItem({ id: 4, kind: 'color', preview: 'rgb(242, 181, 68)' }),
  shelfItem({ id: 5, kind: 'file', preview: 'a design with a long name.pdf', fileCount: 3 }),
  maskedItem({ id: 6, sensitive: 'secret' }),
  imageItem({ id: 7, kind: 'screenshot', reduced: true }),
];

const isSide = (position: ShelfPosition): boolean => position === 'left' || position === 'right';
const named = (host: Element, name: string): HTMLElement => {
  const all = [...host.querySelectorAll<HTMLElement>('button, [role="separator"]')];
  const found = all.find((control) => accessibleName(control) === name);
  if (!found) throw new Error(`no control is named ${name}`);
  return found;
};
const panelOf = (host: Element): HTMLElement => host.querySelector('.shelf__panel') as HTMLElement;
const isAtRest = (host: Element): boolean =>
  panelOf(host).classList.contains('shelf__panel--in') &&
  panelOf(host).getAnimations().length === 0;

async function open(
  position: ShelfPosition,
  { width, height }: { width: number; height: number },
  over: Partial<ShelfView> = {},
  { i18n = createAppI18n('en'), platform = 'macos' }: { i18n?: AppI18n; platform?: Platform } = {},
  onCall: (name: string, args: Args) => unknown = () => undefined,
): Promise<Shelf> {
  await page.viewport(width, height);
  const calls: Shelf['calls'] = [];
  const view = shelfView({
    position,
    size: isSide(position) ? width : height,
    min: 100,
    max: 2000,
    page: shelfPage(items),
    ...over,
  });
  const answers: Record<string, unknown> = { shelf_ready: view, shelf_file_status: [] };
  const { emitTo } = routeTauriEvents('shelf', (name, args) => {
    calls.push({ name, args });
    return onCall(name, args) ?? answers[name] ?? null;
  });
  mockConvertFileSrc('macos');
  const host = mountInBrowser(ShelfApp, {}, [i18n, providePlatform(platform)]);
  await expect.poll(() => host.querySelectorAll('[role="option"]').length).toBeGreaterThan(0);
  return { host, calls, emit: emitTo };
}

afterEach(clearMocks);

const isSeen = (node: Element): boolean => node.getClientRects().length > 0;

function escaping(host: Element): string[] {
  const panel = panelOf(host).getBoundingClientRect();
  const tabs = host.querySelector('[role="tablist"]');
  return [...host.querySelectorAll('button, input, .header__paused')]
    .filter(
      (node) =>
        isSeen(node) && !(tabs && tabs.scrollWidth > tabs.clientWidth && tabs.contains(node)),
    )
    .filter((node) => {
      const box = node.getBoundingClientRect();
      return (
        box.left < panel.left ||
        box.right > panel.right ||
        box.top < panel.top ||
        box.bottom > panel.bottom
      );
    })
    .map(accessibleName);
}

function cut(host: Element): string[] {
  return [...host.querySelectorAll('button, .header__paused, .actions, .header')]
    .filter((node) => isSeen(node) && node.scrollWidth > node.clientWidth)
    .map((node) => `${node.className} ${accessibleName(node)}`);
}

function overlapping(host: Element): string[] {
  const tabs = host.querySelector('[role="tablist"]') as Element;
  const parts = [
    ...host.querySelectorAll(
      '.header__search, .header__paused, .header__sections > button, .queue__button, .dock__button, .actions__button',
    ),
    tabs,
    host.querySelector('[role="listbox"]') as Element,
  ].filter(isSeen);
  const boxes = parts.map((node) => ({ node, box: node.getBoundingClientRect() }));
  return boxes.flatMap(({ node, box }, index) =>
    boxes
      .slice(index + 1)
      .filter(
        ({ box: other }) =>
          Math.min(box.right, other.right) - Math.max(box.left, other.left) > 0.5 &&
          Math.min(box.bottom, other.bottom) - Math.max(box.top, other.top) > 0.5,
      )
      .map(({ node: other }) => `${node.className} × ${other.className}`),
  );
}

const hasActions = (host: Element): boolean => host.querySelector('.actions') !== null;

const texts: Array<[string, () => AppI18n, Platform]> = [
  ['English', () => createAppI18n('en'), 'macos'],
  ['Turkish', () => createAppI18n('tr'), 'windows'],
  ['40 % longer', pseudoI18n, 'windows'],
];
const wide = (['bottom', 'top'] as const).flatMap((position) => [
  ...[220, 259, 260, 300, 380, 540].map((height) => [position, 1232, height] as const),
  ...[899, 900, 1099, 1100].map((width) => [position, width, 300] as const),
]);
const tall = (['left', 'right'] as const).flatMap((position) =>
  [300, 379, 380, 720].map((width) => [position, width, 620] as const),
);

const fullQueue = [7, 3, ...Array.from({ length: 98 }, (_, n) => n + 100)];
const full = { saving: false, queue: fullQueue };

describe.each(texts)('layout with %s texts', (_name, i18n, platform) => {
  it.each(wide)('%s shelf of %i × %i', async (position, width, height) => {
    const { host } = await open(position, { width, height }, full, { i18n: i18n(), platform });
    await expect.poll(() => isAtRest(host)).toBe(true);
    expect(escaping(host)).toEqual([]);
    expect(cut(host)).toEqual([]);
    expect(overlapping(host)).toEqual([]);
    expect(hasActions(host)).toBe(height >= 260);

    const list = host.querySelector('[role="listbox"]') as Element;
    const room = height - (height >= 260 ? 100 : 60);
    expect(list.getBoundingClientRect().height).toBeCloseTo(room, 1);
    const side = Math.min(280, Math.max(160, room));
    for (const card of host.querySelectorAll('[role="option"]')) {
      const box = card.getBoundingClientRect();
      expect([box.width, box.height]).toEqual([side, side]);
    }
  });

  it.each(tall)('%s shelf of %i × %i', async (position, width, height) => {
    const { host } = await open(position, { width, height }, full, { i18n: i18n(), platform });
    await expect.poll(() => isAtRest(host)).toBe(true);
    expect(escaping(host)).toEqual([]);
    expect(cut(host)).toEqual([]);
    expect(overlapping(host)).toEqual([]);
    expect(hasActions(host)).toBe(true);
    const apps = [...host.querySelectorAll('.card__app')].filter(isSeen);
    expect(apps.length > 0).toBe(width >= 380);
    const list = host.querySelector('[role="listbox"]') as Element;
    list.scrollTop = list.scrollHeight;
    await expect.poll(() => host.querySelector('.card__thumb')).not.toBeNull();
    const thumb = host.querySelector('.card__thumb')?.getBoundingClientRect();
    expect(thumb && [thumb.width, thumb.height]).toEqual([width < 380 ? 72 : 96, 60]);
  });
});

describe('layout by width', () => {
  it.each([
    [1099, ['Paste', 'Unpin', 'Add to section', 'Add to queue', 'Delete'], false],
    [
      1100,
      [
        'Paste',
        'Paste as plain text',
        'Unpin',
        'Add to section',
        'Add to queue',
        'Delete',
        'Close',
      ],
      true,
    ],
  ])('%i px shows the buttons %j and the words of the chip: %s', async (width, buttons, words) => {
    const { host } = await open('bottom', { width, height: 300 }, { saving: false });
    const shown = [...host.querySelectorAll('.actions button')].filter(isSeen).map(accessibleName);
    expect(shown).toEqual(buttons);
    const chip = host.querySelector('.header__paused-text')?.getBoundingClientRect();
    expect((chip?.width ?? 0) > 1).toBe(words);
  });

  it('scrolls the selected section into view when the sections do not fit', async () => {
    const { host } = await open('bottom', { width: 560, height: 300 }, {}, { i18n: pseudoI18n() });
    const tabs = host.querySelector('[role="tablist"]') as HTMLElement;
    expect(tabs.scrollWidth).toBeGreaterThan(tabs.clientWidth);
    for (let turn = 0; turn < 4; turn += 1) await userEvent.keyboard('{Tab}');
    const right = (): number =>
      tabs.querySelector('[aria-selected="true"]')?.getBoundingClientRect().right ?? Infinity;
    await expect.poll(right).toBeLessThanOrEqual(tabs.getBoundingClientRect().right + 0.5);
    expect(tabs.scrollLeft).toBeGreaterThan(0);
  });

  it('shows the whole dock menu in the lowest shelf', async () => {
    const { host } = await open('top', { width: 900, height: 220 });
    await userEvent.click(named(host, 'Change panel position'));
    const menu = host.querySelector('[role="menu"]')?.getBoundingClientRect();
    expect(menu?.bottom).toBeLessThanOrEqual(220);
    expect(menu?.right).toBeLessThanOrEqual(900);
    expect(escaping(host)).toEqual([]);
  });

  it('shows an error over the cards of a shelf without buttons', async () => {
    const size = { width: 900, height: 240 };
    const { host } = await open('bottom', size, {}, {}, (name) => {
      if (name !== 'shelf_paste') return undefined;
      throw { code: 'clipboard-failed', messageKey: 'error.clipboard-failed', params: {} };
    });
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => host.querySelector('[role="alert"]')).not.toBeNull();
    const strip = host.querySelector('.actions')?.getBoundingClientRect();
    expect(strip?.bottom).toBeGreaterThanOrEqual(238);
    expect(strip?.height).toBe(36);
    expect(host.querySelector('[role="listbox"]')?.getBoundingClientRect().height).toBe(180);
  });
});

describe('sections of the user', () => {
  const sections = Array.from({ length: 20 }, (_, n) => ({
    id: n + 1,
    name: `${n + 1} ${'long name '.repeat(4)}`.slice(0, 40),
  }));
  const tabsOf = (host: Element): HTMLElement =>
    host.querySelector('[role="tablist"]') as HTMLElement;
  const tabNamed = (host: Element, name: string): HTMLElement =>
    [...tabsOf(host).querySelectorAll<HTMLElement>('[role="tab"]')].find(
      (tab) => accessibleName(tab) === name,
    ) as HTMLElement;
  const isWithin = (inner: Element, outer: Element): boolean => {
    const [a, b] = [inner.getBoundingClientRect(), outer.getBoundingClientRect()];
    return (
      a.left >= b.left - 0.5 &&
      a.right <= b.right + 0.5 &&
      a.top >= b.top - 0.5 &&
      a.bottom <= b.bottom + 0.5
    );
  };
  const fades = (host: Element): [string, string] => {
    const style = getComputedStyle(tabsOf(host));
    return [style.getPropertyValue('--fade-before'), style.getPropertyValue('--fade-after')];
  };
  const last = sections.at(-1)?.name.trim() ?? '';
  const docks = [
    ['left', { width: 280, height: 620 }],
    ['right', { width: 380, height: 620 }],
    ['bottom', { width: 900, height: 300 }],
    ['top', { width: 1232, height: 220 }],
  ] as const;

  it.each(docks)('25 tabs fit a %s shelf of %j', async (position, size) => {
    const { host } = await open(position, size, { sections, saving: false });
    await expect.poll(() => isAtRest(host)).toBe(true);
    const tabs = tabsOf(host);
    expect(tabs.querySelectorAll('[role="tab"]')).toHaveLength(25);
    for (const tab of tabs.querySelectorAll('[role="tab"]')) {
      expect(tab.getBoundingClientRect().width).toBeLessThanOrEqual(160);
    }
    expect(tabNamed(host, last).title.trim()).toBe(last);
    for (const name of ['New section', 'Change panel position']) {
      expect(isWithin(named(host, name), panelOf(host)), name).toBe(true);
    }
    expect(overlapping(host)).toEqual([]);
    expect(tabs.getBoundingClientRect().height).toBe(isSide(position) ? 3 * 36 + 2 * 4 : 36);
    if (isSide(position)) {
      expect(tabs.scrollHeight).toBeGreaterThan(tabs.clientHeight);
      expect(tabs.offsetWidth - tabs.clientWidth).toBe(6);
      expect(tabs.scrollWidth).toBeLessThanOrEqual(tabs.clientWidth);
    }

    await userEvent.keyboard('{Shift>}{Tab}{/Shift}');
    await expect.poll(() => isWithin(tabNamed(host, last), tabs)).toBe(true);
    expect(isWithin(named(host, 'Section options'), panelOf(host))).toBe(true);
    tabNamed(host, 'All').focus();
    await expect.poll(() => isWithin(tabNamed(host, 'All'), tabs)).toBe(true);
  });

  it('shows a long name in the row of actions without pushing a button out', async () => {
    const page = shelfPage([imageItem({ id: 1, pinned: true, section: 1 }), ...items.slice(1)]);
    for (const width of [560, 1100]) {
      const size = { width, height: 300 };
      const { host } = await open('bottom', size, { sections, page }, { i18n: pseudoI18n() });
      await expect.poll(() => isAtRest(host)).toBe(true);
      const label = host.querySelector('.actions [aria-haspopup="menu"] .actions__label');
      expect(label?.textContent).toBe(sections[0]?.name);
      expect(label?.getBoundingClientRect().width).toBe(160);
      expect(escaping(host)).toEqual([]);
      host.remove();
    }
  });

  it('fades only the side of a wide shelf that has more', async () => {
    const { host } = await open('bottom', { width: 900, height: 300 }, { sections });
    const tabs = tabsOf(host);
    await expect.poll(() => fades(host)).toEqual(['0px', '24px']);
    tabs.scrollLeft = 200;
    await expect.poll(() => fades(host)).toEqual(['24px', '24px']);
    tabs.scrollLeft = tabs.scrollWidth;
    await expect.poll(() => fades(host)).toEqual(['24px', '0px']);
    const few = await open('bottom', { width: 1232, height: 300 });
    await expect.poll(() => fades(few.host)).toEqual(['0px', '0px']);
  });

  it.each(docks)('every popover stays inside a %s shelf of %j', async (position, size) => {
    const { host } = await open(position, size, { sections }, { i18n: pseudoI18n() }, (name) => {
      if (name === 'shelf_items') return { ...shelfPage(items), queue: [] };
      if (name !== 'shelf_section_create') return undefined;
      throw { code: 'invalid-input', messageKey: 'shelf.section.limit', params: {} };
    });
    await expect.poll(() => isAtRest(host)).toBe(true);
    const popover = (): Element => host.querySelector('.popover') as Element;
    const inside = (): boolean => isWithin(popover(), panelOf(host));
    const plus = host.querySelector('.header__sections > button:last-of-type') as HTMLElement;

    await userEvent.click(plus);
    await userEvent.keyboard('Work{Enter}');
    await expect.poll(() => popover().querySelector('[role="alert"]')).not.toBeNull();
    expect(inside()).toBe(true);
    await userEvent.keyboard('{Escape}');
    expect(document.activeElement).toBe(plus);

    await userEvent.keyboard('{Shift>}{Tab}{/Shift}');
    await userEvent.click(plus.previousElementSibling as Element);
    expect(inside()).toBe(true);
    await userEvent.click(popover().querySelector('[role="menuitem"]:last-of-type') as Element);
    await expect.poll(() => popover().querySelector('[role="alertdialog"]')).not.toBeNull();
    expect(inside()).toBe(true);
    await userEvent.keyboard('{Escape}');

    await userEvent.keyboard('{Meta>}s{/Meta}');
    await expect.poll(() => popover()?.querySelectorAll('[role^="menuitem"]').length).toBe(22);
    expect(inside()).toBe(true);
    await expect.poll(() => isWithin(document.activeElement as Element, popover())).toBe(true);
  });
});

describe('the mouse and the keys', () => {
  const size = { width: 1232, height: 300 };

  it('leaves the focus in the search after a click on a button', async () => {
    const { host, calls } = await open('bottom', size);
    const search = host.querySelector('[role="combobox"]');
    await expect.poll(() => isAtRest(host)).toBe(true);
    for (const name of ['Unpin', 'Links']) {
      await userEvent.click(named(host, name));
      expect(document.activeElement, name).toBe(search);
    }
    expect(calls.filter(({ name }) => name === 'shelf_pin')).toHaveLength(1);
  });

  it('opens the dock menu and picks with the keys alone', async () => {
    const { host, calls } = await open('bottom', size);
    await userEvent.keyboard('{F6}{F6}{Enter}');
    await expect.poll(() => accessibleName(document.activeElement as Element)).toBe('Bottom');
    await userEvent.keyboard('{ArrowDown}{Enter}');
    await expect.poll(() => calls.some(({ name }) => name === 'shelf_set_position')).toBe(true);
    expect(calls.find(({ name }) => name === 'shelf_set_position')?.args).toEqual({
      position: 'top',
    });
    expect(document.activeElement).toBe(host.querySelector('[role="combobox"]'));
    expect(calls.some(({ name }) => name === 'shelf_paste')).toBe(false);
  });

  it('resizes with a real drag and commits once', async () => {
    const side = { width: 380, height: 620 };
    const { host, calls } = await open('left', side, {}, {}, (name, args) =>
      name === 'shelf_resize'
        ? { position: 'left', size: args.size, min: 100, max: 2000 }
        : undefined,
    );
    await expect.poll(() => isAtRest(host)).toBe(true);
    const grip = named(host, 'Resize panel');
    await userEvent.dragAndDrop(grip, host.querySelector('[role="listbox"]') as Element);
    const resizes = () =>
      calls.filter(({ name }) => name === 'shelf_resize').map(({ args }) => args);
    await expect.poll(() => resizes().at(-1)?.commit).toBe(true);
    expect(resizes().filter(({ commit }) => commit)).toHaveLength(1);
    expect(resizes().at(-1)?.size).toBeLessThan(300);
    expect(resizes().at(-1)?.size).toBeGreaterThan(100);
    expect(document.activeElement).toBe(host.querySelector('[role="combobox"]'));
  });
});

describe('the paste queue', () => {
  const docks = [
    ['left', { width: 280, height: 620 }],
    ['right', { width: 280, height: 620 }],
    ['bottom', { width: 900, height: 220 }],
    ['top', { width: 900, height: 220 }],
  ] as const;
  const boxOf = (node: Element | null): DOMRect => {
    if (!node) throw new Error('there is no such element');
    return node.getBoundingClientRect();
  };
  const isInside = (inner: DOMRect, outer: DOMRect): boolean =>
    inner.width > 0 &&
    inner.left >= outer.left &&
    inner.right <= outer.right &&
    inner.top >= outer.top &&
    inner.bottom <= outer.bottom;
  const chipOf = (host: Element): HTMLElement =>
    host.querySelector('.queue__button') as HTMLElement;

  it.each(docks)('fits a %s shelf of %j with its menu and its numbers', async (position, size) => {
    const queue = [...Array.from({ length: 93 }, (_, n) => n + 100), 1, 2, 3, 4, 5, 6, 7];
    const { host } = await open(position, size, { queue }, { i18n: pseudoI18n() });
    await expect.poll(() => isAtRest(host)).toBe(true);
    const chip = boxOf(chipOf(host));
    expect([chip.width >= 36, chip.height]).toEqual([true, 36]);
    expect(isInside(chip, boxOf(panelOf(host)))).toBe(true);
    for (const beside of ['.header__search', '.dock__button']) {
      expect(boxOf(host.querySelector(beside)).top, beside).toBe(chip.top);
    }
    expect(escaping(host)).toEqual([]);
    expect(cut(host)).toEqual([]);
    expect(overlapping(host)).toEqual([]);
    const order = chipOf(host).compareDocumentPosition(
      host.querySelector('.dock__button') as Element,
    );
    expect(order & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    const badges = [...host.querySelectorAll('[data-test="queued"]')];
    expect(badges.length).toBeGreaterThan(3);
    for (const badge of badges) {
      const card = badge.closest('[role="option"]');
      expect(isInside(boxOf(badge), boxOf(card)), badge.textContent ?? '').toBe(true);
      expect(badge.scrollWidth).toBeLessThanOrEqual(badge.clientWidth);
    }

    await userEvent.click(chipOf(host));
    const popover = host.querySelector('.popover') as HTMLElement;
    expect(isInside(boxOf(popover), boxOf(panelOf(host)))).toBe(true);
    expect(popover.scrollWidth).toBeLessThanOrEqual(popover.clientWidth);
  });

  it('is cleared with the keys alone', async () => {
    const size = { width: 1232, height: 300 };
    const { host, calls } = await open('bottom', size, { queue: [1, 2] }, {}, (name) =>
      name === 'shelf_queue_clear' ? [] : undefined,
    );
    await expect.poll(() => isAtRest(host)).toBe(true);
    await userEvent.keyboard('{F6}{F6}');
    expect(document.activeElement).toBe(chipOf(host));
    expect(getComputedStyle(chipOf(host)).outlineStyle).toBe('solid');
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => accessibleName(document.activeElement as Element)).toBe('Paste next');
    await userEvent.keyboard('{Escape}');
    expect(document.activeElement).toBe(chipOf(host));
    await userEvent.keyboard('{Enter}');
    await userEvent.keyboard('{ArrowDown}{Enter}');
    await expect.poll(() => chipOf(host)).toBeNull();
    expect(calls.filter(({ name }) => name === 'shelf_queue_clear')).toHaveLength(1);
    expect(calls.some(({ name }) => name === 'shelf_paste')).toBe(false);
    expect(document.activeElement).toBe(host.querySelector('[role="combobox"]'));
  });

  it('has no motion at all for a person who asked for less', async () => {
    await commands.reduceMotion(true);
    try {
      const { host } = await open('bottom', { width: 1232, height: 300 }, { queue: [1, 2] });
      await userEvent.click(chipOf(host));
      expect(host.querySelector('[role="menu"]')).not.toBeNull();
      expect(document.getAnimations()).toEqual([]);
      const moving = [...host.querySelectorAll('*')].filter((node) => {
        const { animationName, transitionDuration } = getComputedStyle(node);
        return animationName !== 'none' || transitionDuration !== '0s';
      });
      expect(moving).toEqual([]);
    } finally {
      await commands.reduceMotion(false);
    }
  });
});

describe('motion', () => {
  const size = { width: 1232, height: 300 };

  it('reports the paint only after a frame that had the items', async () => {
    const framesWithItems: number[] = [];
    let isWatching = true;
    const watch = (at: number): void => {
      if (document.querySelector('[role="option"]')) framesWithItems.push(at);
      if (isWatching) requestAnimationFrame(watch);
    };
    requestAnimationFrame(watch);
    let framesAtPaint = 0;
    const { host } = await open('bottom', size, {}, {}, (name) => {
      if (name === 'shelf_painted') framesAtPaint = framesWithItems.length;
      return undefined;
    });
    await expect.poll(() => framesAtPaint).toBeGreaterThan(0);
    isWatching = false;
    await expect.poll(() => isAtRest(host)).toBe(true);
    expect(getComputedStyle(panelOf(host)).opacity).toBe('1');
  });

  it.each([
    ['bottom', 0, 24],
    ['top', 0, -24],
    ['left', -24, 0],
    ['right', 24, 0],
  ] as const)('moves the %s shelf out by %i, %i and then reports it hidden', async (dock, x, y) => {
    const window = isSide(dock) ? { width: 380, height: 620 } : size;
    const { host, calls, emit } = await open(dock, window);
    await expect.poll(() => isAtRest(host)).toBe(true);
    const hides = () => calls.filter(({ name }) => name === 'shelf_hidden').map(({ args }) => args);
    const panel = panelOf(host);
    emit('shelf', 'shelf:hide', { generation: 1, animate: true });
    await expect.poll(() => panel.getAnimations().length, { interval: 5 }).toBe(2);
    const motions = panel.getAnimations();
    for (const motion of motions) {
      expect(motion.effect?.getComputedTiming().duration).toBe(120);
      motion.pause();
      motion.currentTime = 119.99;
    }
    const { transform, opacity } = getComputedStyle(panel);
    const { e, f } = new DOMMatrix(transform);
    expect([e, f].map((moved) => Math.round(moved) + 0)).toEqual([x, y]);
    expect(Number(opacity)).toBeLessThan(0.01);
    expect(hides()).toEqual([]);

    for (const motion of motions) motion.play();
    await expect.poll(hides).toEqual([{ generation: 1 }]);
    expect(host.querySelector('[role="dialog"]')).toBeNull();
  });

  it('has no motion for a person who asked for less', async () => {
    await commands.reduceMotion(true);
    try {
      const { host, calls, emit } = await open('bottom', size);
      const panel = panelOf(host);
      expect(getComputedStyle(panel)).toMatchObject({ opacity: '1', transform: 'none' });
      const motions: number[] = [];
      const watcher = new MutationObserver(() => motions.push(panel.getAnimations().length));
      watcher.observe(panel, { attributes: true });
      await expect.poll(() => panel.classList.contains('shelf__panel--in')).toBe(true);
      emit('shelf', 'shelf:hide', { generation: 1, animate: true });
      await expect.poll(() => calls.some(({ name }) => name === 'shelf_hidden')).toBe(true);
      watcher.disconnect();
      expect(motions.length).toBeGreaterThan(0);
      expect(Math.max(...motions)).toBe(0);
    } finally {
      await commands.reduceMotion(false);
    }
  });
});

describe('the preview', () => {
  const DOCK = { bottom: 300, top: 300, left: 380, right: 380 } as const;
  const docks = ['bottom', 'top', 'left', 'right'] as const;
  const part = (host: Element, selector: string): HTMLElement => {
    const found = host.querySelector<HTMLElement>(selector);
    if (!found) throw new Error(`nothing matches ${selector}`);
    return found;
  };
  const paneOf = (host: Element): HTMLElement => part(host, '[role="region"]');
  const contentOf = (host: Element): HTMLElement => part(host, '[role="region"] [role="group"]');
  const detailsOf = (host: Element): HTMLElement => part(host, '.details');
  const fromDockedEdge = (host: Element, position: ShelfPosition): number[] => {
    const box = part(host, '[role="listbox"]').getBoundingClientRect();
    const along = {
      bottom: window.innerHeight - box.bottom,
      top: box.top,
      left: box.left,
      right: window.innerWidth - box.right,
    };
    return [along[position], box.width, box.height].map(Math.round);
  };

  async function preview(
    position: ShelfPosition,
    paneSide: number,
    {
      item = shelfItem(),
      content = shelfPreview({ item }),
      i18n = createAppI18n('en'),
      picture,
    }: { item?: ShelfItem; content?: ShelfPreview; i18n?: AppI18n; picture?: string } = {},
    over: Partial<ShelfView> = {},
  ) {
    const size = DOCK[position];
    const isVertical = isSide(position);
    const small = isVertical ? { width: size, height: 620 } : { width: paneSide + 2, height: size };
    const large = isVertical
      ? { width: size + paneSide, height: 620 }
      : { width: paneSide + 2, height: size + 450 };
    const frame = { position, size, min: 100, max: 2000 };
    const answers: Record<string, unknown> = {
      shelf_preview: content,
      shelf_preview_frame: frame,
    };
    const shelf = await open(
      position,
      small,
      { page: shelfPage([item, ...items.slice(1)], { total: 120 }), ...over },
      { i18n },
      (name) => answers[name],
    );
    if (picture) Object.assign(window.__TAURI_INTERNALS__, { convertFileSrc: () => `${picture}#` });
    await expect.poll(() => isAtRest(shelf.host)).toBe(true);
    const before = fromDockedEdge(shelf.host, position);
    await userEvent.keyboard(' ');
    await page.viewport(large.width, large.height);
    await expect.poll(() => paneOf(shelf.host).getBoundingClientRect().width).toBe(paneSide);
    return { ...shelf, before, small };
  }

  const pictureOf = async (width: number, height: number): Promise<string> => {
    const canvas = frameCanvas(noiseFrame(width, height));
    const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, 'image/png'));
    return URL.createObjectURL(blob as Blob);
  };

  const sides = docks.flatMap((dock) => [
    [dock, 719, 'below'] as const,
    [dock, 720, 'beside'] as const,
  ]);

  it.each(sides)('of a %s shelf, %i px wide, has its details %s', async (dock, side, where) => {
    const item = imageItem({ app: 'Safari' });
    const content = { ...picturePreview('done', 'words'), item };
    const { host, before, small } = await preview(dock, side, {
      item,
      content,
      i18n: pseudoI18n(),
    });
    const [shown, details] = [contentOf(host), detailsOf(host)].map((node) =>
      node.getBoundingClientRect(),
    ) as [DOMRect, DOMRect];
    if (where === 'below') expect(details.top).toBeGreaterThanOrEqual(shown.bottom);
    else expect(details.left).toBeGreaterThanOrEqual(shown.right);
    expect(shown.height).toBeGreaterThan(100);
    expect(cut(host)).toEqual([]);

    expect(fromDockedEdge(host, dock)).toEqual(before);
    await userEvent.keyboard(' ');
    expect(host.querySelector('[role="region"]')).toBeNull();
    expect(fromDockedEdge(host, dock)).toEqual(before);
    const panel = panelOf(host).getBoundingClientRect();
    expect(isSide(dock) ? panel.width : panel.height).toBe(
      isSide(dock) ? small.width : small.height,
    );
  });

  it.each<[string, () => Promise<Parameters<typeof preview>[2]>]>([
    ['a long word', async () => ({ content: shelfPreview({ text: 'w'.repeat(5_000) }) })],
    [
      '20,000 characters',
      async () => ({
        content: shelfPreview({ text: 'some words '.repeat(1_819).slice(0, 20_000) }),
      }),
    ],
    [
      'a picture of 1 × 5,000 px',
      async () => ({
        item: imageItem({ width: 1, height: 5_000 }),
        content: picturePreview('empty'),
        picture: await pictureOf(1, 5_000),
      }),
    ],
  ])('scrolls %s inside', async (_name, make) => {
    const { host } = await preview('bottom', 900, await make());
    const content = contentOf(host);
    await expect.poll(() => content.scrollHeight).toBeGreaterThan(content.clientHeight);
    expect(content.scrollWidth).toBeLessThanOrEqual(content.clientWidth);
    content.scrollTop = 100;
    expect(content.scrollTop).toBeGreaterThan(0);
    const [inner, outer] = [content, paneOf(host)].map((node) => node.getBoundingClientRect()) as [
      DOMRect,
      DOMRect,
    ];
    expect(inner.bottom).toBeLessThanOrEqual(outer.bottom);
    expect(document.documentElement.scrollHeight).toBe(window.innerHeight);
  });

  it('shows the whole picture when it is there and the thumb when it cannot be opened', async () => {
    const item = imageItem({ width: 1000, height: 900 });
    const content = picturePreview('empty');
    const picture = await pictureOf(1000, 900);
    const opened = await preview('bottom', 900, { item, content, picture });
    const images = () => [...paneOf(opened.host).querySelectorAll('img')].filter(isSeen);
    await expect.poll(() => images().map(({ src }) => src)).toEqual([`${picture}#/clip/1/image`]);
    const box = images()[0]?.getBoundingClientRect() as DOMRect;
    const room = contentOf(opened.host).getBoundingClientRect();
    expect(box.width).toBeLessThanOrEqual(room.width);
    expect(box.height).toBeCloseTo(room.height, 0);
    expect(contentOf(opened.host).scrollHeight).toBe(contentOf(opened.host).clientHeight);

    await userEvent.keyboard(' ');
    Object.assign(window.__TAURI_INTERNALS__, {
      convertFileSrc: () => 'data:image/png;base64,iVBORw0KGgo#',
    });
    await userEvent.keyboard(' ');
    await expect
      .poll(() => paneOf(opened.host).textContent)
      .toContain('Picture could not be opened');
    expect(opened.host.querySelector('[aria-busy="true"]')).toBeNull();
  });

  it('reaches every button of the details with Tab and shows where the focus is', async () => {
    const item = imageItem();
    const { host } = await preview('bottom', 900, {
      item,
      content: picturePreview('done', 'words'),
    });
    const wanted = [...detailsOf(host).querySelectorAll('button')].map(accessibleName);
    expect(wanted).toContain('Open in editor');
    const reached: string[] = [];
    for (let turn = 0; turn < 30 && reached.length < wanted.length; turn += 1) {
      await userEvent.keyboard('{Tab}');
      const focused = document.activeElement as HTMLElement;
      if (!detailsOf(host).contains(focused)) continue;
      expect(getComputedStyle(focused).outlineStyle).toBe('solid');
      reached.push(accessibleName(focused));
    }
    expect(reached).toEqual(wanted);
  });

  it('lets Tab go once over every control of the shelf and the preview and out again', async () => {
    const opened = await preview(
      'bottom',
      900,
      { item: imageItem(), content: picturePreview('done', 'words') },
      { sections: [{ id: 1, name: 'Work' }], queue: [1, 2] },
    );
    const { host } = opened;
    const wanted = [...host.querySelectorAll<HTMLElement>('[tabindex="0"], input')].filter(
      (node) => isSeen(node) && !node.closest('[inert]'),
    );
    const names = wanted.map(accessibleName);
    expect(names).toEqual(expect.arrayContaining(['Paste queue, 2 items', 'Work', 'New section']));
    const reached: Element[] = [document.activeElement as Element];
    for (let turn = 1; turn < wanted.length; turn += 1) {
      await userEvent.keyboard('{Tab}');
      const focused = document.activeElement as HTMLElement;
      expect(getComputedStyle(focused).outlineStyle, accessibleName(focused)).toBe('solid');
      reached.push(focused);
    }
    expect(reached.map(accessibleName)).toEqual(names);
    expect(new Set(reached).size).toBe(wanted.length);
    await userEvent.keyboard('{Tab}');
    expect(document.activeElement).not.toBe(wanted.at(-1));
  });

  it('fades in, but not for a person who asked for less motion', async () => {
    const usual = await preview('bottom', 900);
    expect(getComputedStyle(paneOf(usual.host)).animationDuration).toBe('0.16s');
    usual.host.remove();
    await commands.reduceMotion(true);
    try {
      const { host } = await preview('bottom', 900);
      expect(getComputedStyle(paneOf(host)).animationName).toBe('none');
      expect(paneOf(host).getAnimations()).toEqual([]);
    } finally {
      await commands.reduceMotion(false);
    }
  });

  it('is on the screen within 50 ms of the key with a picture of 3024 × 1964', async () => {
    const size = { width: 3024, height: 1964 };
    const item = imageItem(size);
    const picture = await pictureOf(size.width, size.height);
    const { host } = await preview('bottom', 900, {
      item,
      content: picturePreview('reading'),
      picture,
    });
    const nextFrame = () => new Promise((resolve) => requestAnimationFrame(resolve));
    const press = () =>
      document.activeElement?.dispatchEvent(
        new KeyboardEvent('keydown', { key: ' ', bubbles: true, cancelable: true }),
      );
    const times: number[] = [];
    for (let turn = 0; turn < 20; turn += 1) {
      press();
      await expect.poll(() => host.querySelector('[role="region"]')).toBeNull();
      const startedAt = performance.now();
      press();
      await nextFrame();
      expect(paneOf(host).getBoundingClientRect().height).toBeGreaterThan(100);
      times.push(performance.now() - startedAt);
    }
    const p95 = times.sort((a, b) => a - b)[18] ?? Infinity;
    const message = `preview p95 ${p95.toFixed(1)} ms, limit 50 ms`;
    console.info(message);
    if (import.meta.env.GLINTSHOT_PERF === 'enforce') expect(p95, message).toBeLessThanOrEqual(50);
  });
});
