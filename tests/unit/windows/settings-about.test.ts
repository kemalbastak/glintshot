import { flushPromises, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { AppInfoView, UpdaterStateName, UpdaterView } from '../../../src/ipc/types';
import { missingAccessibleNames } from '../../setup/a11y';
import { settingsView } from '../../setup/settings';
import { settingsWindow } from '../../setup/settings-window';
import { appInfo, updaterView } from '../../setup/updater';

const CHECK = 'Check for updates';
const RESTART = 'Restart to update';
const ON_QUIT = 'It will also be installed when you quit.';
const ONLY_RESTART = 'It is installed only when you press Restart to update.';
const BAD_SIGNATURE =
  'An update was found but did not pass the security check, so it was not installed.';
const COLLECTS_NOTHING = "Glintshot doesn't require an account and collects no data.";
const ONLY_GITHUB =
  'Glintshot only contacts GitHub to check for updates. You can turn this off here.';

let page: ReturnType<typeof settingsWindow>;
let wrapper: VueWrapper;

async function openAbout(
  updater: UpdaterView = updaterView(),
  info: AppInfoView = appInfo(),
): Promise<void> {
  page.responses.app_info = () => info;
  page.responses.updater_state = () => updater;
  wrapper = await page.open('#about');
}

async function change(view: UpdaterView): Promise<void> {
  page.events.emitTo('settings', 'updater:changed', view);
  await flushPromises();
}

const updates = () => wrapper.get('[data-test="updates"]');
const announced = () => {
  const region = updates().get('[role="status"]');
  expect(region.attributes('aria-live')).toBe('polite');
  return region.findAll('p').map((line) => line.text());
};
const buttons = () =>
  updates()
    .findAll('button')
    .map((b) => [b.text(), b.attributes('disabled') === undefined]);

function toggle(label: string) {
  const found = wrapper.findAll('label').find((l) => l.text() === label);
  if (!found) throw new Error(`no toggle labelled ${label}`);
  return found.get<HTMLInputElement>('input');
}

const refuse = (code: string) => () => {
  throw { code, messageKey: `error.${code}`, params: {} };
};

beforeEach(() => {
  page = settingsWindow();
});
afterEach(() => page.close());

describe('update state', () => {
  const states: Record<UpdaterStateName, [Partial<UpdaterView>, string[], string[]]> = {
    unconfigured: [{}, ['Updates are not available in this build.'], []],
    idle: [{}, ["You're up to date", 'Not checked yet'], [CHECK]],
    checking: [{}, ['Checking for updates…'], []],
    available: [{ version: '9.9.9' }, ['Version 9.9.9 is available'], ['Download', CHECK]],
    downloading: [{ version: '9.9.9', percent: 42 }, ['Downloading version 9.9.9…'], []],
    ready: [
      { version: '9.9.9' },
      ['Version 9.9.9 is ready to install', ONLY_RESTART],
      [RESTART, CHECK],
    ],
    'manual-only': [
      { version: '9.9.9' },
      ['Version 9.9.9 is available', "Glintshot can't update itself here."],
      [CHECK],
    ],
    'check-failed': [
      { problem: 'offline' },
      [
        "Couldn't get updates",
        "GitHub can't be reached. Check your internet connection and try again.",
      ],
      [CHECK],
    ],
    'signature-invalid': [
      { problem: 'signature', problemVersion: '9.9.9' },
      ['Update not installed', BAD_SIGNATURE],
      [CHECK],
    ],
    'install-failed': [
      { version: '9.9.9' },
      [
        "Version 9.9.9 couldn't be installed",
        'The version you have still works. Check for updates to try again.',
      ],
      [CHECK],
    ],
  };

  it.each(Object.entries(states))('%s', async (state, [over, lines, names]) => {
    await openAbout(updaterView({ state: state as UpdaterStateName, ...over }));
    expect(announced()).toEqual(lines);
    expect(buttons()).toEqual(names.map((name) => [name, true]));
    expect(missingAccessibleNames(wrapper.element as Element)).toEqual([]);
  });

  it.each<[Partial<UpdaterView>, string, Array<[string, boolean]>]>([
    [{ activity: 'checking' }, 'Checking for a newer version…', [[RESTART, true]]],
    [{ activity: 'downloading' }, 'Downloading a newer version…', [[RESTART, true]]],
    [{ activity: 'installing' }, 'Installing the update…', [[RESTART, false]]],
    [
      { problem: 'server' },
      'GitHub gave no usable answer. Please try again later.',
      [
        [RESTART, true],
        [CHECK, true],
      ],
    ],
    [
      { problem: 'signature', problemVersion: '9.9.10' },
      BAD_SIGNATURE,
      [
        [RESTART, true],
        [CHECK, true],
      ],
    ],
  ])('a waiting update with %j', async (over, line, expected) => {
    await openAbout(updaterView({ state: 'ready', version: '9.9.9', ...over }));
    expect(announced()[0]).toBe('Version 9.9.9 is ready to install');
    expect(announced()).toContain(line);
    expect(buttons()).toEqual(expected);
  });

  it.each([
    [true, ON_QUIT],
    [false, ONLY_RESTART],
  ])('says whether quitting installs the update: %s', async (installsOnQuit, sentence) => {
    await openAbout(updaterView({ state: 'ready', version: '9.9.9', installsOnQuit }));
    expect(announced()[1]).toBe(sentence);
  });

  it.each([
    [
      'invalid',
      "The information about the latest version couldn't be read. Please try again later.",
    ],
    ['download', "The update couldn't be downloaded. Please try again later."],
  ] as const)('gives the reason of a failure: %s', async (problem, text) => {
    await openAbout(updaterView({ state: 'check-failed', problem }));
    expect(announced()[1]).toBe(text);
  });

  it.each([
    [0, '0'],
    [42, '42'],
    [null, undefined],
  ])('shows the progress of a download outside the announced text: %s', async (percent, now) => {
    await openAbout(updaterView({ state: 'downloading', version: '9.9.9', percent }));
    const bar = updates().get('[role="progressbar"]');
    expect(bar.attributes('aria-valuenow')).toBe(now);
    expect(bar.attributes('aria-label')).toBe('Download progress');
    expect(updates().get('[role="status"]').find('[role="progressbar"]').exists()).toBe(false);
    expect(updates().get('[role="status"]').text()).not.toContain('%');
  });

  it('shows the time of the last check and the notes as plain text', async () => {
    const lastCheck = Date.UTC(2026, 11, 13, 12);
    const time = new Intl.DateTimeFormat('en', { dateStyle: 'medium', timeStyle: 'short' });
    await openAbout(updaterView({ lastCheck }));
    expect(announced()[1]).toBe(`Last check: ${time.format(lastCheck)}`);
    const notes = '<img src="x"> Faster';
    await change(updaterView({ state: 'available', version: '9.9.9', notes }));
    expect(updates().text()).toContain(notes);
    expect(updates().find('img').exists()).toBe(false);
  });
});

describe('update commands', () => {
  it.each([
    ['idle', CHECK, 'updater_check'],
    ['available', 'Download', 'updater_download'],
    ['ready', RESTART, 'updater_install'],
  ] as const)('%s: %s', async (state, name, command) => {
    await openAbout(updaterView({ state, version: '9.9.9' }));
    page.responses[command] = refuse('updater-busy');
    await page.button(name).trigger('click');
    await flushPromises();
    expect(page.alerts()).toEqual([
      "Glintshot can't do this while a capture or an update is running.",
    ]);
    expect(page.callsTo('report_frontend_error')).toEqual([]);
    page.responses[command] = () =>
      command === 'updater_install' ? null : updaterView({ state: 'checking' });
    await page.button(name).trigger('click');
    await flushPromises();
    expect(page.callsTo(command)).toEqual([{}, {}]);
    expect(page.alerts()).toEqual([]);
  });

  it('keeps an event that overtakes the answer of the command', async () => {
    await openAbout();
    let answer: (view: UpdaterView) => void = () => undefined;
    page.responses.updater_check = () => new Promise((resolve) => (answer = resolve));
    await page.button(CHECK).trigger('click');
    await page.button(CHECK).trigger('click');
    await change(updaterView({ state: 'ready', version: '9.9.9' }));
    answer(updaterView({ state: 'checking' }));
    await flushPromises();
    expect(page.callsTo('updater_check')).toHaveLength(1);
    expect(announced()[0]).toBe('Version 9.9.9 is ready to install');
  });

  it('offers to ask again when the state cannot be read', async () => {
    page.responses.app_info = () => appInfo();
    page.responses.updater_state = refuse('internal');
    wrapper = await page.open('#about');
    expect(page.alerts()).toEqual(['Something went wrong.']);
    page.responses.updater_state = () => updaterView();
    await page.button('Try again').trigger('click');
    await flushPromises();
    expect(announced()[0]).toBe("You're up to date");
    expect(page.alerts()).toEqual([]);
  });

  it('keeps the keyboard in place when the pressed button goes away', async () => {
    await openAbout();
    page.responses.updater_check = () => updaterView({ state: 'checking' });
    const button = page.button(CHECK);
    (button.element as HTMLElement).focus();
    await button.trigger('click');
    await flushPromises();
    expect(document.activeElement).toBe(updates().get('[role="status"]').element);
  });
});

describe('update switches', () => {
  it.each([
    ['Check for updates automatically', 'setAutoCheck', 'autoCheck'],
    ['Download updates automatically', 'setAutoDownload', 'autoDownload'],
  ] as const)('%s', async (label, op, key) => {
    await openAbout();
    page.responses.settings_update = () => settingsView({ updates: { [key]: false } });
    expect(toggle(label).element.checked).toBe(true);
    await toggle(label).setValue(false);
    await flushPromises();
    expect(page.patches()).toEqual([{ op, value: false }]);
    expect(toggle(label).element.checked).toBe(false);
    page.events.broadcast('settings:changed', settingsView());
    await flushPromises();
    expect(toggle(label).element.checked).toBe(true);
  });

  it('come with the sentence about GitHub and only in a build that can update', async () => {
    await openAbout();
    const privacy = () => wrapper.get('[data-test="privacy"]').text();
    expect(privacy()).toContain(COLLECTS_NOTHING);
    expect(privacy()).toContain(ONLY_GITHUB);
    await change(updaterView({ state: 'unconfigured' }));
    expect(privacy()).toContain(COLLECTS_NOTHING);
    expect(privacy()).not.toContain('GitHub');
    expect(wrapper.findAll('input')).toHaveLength(0);
  });
});

describe('project links', () => {
  const linked = appInfo({ links: true });

  it('are absent without a repository', async () => {
    await openAbout(updaterView({ state: 'manual-only', version: '9.9.9' }));
    for (const name of ['Source code', 'Report a bug', 'Help translate', 'Open release page']) {
      expect(page.has(name), name).toBe(false);
    }
    expect(wrapper.findAll('a')).toHaveLength(0);
  });

  it('send an id and never an address', async () => {
    await openAbout(updaterView({ state: 'manual-only', version: '9.9.9' }), linked);
    expect(announced()[1]).toBe(
      "Glintshot can't update itself here. Download version 9.9.9 from the release page.",
    );
    for (const name of ['Source code', 'Report a bug', 'Help translate', 'Open release page']) {
      await page.button(name).trigger('click');
    }
    expect(page.callsTo('open_link')).toEqual([
      { id: 'source' },
      { id: 'issues' },
      { id: 'translate' },
      { id: 'release' },
    ]);
  });

  it('say when the browser did not open', async () => {
    await openAbout(updaterView(), linked);
    page.responses.open_link = refuse('unsupported');
    await page.button('Source code').trigger('click');
    await flushPromises();
    expect(page.alerts()).toEqual(["This isn't supported on this system."]);
    page.responses.open_link = () => null;
    await page.button('Source code').trigger('click');
    await flushPromises();
    expect(page.alerts()).toEqual([]);
  });
});

describe('app information', () => {
  it('shows the version of the app and no licence while none is chosen', async () => {
    await openAbout(updaterView(), appInfo({ version: '7.8.9' }));
    expect(wrapper.text()).toContain('Version 7.8.9');
    expect(wrapper.text()).toContain('Open-source screenshot and clipboard history tool.');
    expect(wrapper.text()).not.toContain('Distributed under');
  });

  it('names the licence once there is one', async () => {
    await openAbout(updaterView(), appInfo({ license: 'MIT' }));
    expect(wrapper.text()).toContain('Distributed under the MIT license');
  });

  it('explains when the information cannot be read', async () => {
    page.responses.app_info = refuse('internal');
    page.responses.updater_state = () => updaterView();
    wrapper = await page.open('#about');
    expect(page.alerts()).toEqual(['Something went wrong.']);
  });
});
