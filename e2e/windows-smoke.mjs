import { spawn } from 'node:child_process';
import { resolve, win32 } from 'node:path';
import { pathToFileURL } from 'node:url';

export const selectors = {
  language: 'select.select__control',
  tab: '.nav__item',
  cap: 'button.cap',
  capKeys: 'kbd.cap__keys',
};
export const settingsPath = 'windows/settings/index.html';
export const shelfPath = 'windows/shelf/index.html';

const ELEMENT_KEY = 'element-6066-11e4-a52e-4f735466cecf';
const KEYS = { control: '', alt: '', f9: '' };
const POLL_MS = 100;
const REQUEST_TIMEOUT_MS = 20_000;
const SESSION_TIMEOUT_MS = 150_000;

export class SmokeError extends Error {}

export function webviewFolder(localAppData) {
  if (!localAppData) throw new SmokeError('LOCALAPPDATA is not set');
  return win32.join(localAppData, 'app.glintshot.Glintshot');
}

function sleep(ms) {
  return new Promise((done) => setTimeout(done, ms));
}

async function waitFor(what, timeoutMs, attempt) {
  const deadline = Date.now() + timeoutMs;
  let lastFailure = 'no attempt';
  while (Date.now() < deadline) {
    try {
      const found = await attempt();
      if (found) return found;
      lastFailure = 'not yet';
    } catch (error) {
      if (!(error instanceof SmokeError)) throw error;
      lastFailure = error.message;
    }
    await sleep(POLL_MS);
  }
  throw new SmokeError(`timed out waiting for ${what} (${lastFailure})`);
}

function client(driverUrl, requestTimeoutMs) {
  async function send(method, path, body, limitMs = requestTimeoutMs) {
    const signal = AbortSignal.timeout(limitMs);
    try {
      const response = await fetch(`${driverUrl}${path}`, {
        method,
        headers: { 'content-type': 'application/json' },
        body: body === undefined ? undefined : JSON.stringify(body),
        signal,
      });
      const { value } = await response.json();
      if (!response.ok) {
        const reason = [value?.error ?? response.status, value?.message].filter(Boolean).join(': ');
        throw new SmokeError(`${method} ${path}: ${reason}`);
      }
      return value;
    } catch (error) {
      if (!signal.aborted || error instanceof SmokeError) throw error;
      throw new SmokeError(`${method} ${path}: no answer within ${limitMs} ms`, { cause: error });
    }
  }
  return { send };
}

export async function runSmoke({
  driverUrl,
  application,
  userDataFolder,
  openSettings,
  timeoutMs,
  sessionTimeoutMs = SESSION_TIMEOUT_MS,
  requestTimeoutMs = REQUEST_TIMEOUT_MS,
}) {
  const { send } = client(driverUrl, requestTimeoutMs);
  const startedAt = Date.now();
  const created = await send(
    'POST',
    '/session',
    {
      capabilities: {
        alwaysMatch: {
          pageLoadStrategy: 'none',
          'tauri:options': { application, webviewOptions: { userDataFolder } },
        },
      },
    },
    sessionTimeoutMs,
  );
  const sessionMs = Date.now() - startedAt;
  const base = `/session/${created.sessionId}`;
  const find = async (selector) =>
    (await send('POST', `${base}/element`, { using: 'css selector', value: selector }))[
      ELEMENT_KEY
    ];
  const findAll = async (selector) =>
    (await send('POST', `${base}/elements`, { using: 'css selector', value: selector })).map(
      (element) => element[ELEMENT_KEY],
    );
  const text = (element) => send('GET', `${base}/element/${element}/text`);
  const run = (script, args) => send('POST', `${base}/execute/sync`, { script, args });

  const switchToPage = (what, path) =>
    waitFor(what, timeoutMs, async () => {
      const handles = await send('GET', `${base}/window/handles`);
      for (const handle of handles) {
        await send('POST', `${base}/window`, { handle });
        const url = await send('GET', `${base}/url`);
        if (url.includes(path.replace('index.html', ''))) return true;
      }
      return false;
    });

  try {
    await switchToPage('the shelf window', shelfPath);
    await openSettings();
    await switchToPage('the settings window', settingsPath);

    const select = await waitFor('the settings page to be ready', timeoutMs, async () => {
      const found = await find(selectors.language);
      const ready = await run(
        "return document.readyState === 'complete' && [...arguments[0].options].some((option) => option.value === 'tr');",
        [{ [ELEMENT_KEY]: found }],
      );
      return ready && found;
    });
    const [general] = await waitFor('the tabs', timeoutMs, async () => {
      const tabs = await findAll(selectors.tab);
      return tabs.length > 0 && tabs;
    });
    const before = await text(general);
    const current = await run('return arguments[0].value;', [{ [ELEMENT_KEY]: select }]);
    const language = current === 'tr' ? 'en' : 'tr';
    await run(
      'arguments[0].value = arguments[1]; arguments[0].dispatchEvent(new Event("change", { bubbles: true })); return null;',
      [{ [ELEMENT_KEY]: select }, language],
    );
    await waitFor(
      `the language to change to ${language}`,
      timeoutMs,
      async () => (await text(general)) !== before,
    );

    const tabs = await findAll(selectors.tab);
    await send('POST', `${base}/element/${tabs[1]}/click`, {});
    const cap = await waitFor('the shortcut cap', timeoutMs, () => find(selectors.cap));
    const keys = await find(selectors.capKeys);
    const previous = await text(keys);
    await send('POST', `${base}/element/${cap}/click`, {});
    await send('POST', `${base}/actions`, {
      actions: [
        {
          type: 'key',
          id: 'keyboard',
          actions: [
            { type: 'keyDown', value: KEYS.control },
            { type: 'keyDown', value: KEYS.alt },
            { type: 'keyDown', value: KEYS.f9 },
            { type: 'keyUp', value: KEYS.f9 },
            { type: 'keyUp', value: KEYS.alt },
            { type: 'keyUp', value: KEYS.control },
          ],
        },
      ],
    });
    const recorded = await waitFor('the recorded shortcut', timeoutMs, async () => {
      const shown = await text(await find(selectors.capKeys));
      return shown !== previous && shown.includes('F9') && shown;
    });
    return { language, recorded, sessionMs };
  } finally {
    await send('DELETE', base).catch((error) => {
      process.stderr.write(`smoke: the session did not end: ${error.message}\n`);
    });
  }
}

function startSecondInstance(application) {
  return new Promise((done, fail) => {
    const child = spawn(application, [], { detached: true, stdio: 'ignore' });
    child.once('error', (error) =>
      fail(new SmokeError(`cannot start ${application}: ${error.message}`)),
    );
    child.once('spawn', () => {
      child.unref();
      done();
    });
  });
}

async function main() {
  const application = resolve(process.env.GLINTSHOT_APP ?? 'target/debug/glintshot-app.exe');
  const result = await runSmoke({
    driverUrl: process.env.TAURI_DRIVER_URL ?? 'http://127.0.0.1:4444',
    application,
    userDataFolder: webviewFolder(process.env.LOCALAPPDATA),
    openSettings: () => startSecondInstance(application),
    timeoutMs: Number(process.env.SMOKE_TIMEOUT_MS ?? 30_000),
  });
  process.stdout.write(
    `smoke ok: language ${result.language}, shortcut ${result.recorded}, session after ${result.sessionMs} ms\n`,
  );
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main().catch((error) => {
    process.stderr.write(`smoke failed: ${error instanceof Error ? error.message : error}\n`);
    process.exit(1);
  });
}
