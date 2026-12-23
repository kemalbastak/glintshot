import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { createServer, type IncomingMessage, type Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { afterEach, describe, expect, it } from 'vitest';

const repoRoot = resolve(import.meta.dirname, '..', '..');
const scriptPath = resolve(repoRoot, 'e2e', 'windows-smoke.mjs');
const read = (file: string): string => readFileSync(resolve(repoRoot, file), 'utf8');

interface Smoke {
  selectors: Record<'language' | 'tab' | 'cap' | 'capKeys', string>;
  settingsPath: string;
  shelfPath: string;
  webviewFolder: (localAppData: string | undefined) => string;
  runSmoke: (options: {
    driverUrl: string;
    application: string;
    userDataFolder: string;
    openSettings: () => Promise<void>;
    timeoutMs: number;
    sessionTimeoutMs?: number;
    requestTimeoutMs?: number;
  }) => Promise<{ language: string; recorded: string; sessionMs: number }>;
}

const smoke = (await import(pathToFileURL(scriptPath).href)) as Smoke;

describe('the smoke script', () => {
  it('is valid JavaScript', () => {
    const result = spawnSync(process.execPath, ['--check', scriptPath], { encoding: 'utf8' });
    expect(result.stderr).toBe('');
    expect(result.status).toBe(0);
  });

  it('needs no npm package', () => {
    const imports = [...read('e2e/windows-smoke.mjs').matchAll(/from '([^']+)'/g)].map(
      (match) => match[1] as string,
    );
    for (const name of imports) expect(name.startsWith('node:'), name).toBe(true);
  });

  it('ends with exit code 1 and a message when the driver is not there', () => {
    const result = spawnSync(process.execPath, [scriptPath], {
      encoding: 'utf8',
      env: {
        ...process.env,
        LOCALAPPDATA: 'local',
        TAURI_DRIVER_URL: 'http://127.0.0.1:1',
        SMOKE_TIMEOUT_MS: '500',
      },
      timeout: 20_000,
    });
    expect(result.status).toBe(1);
    expect(result.stderr).toContain('smoke failed');
  });

  it('names the folder in which the app keeps the data of WebView2', () => {
    const { identifier } = JSON.parse(read('src-tauri/tauri.conf.json')) as { identifier: string };
    const local = String.raw`C:\Users\a\AppData\Local`;
    expect(smoke.webviewFolder(local)).toBe(`${local}\\${identifier}`);
    expect(() => smoke.webviewFolder(undefined)).toThrow('LOCALAPPDATA');
  });

  it('bounds every request to the driver', () => {
    const text = read('e2e/windows-smoke.mjs');
    expect(text).toMatch(/const signal = AbortSignal\.timeout\(\w+\);/);
    expect(text.match(/\bfetch\(/g)).toHaveLength(1);
    expect(text).toMatch(/fetch\([^;]*\bsignal,\s*\}\)/);
  });

  it('has no comment and no empty catch', () => {
    const text = read('e2e/windows-smoke.mjs');
    expect(text).not.toMatch(/^\s*\/\/|\/\*/m);
    expect(text).not.toMatch(/catch\s*(?:\(\s*\w*\s*\))?\s*\{\s*\}/);
  });
});

describe('the selectors of the script', () => {
  const settings = read('src/windows/settings/components/SettingsNav.vue');
  const select = read('src/components/Select.vue');
  const keyCap = read('src/windows/settings/components/KeyCap.vue');
  const language = read('src/windows/settings/components/LanguageSelect.vue');
  const general = read('src/windows/settings/components/GeneralTab.vue');
  const shortcuts = read('src/windows/settings/components/ShortcutsTab.vue');
  const windowManager = read('src-tauri/src/window_manager.rs');

  it('find the language select of the General tab', () => {
    expect(smoke.selectors.language).toBe('select.select__control:has(option[value="tr"])');
    expect(select).toContain('<select v-model="value" class="select__control"');
    expect(select).toContain(':value="option.value"');
    expect(language).toContain('<Select v-model="selected"');
    expect(language).toContain("{ value: 'tr' as const");
    expect(general.indexOf('<Select')).toBeLessThan(general.indexOf('<LanguageSelect'));
  });

  it('find the tabs of the navigation', () => {
    expect(smoke.selectors.tab).toBe('.nav__item');
    expect(settings).toContain('class="nav__item"');
    expect(settings).toMatch(
      /\[\s*'general',\s*'shortcuts',\s*'editor',\s*'clipboard',\s*'about',?\s*\]/,
    );
  });

  it('find the shortcut caps and their key text on the Shortcuts tab', () => {
    expect(smoke.selectors.cap).toBe('button.cap');
    expect(smoke.selectors.capKeys).toBe('kbd.cap__keys');
    expect(keyCap).toContain('class="cap"');
    expect(keyCap).toContain('<button');
    expect(keyCap).toContain('class="cap__keys"');
    expect(keyCap).toContain('<kbd');
    expect(shortcuts).toContain('<ShortcutRow');
  });

  it('look for the settings page that the window manager opens', () => {
    expect(windowManager).toContain(`url: "${smoke.settingsPath}"`);
  });

  it('wait for the shelf page that the app loads at startup', () => {
    expect(read('src-tauri/src/shelf_window.rs')).toContain(
      `SHELF_URL: &str = "${smoke.shelfPath}"`,
    );
  });
});

interface Fake {
  url: string;
  sessionRequest: () => unknown;
  calls: string[];
  spawn: () => Promise<void>;
}

interface FakeOptions {
  settingsAppears: boolean;
  languageChanges: boolean;
  sessionDelayMs?: number;
  sessionError?: string;
  endHangs?: boolean;
  readyAfterChecks?: number;
  shelfAfterChecks?: number;
}

let open: Server | undefined;

afterEach(() => {
  open?.close();
  open = undefined;
});

async function body(request: IncomingMessage): Promise<Record<string, unknown>> {
  const chunks: Buffer[] = [];
  for await (const chunk of request) chunks.push(chunk as Buffer);
  const text = Buffer.concat(chunks).toString('utf8');
  return text === '' ? {} : (JSON.parse(text) as Record<string, unknown>);
}

async function fakeDriver(options: FakeOptions): Promise<Fake> {
  const calls: string[] = [];
  let sessionRequest: unknown;
  const state = {
    current: 'main',
    language: 'system',
    keys: 'Ctrl+Shift+D',
    tab: 'general',
    spawned: false,
    spawnedEarly: false,
    readyChecks: 0,
    handleChecks: 0,
  };
  const shelfLoaded = (): boolean => state.handleChecks > (options.shelfAfterChecks ?? 0);
  const server = createServer((request, response) => {
    void (async () => {
      const cors = {
        'access-control-allow-origin': '*',
        'access-control-allow-headers': 'content-type',
        'access-control-allow-methods': 'GET, POST, DELETE',
      };
      if (request.method === 'OPTIONS') {
        response.writeHead(204, cors);
        response.end();
        return;
      }
      const path = (request.url ?? '').replace('/session/s1', '') || '/session';
      const payload = await body(request);
      calls.push(`${request.method} ${path}`);
      const reply = (value: unknown, status = 200): void => {
        response.writeHead(status, { ...cors, 'content-type': 'application/json' });
        response.end(JSON.stringify({ value }));
      };
      const missing = (): void =>
        reply({ error: 'no such element', message: 'none', stacktrace: '' }, 404);
      const route = `${request.method} ${path}`;
      if (route === 'POST /session') {
        sessionRequest = payload;
        await new Promise((done) => setTimeout(done, options.sessionDelayMs ?? 0));
        if (options.sessionError !== undefined) {
          const error = { error: 'session not created', message: options.sessionError };
          return reply({ ...error, stacktrace: '' }, 500);
        }
        return reply({ sessionId: 's1', capabilities: {} });
      }
      if (route === 'DELETE /session') {
        if (options.endHangs) return;
        return reply(null);
      }
      if (route === 'GET /window/handles') {
        state.handleChecks += 1;
        const settings = options.settingsAppears && state.spawned && !state.spawnedEarly;
        return reply(settings ? ['main', 'shelf', 'settings'] : ['main', 'shelf']);
      }
      if (route === 'POST /window') {
        state.current = String(payload.handle);
        return reply(null);
      }
      if (route === 'GET /url') {
        const pages: Record<string, string> = {
          main: 'http://tauri.localhost/windows/quick-card/index.html',
          shelf: shelfLoaded() ? 'http://tauri.localhost/windows/shelf/index.html' : 'about:blank',
          settings: 'http://tauri.localhost/windows/settings/index.html',
        };
        return reply(pages[state.current] ?? 'about:blank');
      }
      if (route === 'POST /element' || route === 'POST /elements') {
        if (state.current !== 'settings') return missing();
        const using = String(payload.value);
        const found = [
          ['select.select__control', 'format'],
          ['select.select__control:has(option[value="tr"])', 'language'],
          ['.nav__item', 'tab-0', 'tab-1', 'tab-2'],
          ['button.cap', 'cap-0'],
          ['kbd.cap__keys', 'keys-0'],
        ].find((entry) => entry[0] === using);
        if (!found || (using === 'button.cap' && state.tab !== 'shortcuts')) return missing();
        const ids = found.slice(1).map((id) => ({ 'element-6066-11e4-a52e-4f735466cecf': id }));
        return reply(route === 'POST /elements' ? ids : ids[0]);
      }
      if (route === 'POST /execute/sync') {
        const script = String(payload.script);
        const ready = state.readyChecks >= (options.readyAfterChecks ?? 0);
        if (script.includes('readyState')) {
          state.readyChecks += 1;
          return reply(ready);
        }
        if (script.includes('dispatchEvent')) {
          const [target, value] = payload.args as [Record<string, string>, string];
          const onLanguage = target['element-6066-11e4-a52e-4f735466cecf'] === 'language';
          if (!ready || !onLanguage) state.language = '';
          else if (options.languageChanges) state.language = value;
          return reply(null);
        }
        return reply(state.language);
      }
      const click = /^POST \/element\/(tab-\d|cap-0)\/click$/.exec(route);
      if (click) {
        if (click[1] === 'tab-1') state.tab = 'shortcuts';
        return reply(null);
      }
      if (route === 'POST /actions') {
        state.keys = 'Ctrl+Alt+F9';
        return reply(null);
      }
      const text = /^GET \/element\/([\w-]+)\/text$/.exec(route);
      if (text) {
        if (text[1] === 'keys-0') return reply(state.keys);
        const tr = state.language === 'tr';
        return reply(text[1] === 'tab-0' ? (tr ? 'Genel' : 'General') : 'x');
      }
      return reply({ error: 'unknown command', message: route, stacktrace: '' }, 404);
    })();
  });
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done));
  open = server;
  const { port } = server.address() as AddressInfo;
  const spawn = async (): Promise<void> => {
    state.spawned = true;
    state.spawnedEarly = !shelfLoaded();
  };
  return {
    url: `http://127.0.0.1:${port}`,
    sessionRequest: () => sessionRequest,
    calls,
    spawn,
  };
}

describe('runSmoke against a fake WebDriver', () => {
  it('opens Settings, changes the language and records a shortcut', async () => {
    const fake = await fakeDriver({ settingsAppears: true, languageChanges: true });
    const result = await smoke.runSmoke({
      driverUrl: fake.url,
      application: 'glintshot-app.exe',
      userDataFolder: 'data',
      openSettings: fake.spawn,
      timeoutMs: 2_000,
    });
    expect(result).toEqual({
      language: 'tr',
      recorded: 'Ctrl+Alt+F9',
      sessionMs: expect.any(Number) as number,
    });
    expect(fake.calls[0]).toBe('POST /session');
    expect(fake.calls.at(-1)).toBe('DELETE /session');
    expect(fake.calls).toContain('POST /actions');
  });

  it('tells the driver where the debugging port is and not to wait for pages of hidden windows', async () => {
    const fake = await fakeDriver({ settingsAppears: true, languageChanges: true });
    await smoke.runSmoke({
      driverUrl: fake.url,
      application: 'glintshot-app.exe',
      userDataFolder: 'data',
      openSettings: fake.spawn,
      timeoutMs: 2_000,
    });
    expect(fake.sessionRequest()).toEqual({
      capabilities: {
        alwaysMatch: {
          pageLoadStrategy: 'none',
          'tauri:options': {
            application: 'glintshot-app.exe',
            webviewOptions: { userDataFolder: 'data' },
          },
        },
      },
    });
  });

  const session = async (fake: FakeOptions, sessionTimeoutMs?: number) => {
    const { url, spawn } = await fakeDriver(fake);
    return smoke.runSmoke({
      driverUrl: url,
      application: 'glintshot-app.exe',
      userDataFolder: 'data',
      openSettings: spawn,
      timeoutMs: 2_000,
      requestTimeoutMs: 250,
      ...(sessionTimeoutMs !== undefined && { sessionTimeoutMs }),
    });
  };
  const works = { settingsAppears: true, languageChanges: true };

  it('gives the start of the app more time than every other request', async () => {
    const { sessionMs } = await session({ ...works, sessionDelayMs: 500 });
    expect(sessionMs).toBeGreaterThanOrEqual(490);
  });

  it('names the request that got no answer', async () => {
    await expect(session({ ...works, sessionDelayMs: 1_000 }, 100)).rejects.toThrow(
      'POST /session: no answer within 100 ms',
    );
  });

  it('passes on what the driver says about a failed start', async () => {
    const sessionError = 'DevToolsActivePort file does not exist';
    await expect(session({ ...works, sessionError })).rejects.toThrow(
      `POST /session: session not created: ${sessionError}`,
    );
  });

  it('opens Settings only once the app has loaded its windows', async () => {
    const result = await session({ ...works, shelfAfterChecks: 3 });
    expect(result.recorded).toBe('Ctrl+Alt+F9');
  });

  it('changes the language only once the settings page is ready', async () => {
    const result = await session({ ...works, readyAfterChecks: 3 });
    expect(result.language).toBe('tr');
  });

  it('passes when the checks pass and the driver cannot close the app at the end', async () => {
    const result = await session({ ...works, endHangs: true });
    expect(result.recorded).toBe('Ctrl+Alt+F9');
  });

  it('keeps the error of a failed check when the session does not end either', async () => {
    await expect(session({ ...works, languageChanges: false, endHangs: true })).rejects.toThrow(
      'language',
    );
  });

  it('waits longer for the app than the driver itself does', () => {
    const limit = /SESSION_TIMEOUT_MS = ([\d_]+)/.exec(read('e2e/windows-smoke.mjs'))?.[1] ?? '';
    expect(Number(limit.replaceAll('_', ''))).toBeGreaterThan(60_000);
  });

  it('fails and still ends the session when Settings never opens', async () => {
    const fake = await fakeDriver({ settingsAppears: false, languageChanges: true });
    await expect(
      smoke.runSmoke({
        driverUrl: fake.url,
        application: 'glintshot-app.exe',
        userDataFolder: 'data',
        openSettings: fake.spawn,
        timeoutMs: 300,
      }),
    ).rejects.toThrow('settings window');
    expect(fake.calls.at(-1)).toBe('DELETE /session');
  });

  it('fails when the language does not change', async () => {
    const fake = await fakeDriver({ settingsAppears: true, languageChanges: false });
    await expect(
      smoke.runSmoke({
        driverUrl: fake.url,
        application: 'glintshot-app.exe',
        userDataFolder: 'data',
        openSettings: fake.spawn,
        timeoutMs: 300,
      }),
    ).rejects.toThrow('language');
  });
});
