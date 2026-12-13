import { flushPromises, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { findByName, parseLicences } from '../../../src/windows/settings/licences';
import { missingAccessibleNames } from '../../setup/a11y';
import { settingsWindow } from '../../setup/settings-window';
import { appInfo, updaterView } from '../../setup/updater';

const COMPONENTS = 'Open-source components';
const TEXTS = ['MIT text', '<img src="x"> https://example.test/licence', 'Apache text'];

const crate = (index: number) => ({
  name: `crate-${String(index).padStart(3, '0')}`,
  version: `1.0.${index}`,
  license: 'MIT OR Apache-2.0',
  kind: 'crate',
  texts: [0, 2],
});
const file = {
  packages: [
    { name: 'Inter', version: '4.1', license: 'OFL-1.1', kind: 'font', texts: [1] },
    ...Array.from({ length: 119 }, (_, index) => crate(index)),
  ],
  texts: TEXTS,
};

describe('licence file', () => {
  it('gives each component its own texts', () => {
    const entries = parseLicences(file);
    expect(entries).toHaveLength(120);
    expect(entries[1]).toEqual({
      name: 'crate-000',
      version: '1.0.0',
      license: 'MIT OR Apache-2.0',
      texts: ['MIT text', 'Apache text'],
    });
  });

  it.each([
    ['no object', null],
    ['no list', { texts: [] }],
    ['a text that is missing', { ...file, texts: TEXTS.slice(0, 1) }],
    ['a name that is no text', { packages: [{ ...crate(1), name: 1 }], texts: TEXTS }],
    ['a text that is no text', { ...file, texts: [0, 1, 2] }],
  ])('is refused with %s', (_name, json) => {
    expect(() => parseLicences(json)).toThrow('internal');
  });

  it('is searched by name without regard to case and outer spaces', () => {
    const names = (query: string) => findByName(parseLicences(file), query).map(({ name }) => name);
    expect(names(' iNTer ')).toEqual(['Inter']);
    expect(names('crate-11')).toHaveLength(9);
    expect(names('OFL')).toEqual([]);
    expect(names('')).toHaveLength(120);
  });
});

describe('licence list', () => {
  let page: ReturnType<typeof settingsWindow>;
  let wrapper: VueWrapper;
  const load = vi.fn<(address: string) => Promise<Response>>();
  const answer = (body: unknown, status = 200) =>
    load.mockImplementation(() => Promise.resolve(new Response(JSON.stringify(body), { status })));

  beforeEach(async () => {
    load.mockReset();
    answer(file);
    vi.stubGlobal('fetch', load);
    page = settingsWindow();
    page.responses.app_info = () => appInfo({ links: true });
    page.responses.updater_state = () => updaterView();
    wrapper = await page.open('#about');
  });
  afterEach(() => {
    page.close();
    vi.unstubAllGlobals();
  });

  const openList = async () => {
    await page.button(COMPONENTS).trigger('click');
    await flushPromises();
  };
  const rows = () => wrapper.findAll('[data-test="component"]');
  const row = (index: number) => {
    const found = rows()[index];
    if (!found) throw new Error(`no component ${index}`);
    return found;
  };
  const search = (text: string) => wrapper.get('input[type="search"]').setValue(text);

  it('reads the bundled file only once the list is opened', async () => {
    expect(load).not.toHaveBeenCalled();
    await openList();
    expect(load).toHaveBeenCalledTimes(1);
    expect(load.mock.calls[0]?.[0]).toMatch(/third-party-licenses.*\.json/);
    expect(load.mock.calls[0]?.[0]).not.toMatch(/^https?:/);
    expect(row(0).text()).toContain('Inter');
    expect(row(0).text()).toContain('4.1');
    expect(row(0).text()).toContain('OFL-1.1');
    expect(missingAccessibleNames(wrapper.element as Element)).toEqual([]);
    expect(wrapper.findAll('a')).toHaveLength(0);
  });

  it('shows at most 50 components at a time', async () => {
    await openList();
    expect(rows()).toHaveLength(50);
    expect(wrapper.text()).toContain('1–50 of 120');
    expect(page.button('Previous').attributes('disabled')).toBeDefined();
    await page.button('Next').trigger('click');
    await page.button('Next').trigger('click');
    expect(rows()).toHaveLength(20);
    expect(wrapper.text()).toContain('101–120 of 120');
    expect(page.button('Next').attributes('disabled')).toBeDefined();
    await search('crate-00');
    expect(rows()).toHaveLength(10);
    expect(wrapper.text()).toContain('1–10 of 10');
    expect(page.has('Next')).toBe(false);
  });

  it('renders the text of an open component only, as text', async () => {
    await openList();
    expect(wrapper.text()).not.toContain('example.test');
    const button = row(0).get('button');
    expect(button.attributes('aria-expanded')).toBe('false');
    await button.trigger('click');
    expect(button.attributes('aria-expanded')).toBe('true');
    expect(row(0).text()).toContain(TEXTS[1]);
    expect(wrapper.find('img').exists()).toBe(false);
    await row(1).get('button').trigger('click');
    expect(row(1).text()).toContain('MIT text');
    expect(row(1).text()).toContain('Apache text');
    expect(wrapper.text()).not.toContain('example.test');
    await row(1).get('button').trigger('click');
    expect(wrapper.text()).not.toContain('MIT text');
  });

  it('says when no component has the name', async () => {
    await openList();
    await search('nothing like this');
    expect(rows()).toHaveLength(0);
    expect(wrapper.get('[role="status"]').text()).toBe('No component has this name.');
  });

  it('can be loaded again after a failure', async () => {
    answer(file, 404);
    await openList();
    expect(page.alerts()).toEqual(["The list of components couldn't be loaded."]);
    expect(page.callsTo('report_frontend_error')).toEqual([
      { code: 'internal', where: 'settings' },
    ]);
    answer(file);
    await page.button('Try again').trigger('click');
    await flushPromises();
    expect(page.alerts()).toEqual([]);
    expect(rows()).toHaveLength(50);
  });

  it('says that it is loading', async () => {
    load.mockImplementation(() => new Promise(() => undefined));
    await openList();
    expect(wrapper.get('[role="status"]').text()).toBe('Loading the list…');
  });

  it('takes the keyboard in and back out', async () => {
    await openList();
    expect(document.activeElement).toBe(page.button('Back to About').element);
    await page.button('Back to About').trigger('click');
    await flushPromises();
    expect(document.activeElement).toBe(page.button(COMPONENTS).element);
  });

  it('makes room for the update when the tray asks for About', async () => {
    await openList();
    page.events.emitTo('settings', 'settings:show-tab', { tab: 'about' });
    await flushPromises();
    expect(wrapper.find('[data-test="updates"]').exists()).toBe(true);
  });
});
