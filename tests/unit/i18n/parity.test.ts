import { describe, expect, it, vi } from 'vitest';
import en from '../../../src/locales/en.json';
import tr from '../../../src/locales/tr.json';
import { createAppI18n } from '../../../src/i18n';

const errorCodes = [
  'invalid-input',
  'not-found',
  'capture-inactive',
  'permission-denied',
  'capture-failed',
  'too-large',
  'display-changed',
  'clipboard-failed',
  'clipboard-busy',
  'save-failed',
  'save-folder-invalid',
  'settings-invalid',
  'autostart-failed',
  'dialog-cancelled',
  'unsupported',
  'image-invalid',
  'save-target-invalid',
  'limit-reached',
  'drag-failed',
  'shortcut-needs-modifier',
  'shortcut-duplicate',
  'shortcut-reserved',
  'shortcut-in-use',
  'tool-key-invalid',
  'tool-key-duplicate',
  'updater-busy',
  'updater-unconfigured',
  'history-failed',
  'internal',
];

const rustKeys = [
  'tray.header',
  'tray.updateReady',
  'tray.captureArea',
  'tray.captureFull',
  'tray.recaptureLast',
  'tray.captureText',
  'tray.clipboardHistory',
  'tray.pasteNextQueued',
  'tray.recentCaptures',
  'tray.recentItem',
  'tray.showAll',
  'tray.settings',
  'tray.quit',
  'tray.warn.shortcuts',
  'tray.warn.permission',
  'time.justNow',
  'time.minutesAgo',
  'time.hoursAgo',
  'time.daysAgo',
  'window.settings',
  'window.onboarding',
  'menu.edit',
  'dialog.startupFailed.title',
  'dialog.startupFailed.body',
  ...['title', 'body', 'save', 'discard', 'cancel'].map((k) => `dialog.unsaved.${k}`),
  ...['title', 'body', 'confirm', 'cancel'].map((k) => `dialog.quit.${k}`),
  ...['copy', 'save', 'edit', 'close', 'image'].map((k) => `pin.${k}`),
];

const settingsGeneral = [
  'afterCapture',
  'copyToClipboard',
  'showQuickCard',
  'shutterEffect',
  'shutterReduced',
  'playSound',
  'saving',
  'location',
  'format',
  'pattern',
  'patternHelp',
  'patternInvalid',
  'language',
  'appLanguage',
  'languageSystem',
  'languageHelp',
  'system',
  'launchAtLogin',
  'launchError',
  'screenRecording',
  'granted',
  'notGranted',
  'notRequired',
  'openSystemSettings',
  'folderInvalid',
].map((k) => `settings.general.${k}`);

const inventory = [
  ...rustKeys,
  'overlay.toolbar',
  'overlay.cancel',
  'overlay.colorStroke',
  'overlay.readingText',
  'overlay.readingCancel',
  'overlay.status.window',
  'overlay.status.size',
  ...[
    'select',
    'rect',
    'ellipse',
    'line',
    'arrow',
    'pen',
    'highlighter',
    'mosaic',
    'text',
    'step',
    'image',
    'crop',
  ].map((t) => `tool.${t}`),
  ...['undo', 'redo', 'save', 'copy', 'ocrCopy', 'done', 'pin', 'delete'].map((a) => `action.${a}`),
  ...['saveAs', 'apply', 'cancel', 'close'].map((a) => `action.${a}`),
  ...[
    'toolbar',
    'canvas',
    'sizeZoom',
    'zoomIn',
    'zoomOut',
    'zoomFit',
    'saved',
    'copied',
    'dropImage',
  ].map((k) => `editor.${k}`),
  'crop.tooSmall',
  'capture.sizeLabel',
  'capture.loupeCoords',
  'popover.colors',
  'popover.stroke',
  'popover.customHex',
  'popover.hexInvalid',
  ...['label', 'straight', 'curved', 'double'].map((k) => `arrowStyle.${k}`),
  ...['gold', 'red', 'blue', 'green', 'black'].map((c) => `color.${c}`),
  ...[
    'selectArea',
    'selectWindow',
    'keepRatio',
    'keyboard',
    'cancel',
    'done',
    'undo',
    'copyClose',
    'copyText',
  ].map((h) => `hint.${h}`),
  ...['drag', 'click', 'shift', 'arrows', 'esc', 'enter', 'mod.macos', 'mod.windows'].map(
    (k) => `key.${k}`,
  ),
  ...['copied', 'saved', 'dimensions', 'edit'].map((q) => `quickCard.${q}`),
  'common.close',
  'common.change',
  'common.retry',
  ...[
    'captureFailed',
    'displayChanged',
    'tooLarge',
    'clipboardFailed',
    'saveFailed',
    'saveFolderFallback',
    'settingsReset',
    'imageInvalid',
    'tooManyEditors',
    'tooManyPins',
    'textCopied',
    'noTextFound',
    'ocrTooLarge',
    'ocrTimeout',
    'ocrNoEngine',
    'ocrBusy',
    'ocrFailed',
    'copiedPressPaste',
    'pasteTruncated',
    'historyLowDisk',
    'historyImagesFull',
    'historyReset',
    'historyNewer',
    'action.chooseFolder',
    'action.openAccessibility',
    'dismiss',
  ].map((t) => `toast.${t}`),
  'settings.title',
  'settings.nav',
  'settings.nav.about',
  'settings.general',
  ...settingsGeneral,
  'settings.shortcuts',
  'settings.editor',
  'settings.clipboard',
  ...[
    'appearance',
    'history',
    'privacy',
    'position',
    'position.bottom',
    'position.top',
    'position.left',
    'position.right',
    'size',
    'sizeHelp',
    'save',
    'saveOffHelp',
    'readDenied',
    'keep',
    'days',
    'forever',
    'types',
    'type.text',
    'type.image',
    'type.link',
    'type.file',
    'type.color',
    'typesHelp',
    'typesNone',
    'ocrImages',
    'ocrImagesHelp',
    'copySound',
    'mask',
    'skipManagers',
    'skipManagersHelp',
    'excluded',
    'excludedEmpty',
    'excludedFull',
    'remove',
    'add',
    'addTitle',
    'addBody',
    'added',
    'chooseOther',
    'appsEmpty',
    'appsError',
    'notAnApp',
    'local',
    'clear',
    'clearTitle',
    'clearBody',
    'clearOldCopy',
    'keepPinned',
    'clearConfirm',
    'clearing',
    'cleared',
    'clearError',
    'shortenTitle',
    'shortenBody',
    'shortenConfirm',
  ].map((c) => `settings.clipboard.${c}`),
  ...[
    'style',
    'color',
    'stroke',
    'fontSize',
    'points',
    'arrow',
    'arrow.straight',
    'arrow.curved',
    'arrow.double',
    'redaction',
    'mosaic',
    'mosaic.pixelate',
    'mosaic.blur',
    'mosaic.solid',
    'intensity',
    'behavior',
    'rememberTool',
    'closeAfterSave',
    'retina2x',
    'mosaic.explain',
  ].map((e) => `settings.editor.${e}`),
  ...[
    'global',
    'globalHelp',
    'tools',
    'captureText',
    'openRecent',
    'pasteNextQueued',
    'change',
    'assign',
    'cancelRecording',
    'recording',
    'notActive',
    'warning.reserved',
    'useAnyway',
    'error.needsModifier',
    'error.duplicate',
    'error.inUse',
    'error.toolKey',
    'error.toolDuplicate',
    'reset',
    'resetDone',
    'undo',
  ].map((s) => `shortcuts.${s}`),
  ...[
    'logo',
    'version',
    'tagline',
    'updates',
    'privacy',
    'privacy.updates',
    'links',
    'links.source',
    'links.issues',
    'links.translate',
    'licence',
    'components',
    'components.back',
    'components.search',
    'components.count',
    'components.none',
    'components.loading',
    'components.failed',
    'components.previous',
    'components.next',
  ].map((a) => `about.${a}`),
  ...[
    'unconfigured.title',
    'idle.title',
    'checking.title',
    'available.title',
    'downloading.title',
    'ready.title',
    'ready.onQuit',
    'ready.onlyRestart',
    'manual-only.title',
    'manual-only.text',
    'manual-only.noLink',
    'check-failed.title',
    'signature-invalid.title',
    'install-failed.title',
    'install-failed.text',
    'problem.offline',
    'problem.server',
    'problem.invalid',
    'problem.download',
    'problem.signature',
    'activity.checking',
    'activity.downloading',
    'activity.installing',
    'lastCheck',
    'neverChecked',
    'notes',
    'progress',
    'percent',
    'check',
    'download',
    'restart',
    'openRelease',
    'autoCheck',
    'autoDownload',
  ].map((u) => `updater.${u}`),
  ...[
    'title',
    'search',
    'searchHint',
    'searchHintShort',
    'clearSearch',
    'sections',
    'paused',
    'position',
    'resize',
    'paste',
    'pastePlain',
    'unpin',
    ...['pinned', 'unpinned', 'deleted', 'count', 'section', 'noSection'].map(
      (said) => `announce.${said}`,
    ),
    ...[
      'new',
      'newItem',
      'name',
      'none',
      'choose',
      'current',
      'menu',
      'rename',
      'moveLeft',
      'moveRight',
      'delete',
      'deleteHelp',
      'invalid',
      'taken',
      'limit',
    ].map((k) => `section.${k}`),
    ...['full', 'name', 'add', 'remove', 'pasteNext', 'clear', 'assign', 'place', 'removed'].map(
      (k) => `queue.${k}`,
    ),
    ...['all', 'pinned', 'screenshots', 'links', 'code'].map((tab) => `tab.${tab}`),
    ...['text', 'link', 'image', 'screenshot', 'color', 'file', 'code'].map((k) => `kind.${k}`),
    ...['card', 'iban', 'accessKey', 'token', 'privateKey', 'secret'].map((k) => `sensitive.${k}`),
    'sensitiveHidden',
    'kindHidden',
    'reveal',
    'maskedName',
    'characters',
    'moreFiles',
    'missing',
    'truncated',
    'reduced',
    'pinned',
    'noPlainText',
    ...['position', 'kind', 'app', 'size', 'dimensions', 'format', 'saved', 'edit'].map(
      (fact) => `preview.${fact}`,
    ),
    ...[
      'pictureText',
      'reading',
      'empty',
      'failed',
      'off',
      'hidden',
      'pictureFailed',
      'closed',
      'textCut',
    ].map((note) => `preview.${note}`),
    ...['all', 'off', 'pinned', 'screenshots', 'links', 'code', 'section'].flatMap((section) => [
      `empty.${section}`,
      `empty.${section}Help`,
    ]),
    'empty.screenshotsOff',
    'openSettings',
    'noResults',
    'noResultsAll',
    'noResultsSection',
    ...['load', 'paste', 'pin', 'delete', 'reveal', 'position', 'preview', 'section'].map(
      (failed) => `error.${failed}`,
    ),
  ].map((k) => `shelf.${k}`),
  'format.png',
  'format.jpg',
  'format.webp',
  'language.en',
  'language.tr',
  ...[
    'title',
    'body',
    'step1',
    'step2',
    'step3',
    'openSettings',
    'request',
    'restart',
    'restartNote',
    'statusGranted',
    'statusNotGranted',
  ].map((o) => `onboarding.${o}`),
  ...errorCodes.map((c) => `error.${c}`),
  'error.generic',
];

const sampleParams: Record<string, string> = {
  version: '0.1.0',
  time: '14:21',
  n: '3',
  w: '1120',
  h: '680',
  zoom: '50',
  x: '12',
  y: '34',
  name: 'Glintshot 2026-12-11 14.21.00.png',
  folder: 'Glintshot',
  meta: 'Win',
  license: 'MIT',
  percent: '42',
  from: '1',
  to: '50',
  total: '322',
};

describe('locale catalogs', () => {
  it('tr-keys-equal-en-keys', () => {
    expect(Object.keys(tr).sort()).toEqual(Object.keys(en).sort());
  });

  it('en.json holds exactly the key inventory', () => {
    expect(Object.keys(en).sort()).toEqual([...new Set(inventory)].sort());
  });

  it('every value is a non-empty string', () => {
    for (const catalog of [en, tr]) {
      for (const [key, value] of Object.entries(catalog)) {
        expect(typeof value === 'string' && value.trim().length > 0, key).toBe(true);
      }
    }
  });

  it('only the macOS name of the modifier is written with a Mac key symbol', () => {
    for (const catalog of [en, tr]) {
      const symbols = Object.entries(catalog).filter(([, text]) => /[⌘⌥⇧⌃]/.test(text));
      expect(symbols).toEqual([['key.mod.macos', '⌘']]);
    }
  });

  it('every message renders in both locales without warnings or raw keys', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    const error = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    for (const locale of ['en', 'tr'] as const) {
      const { t } = createAppI18n(locale).global;
      for (const key of Object.keys(en)) {
        const text = t(key, sampleParams);
        expect(text.length, `${locale}:${key}`).toBeGreaterThan(0);
        expect(text, `${locale}:${key}`).not.toBe(key);
        if (key !== 'settings.general.patternHelp') {
          expect(text, `${locale}:${key}`).not.toMatch(/\{\w+\}/);
        }
      }
    }
    expect(warn).not.toHaveBeenCalled();
    expect(error).not.toHaveBeenCalled();
    warn.mockRestore();
    error.mockRestore();
  });

  it('uses the mandated English tray copy', () => {
    const { t } = createAppI18n('en').global;
    expect(t('tray.header', { version: '0.1.0' })).toBe('Glintshot 0.1.0');
    expect(t('tray.recentItem', { time: '14:21' })).toBe('Screenshot · 14:21');
    expect(
      [
        'tray.captureArea',
        'tray.captureFull',
        'tray.recaptureLast',
        'tray.captureText',
        'tray.clipboardHistory',
        'tray.recentCaptures',
        'tray.showAll',
        'tray.settings',
        'tray.quit',
        'tray.warn.shortcuts',
      ].map((k) => t(k)),
    ).toEqual([
      'Capture area',
      'Capture full screen',
      'Recapture last area',
      'Capture text',
      'Clipboard history',
      'Recent captures',
      'Show all',
      'Settings…',
      'Quit Glintshot',
      "Some shortcuts couldn't be registered",
    ]);
    expect(t('tray.warn.permission')).toContain('Screen Recording');
  });

  it('composes the FR-M1-26 hint pill copy verbatim', () => {
    const { t } = createAppI18n('en').global;
    const segment = (key: string, hint: string): string => `${t(key)}: ${t(hint)}`;
    expect(
      [
        segment('key.drag', 'hint.selectArea'),
        segment('key.shift', 'hint.keepRatio'),
        segment('key.esc', 'hint.cancel'),
      ].join(' · '),
    ).toBe('Drag: select area · Shift: keep ratio · Esc: cancel');
    expect(
      [
        segment('key.enter', 'hint.done'),
        `${t('key.mod.macos')}Z: ${t('hint.undo')}`,
        `${t('key.mod.macos')}C: ${t('hint.copyClose')}`,
        segment('key.esc', 'hint.cancel'),
      ].join(' · '),
    ).toBe('Enter: done · ⌘Z: undo · ⌘C: copy & close · Esc: cancel');
    expect(t('key.mod.windows')).toBe('Ctrl');
  });

  it('pluralises the relative time keys and keeps literal pattern tokens', () => {
    const { t } = createAppI18n('en').global;
    expect(t('time.hoursAgo', 1)).toBe('1 hour ago');
    expect(t('time.hoursAgo', 5)).toBe('5 hours ago');
    expect(t('settings.general.patternHelp')).toContain('{date}');
    expect(t('settings.general.languageSystem', { name: 'Türkçe' })).toBe(
      'System language (Türkçe)',
    );
    expect(createAppI18n('tr').global.t('language.tr')).toBe('Türkçe');
  });
});
