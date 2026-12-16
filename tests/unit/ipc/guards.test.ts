import { describe, expect, it } from 'vitest';
import {
  commandResultGuards,
  eventGuards,
  isAppInfoView,
  isCommandErrorView,
  isEditorExportMetaView,
  isEditorExportView,
  isEditorView,
  isFinishMetaView,
  isFinishOutcomeView,
  isPermissionView,
  isPinView,
  isPinZoomView,
  isQuickCardView,
  isSettingsJsonV1,
  isSettingsView,
  isShelfSection,
  isToastResultView,
  isToastView,
  isUpdaterView,
} from '../../../src/ipc/guards';
import type { CommandName, EventName } from '../../../src/ipc/types';

const monitor = {
  id: 1,
  logical: { x: -1512, y: 0, width: 1512, height: 982 },
  physicalWidth: 3024,
  physicalHeight: 1964,
  scale: 2,
};
const toolKeys = {
  rect: 'R',
  ellipse: 'E',
  line: 'L',
  arrow: 'A',
  pen: 'P',
  highlighter: 'H',
  mosaic: 'M',
  text: 'T',
  step: 'N',
  select: 'V',
  image: 'I',
  crop: 'C',
};
const captureBegin = {
  captureId: 4,
  monitor,
  frame: { width: 3024, height: 1964, encoding: 'rgba8' },
  tools: {
    tool: null,
    color: '#F2B544',
    stroke: 4,
    fontSizePt: 18,
    mosaicIntensity: 6,
    mosaicMode: 'pixelate',
    arrowStyle: 'curved',
    toolKeys,
    rememberLastTool: true,
    saveRetina2x: true,
  },
  platform: 'macos',
  cursorHere: true,
  intent: 'capture',
  windows: [{ id: 42, x: 0, y: 50, width: 1600, height: 1200 }],
};
const pair = (mac: string | null, win: string | null = null) => ({ mac, win });
const settingsJson = {
  version: 2,
  general: {
    language: 'system',
    launchAtLogin: true,
    afterCapture: {
      copyToClipboard: true,
      showQuickCard: true,
      playSound: false,
      shutterEffect: true,
    },
    save: {
      folder: '/Users/test/Pictures/Glintshot',
      format: 'png',
      filenamePattern: 'Glintshot {date} {time}',
    },
  },
  shortcuts: {
    captureArea: pair('Cmd+Shift+D', 'Ctrl+Shift+D'),
    captureFull: pair('Alt+Shift+3'),
    recaptureLast: pair(null),
    captureText: pair(null),
    clipboardHistory: pair('Cmd+Shift+V', 'Ctrl+Shift+V'),
    openRecent: pair(null),
    pasteNextQueued: pair(null),
    tools: {
      arrow: 'A',
      rect: 'R',
      ellipse: 'E',
      line: 'L',
      pen: 'P',
      text: 'T',
      mosaic: 'M',
      highlight: 'H',
      step: 'N',
      crop: 'C',
      select: 'V',
      image: 'I',
    },
  },
  editor: {
    defaultColor: '#F2B544',
    strokeWidth: 4,
    fontSizePt: 18,
    arrowStyle: 'curved',
    mosaic: { mode: 'pixelate', intensity: 6 },
    rememberLastTool: true,
    closeAfterSave: true,
    saveRetina2x: true,
  },
  clipboard: {
    enabled: true,
    retentionDays: 30,
    shelf: { position: 'bottom', horizontalHeight: 300, verticalWidth: 380 },
    types: { text: true, image: true, link: true, file: true, color: true },
    ocrImages: true,
    copySound: false,
    maskSensitive: true,
    skipPasswordManagers: true,
    excludedApps: [{ id: 'com.example', name: 'Example' }],
  },
  updates: { autoCheck: true, autoDownload: true },
};
const permission = { screenRecording: 'granted', requestedThisSession: false };
const settingsView = {
  settings: settingsJson,
  resolvedLocale: 'tr',
  systemLanguageName: 'Türkçe',
  saveFolderParent: '~/Pictures/',
  saveFolderName: 'Glintshot',
  permission,
  launchError: null,
};
const quickCard = {
  shotId: 3,
  width: 1120,
  height: 680,
  status: { kind: 'saved', fileName: 'a.png' },
};
const toast = {
  id: 9,
  key: 'toast.saveFailed',
  params: { folder: 'Glintshot' },
  action: { id: 'chooseFolder', labelKey: 'toast.action.chooseFolder' },
};

const updaterView = {
  state: 'ready',
  activity: 'downloading',
  installsOnQuit: true,
  version: '0.4.0',
  notes: null,
  percent: 42,
  problem: 'signature',
  problemVersion: '0.5.0',
  lastCheck: 1_765_500_002_000,
};

const historyState = { total: 1_240, pinned: 12, kept: 15, oldCopy: true, readDenied: false };

const shelfItem = {
  id: 21,
  kind: 'text',
  sensitive: 'card',
  masked: true,
  tail: '1111',
  preview: null,
  title: null,
  app: 'Notes',
  usedAt: 1_765_500_002_000,
  pinned: false,
  truncated: false,
  reduced: false,
  width: null,
  height: null,
  chars: null,
  bytes: null,
  fileCount: null,
  plain: true,
  section: 3,
};
const shelfPage = { items: [shelfItem], total: 1_240, next: { usedAt: 1_765_500_002_000, id: 21 } };
const shelfPreview = {
  item: { ...shelfItem, kind: 'image', sensitive: null, masked: false, tail: null, plain: false },
  createdAt: 1_765_400_001_000,
  text: null,
  textCut: false,
  picture: { state: 'done', text: 'lantern' },
};
const shelfSections = [{ id: 3, name: 'Work' }];
const shelfFrame = { position: 'left', size: 380.5, min: 300, max: 720 };
const shelfView = {
  generation: 3,
  ...shelfFrame,
  saving: true,
  savingAny: true,
  savingImages: false,
  maskSensitive: true,
  page: shelfPage,
  sections: shelfSections,
  queue: [21, 8],
  hasQueueShortcut: false,
};

const validEvents: Record<EventName, unknown> = {
  'capture:begin': captureBegin,
  'capture:reading': { captureId: 4 },
  'capture:end': { captureId: 4, reason: 'read-timeout' },
  'overlay:selection-claimed': { captureId: 4, monitorId: 1 },
  'quick-card:show': quickCard,
  'quick-card:hide': { shotId: 3 },
  'toast:show': toast,
  'toast:hide': { id: 9 },
  'settings:changed': settingsView,
  'permission:changed': permission,
  'editor:save-requested': { thenClose: true },
  'editor:saved': { revision: 12, fileName: 'a.png', clean: false, close: true },
  'tools:changed': captureBegin.tools,
  'settings:show-tab': { tab: 'shortcuts' },
  'shortcut:pressed': { id: 'openRecent' },
  'updater:changed': updaterView,
  'history:changed': historyState,
  'history:text': { id: 21 },
  'shelf:show': { generation: 3 },
  'shelf:hide': { generation: 3, animate: true },
  'shelf:moved': shelfFrame,
};

const editorView = {
  editorId: 2,
  shotId: 7,
  width: 1120,
  height: 680,
  scale: 2,
  title: 'Glintshot 2026-12-11 at 09.30.00.png',
  tools: captureBegin.tools,
  platform: 'macos',
};
const editorSaved = { kind: 'saved', fileName: 'a.png', clean: true, close: false };
const editorExportMeta = {
  width: 1120,
  height: 680,
  scale: 2,
  revision: 12,
  action: 'saveAs',
  thenClose: false,
};

const pinView = {
  shotId: 7,
  logicalWidth: 560,
  logicalHeight: 340.5,
  scale: 1.5,
  minScale: 0.1,
  maxScale: 8,
  title: 'Pinned screenshot',
};

const clipboardOverview = {
  total: 3,
  pinned: 1,
  kept: 2,
  oldCopy: false,
  readDenied: false,
  horizontal: { min: 220, max: 540 },
  vertical: { min: 300, max: 720 },
};

const validResults: Record<CommandName, unknown> = {
  overlay_ready: null,
  overlay_painted: null,
  overlay_cancel: null,
  overlay_claim_selection: null,
  overlay_finish: { kind: 'shot', shotId: 3 },
  insert_image_pick: new ArrayBuffer(3),
  remember_tool_state: null,
  quick_card_ready: null,
  quick_card_action: null,
  quick_card_hover: null,
  quick_card_layout: null,
  quick_card_hide: null,
  quick_card_drag: null,
  toast_action: { kind: 'saved', fileName: 'a.png' },
  toast_dismiss: null,
  settings_get: settingsView,
  settings_update: settingsView,
  pick_save_folder: settingsView,
  permission_status: permission,
  request_screen_recording: permission,
  open_screen_recording_settings: null,
  onboarding_close: null,
  onboarding_restart: null,
  app_info: {
    version: '0.1.0',
    platform: 'macos',
    locale: 'en',
    windowLabel: 'settings',
    license: null,
    links: false,
  },
  open_link: null,
  report_frontend_error: null,
  editor_open: editorView,
  editor_painted: null,
  editor_dirty: null,
  editor_export: editorSaved,
  editor_close: null,
  pin_open: pinView,
  pin_drag_start: null,
  pin_zoom: { scale: 1.25 },
  pin_menu: null,
  pin_action: null,
  shortcut_recording: null,
  updater_state: updaterView,
  updater_check: updaterView,
  updater_download: updaterView,
  updater_install: null,
  clipboard_overview: clipboardOverview,
  clipboard_clear: clipboardOverview,
  running_apps: [{ id: 'com.example', name: 'Example' }],
  pick_excluded_app: settingsView,
  open_pasteboard_settings: null,
  shelf_ready: shelfView,
  shelf_close: null,
  shelf_open_settings: null,
  shelf_painted: null,
  shelf_hidden: null,
  shelf_items: { ...shelfPage, queue: [21] },
  shelf_file_status: [{ id: 21, missing: true, bytes: null }],
  shelf_paste: { kind: 'copied', cause: 'targetGone' },
  shelf_pin: null,
  shelf_delete: null,
  shelf_reveal: { text: 'A copied line' },
  shelf_preview: shelfPreview,
  shelf_preview_frame: shelfFrame,
  shelf_copy_text: null,
  shelf_edit: { kind: 'limit' },
  shelf_resize: shelfFrame,
  shelf_set_position: shelfFrame,
  shelf_section_create: shelfSections,
  shelf_section_rename: shelfSections,
  shelf_section_delete: [],
  shelf_section_move: shelfSections,
  shelf_set_section: null,
  shelf_queue_toggle: [21, 8],
  shelf_queue_clear: [],
  shelf_queue_paste: { kind: 'pasted' },
};

function without(value: Record<string, unknown>, key: string): Record<string, unknown> {
  return Object.fromEntries(Object.entries(value).filter(([k]) => k !== key));
}

describe('event guards', () => {
  it.each(Object.entries(validEvents))('%s accepts its wire payload', (name, payload) => {
    expect(eventGuards[name as EventName](payload)).toBe(true);
  });

  it.each(Object.entries(validEvents))(
    '%s rejects non-objects and extra fields',
    (name, payload) => {
      const guard = eventGuards[name as EventName];
      expect(guard(null)).toBe(false);
      expect(guard('x')).toBe(false);
      expect(guard({ ...(payload as object), extra: 1 })).toBe(false);
    },
  );

  it('history:changed refuses a negative count', () => {
    const guard = eventGuards['history:changed'];
    expect(guard({ ...historyState, total: -1 })).toBe(false);
    expect(guard({ ...historyState, pinned: -1 })).toBe(false);
    expect(guard({ ...historyState, kept: -1 })).toBe(false);
  });

  it('history:text refuses an id that is no row id', () => {
    const guard = eventGuards['history:text'];
    expect(guard({ id: -1 })).toBe(false);
    expect(guard({ id: '21' })).toBe(false);
  });

  it('shelf:show refuses the open state and its page', () => {
    const guard = eventGuards['shelf:show'];
    expect(guard(shelfView)).toBe(false);
    expect(guard({ generation: 3, page: shelfPage })).toBe(false);
    expect(guard({ generation: 3, page: null })).toBe(false);
  });

  it('shelf_ready accepts a page that could not be read', () => {
    expect(commandResultGuards.shelf_ready({ ...shelfView, page: null })).toBe(true);
  });

  it.each([
    ['an unknown kind', { kind: 'video' }],
    ['a kind in snake case', { kind: 'rich_text' }],
    ['an unknown sensitive name', { sensitive: 'api_key' }],
    ['a negative size', { bytes: -1 }],
    ['a negative id', { id: -1 }],
    ['a negative width', { width: -1 }],
    ['a section that is no row', { section: 0 }],
    ['an extra field', { path: '/Users/me' }],
  ])('shelf_ready refuses an item with %s', (_, wrong) => {
    const items = [{ ...shelfItem, ...wrong }];
    expect(commandResultGuards.shelf_ready({ ...shelfView, page: { ...shelfPage, items } })).toBe(
      false,
    );
  });

  it('shelf_ready refuses an item without its tail field', () => {
    const items = [without(shelfItem, 'tail')];
    expect(commandResultGuards.shelf_ready({ ...shelfView, page: { ...shelfPage, items } })).toBe(
      false,
    );
  });

  it('shelf_ready refuses a page that is too long, has a broken cursor or a negative total', () => {
    const withPage = (wrong: object): boolean =>
      commandResultGuards.shelf_ready({ ...shelfView, page: { ...shelfPage, ...wrong } });
    const rows = (count: number): object => ({
      items: Array.from({ length: count }, () => shelfItem),
    });
    expect(withPage(rows(100))).toBe(true);
    expect(withPage(rows(101))).toBe(false);
    expect(withPage({ next: { usedAt: 1 } })).toBe(false);
    expect(withPage({ total: -1 })).toBe(false);
  });

  it('a section is a built-in name or the row of a user section', () => {
    expect(['all', 'code', { user: 3 }].filter(isShelfSection)).toHaveLength(3);
    const wrong = ['mine', 'user', { user: 0 }, { user: '3' }, { user: 1, x: 1 }, {}, null];
    expect(wrong.filter(isShelfSection)).toEqual([]);
  });

  it('shelf_section_create answers with 20 named sections at most', () => {
    const guard = commandResultGuards.shelf_section_create;
    const sections = (count: number) =>
      Array.from({ length: count }, (_, n) => ({ id: n + 1, name: `Section ${n}` }));
    expect(guard(sections(20))).toBe(true);
    expect(guard(sections(21))).toBe(false);
    expect(guard([{ id: 0, name: 'Work' }])).toBe(false);
    expect(guard([{ id: 1, name: 'Work', count: 2 }])).toBe(false);
  });

  it('the queue is a list of 100 rows at most', () => {
    const ids = (count: number) => Array.from({ length: count }, (_, n) => n + 1);
    const guard = commandResultGuards.shelf_queue_toggle;
    expect(guard(ids(100))).toBe(true);
    for (const wrong of [ids(101), [0], ['1'], [1.5], null]) {
      expect(guard(wrong)).toBe(false);
      expect(commandResultGuards.shelf_ready({ ...shelfView, queue: wrong })).toBe(false);
    }
  });

  it('shelf_queue_paste answers null when nothing was pasted', () => {
    expect(commandResultGuards.shelf_queue_paste(null)).toBe(true);
    expect(commandResultGuards.shelf_queue_paste({ kind: 'limit' })).toBe(false);
  });

  it('shelf_file_status accepts the size of 50 files at most', () => {
    const guard = commandResultGuards.shelf_file_status;
    const status = { id: 21, missing: false, bytes: 48_213 };
    const statuses = (count: number) => Array.from({ length: count }, () => status);
    expect(guard(statuses(50))).toBe(true);
    expect(guard(statuses(51))).toBe(false);
    for (const wrong of [{ bytes: -1 }, { missing: null }, { path: '/Users/someone' }]) {
      expect(guard([{ ...status, ...wrong }]), JSON.stringify(wrong)).toBe(false);
    }
  });

  it.each([
    { kind: 'copied' },
    { kind: 'copied', cause: 'unknown' },
    { kind: 'pasted', cause: 'failed' },
    { kind: 'failed' },
  ])('shelf_paste refuses the result %j', (result) => {
    expect(commandResultGuards.shelf_paste(result)).toBe(false);
  });

  it.each([{ kind: 'failed' }, { kind: 'opened', editor: 1 }, null])(
    'shelf_edit refuses the result %j',
    (result) => {
      expect(commandResultGuards.shelf_edit(result)).toBe(false);
    },
  );

  it.each([
    ['an unknown state', { picture: { state: 'pending', text: null } }],
    ['a picture with a path', { picture: { state: 'done', text: 'a', path: '/Users/me' } }],
    ['a picture without its text field', { picture: { state: 'empty' } }],
    ['an item with a path', { item: { ...shelfItem, path: '/Users/me' } }],
    ['a time before 1970', { createdAt: -1 }],
    ['a cut that is no switch', { textCut: null }],
  ])('shelf_preview refuses %s', (_, wrong) => {
    expect(commandResultGuards.shelf_preview({ ...shelfPreview, ...wrong })).toBe(false);
  });

  it('shelf_preview accepts 20,000 characters of text, also beyond the BMP, and no more', () => {
    const guard = commandResultGuards.shelf_preview;
    for (const [count, isAccepted] of [
      [20_000, true],
      [20_001, false],
    ] as const) {
      for (const text of ['a'.repeat(count), '😀'.repeat(count)]) {
        expect(guard({ ...shelfPreview, text }), `text ${count}`).toBe(isAccepted);
        const picture = { state: 'done', text };
        expect(guard({ ...shelfPreview, picture }), `picture ${count}`).toBe(isAccepted);
      }
    }
  });

  it('shelf events refuse an unknown dock, a size of zero and a negative generation', () => {
    const moved = eventGuards['shelf:moved'];
    expect(moved({ ...shelfFrame, position: 'center' })).toBe(false);
    expect(moved({ ...shelfFrame, size: 0 })).toBe(false);
    expect(moved(without(shelfFrame, 'max'))).toBe(false);
    expect(eventGuards['shelf:show']({ generation: -1 })).toBe(false);
    expect(commandResultGuards.shelf_ready({ ...shelfView, generation: -1 })).toBe(false);
    expect(eventGuards['shelf:hide']({ generation: -1, animate: true })).toBe(false);
    expect(eventGuards['shelf:hide']({ generation: 3 })).toBe(false);
  });

  it('settings:show-tab and shortcut:pressed accept known names only', () => {
    const showTab = eventGuards['settings:show-tab'];
    const tabs = ['general', 'shortcuts', 'editor', 'clipboard', 'about', 'history'];
    expect(tabs.map((tab) => showTab({ tab }))).toEqual([true, true, true, true, true, false]);
    expect(eventGuards['shortcut:pressed']({ id: 'captureMoon' })).toBe(false);
  });

  it.each([
    ['Q', true],
    ['7', true],
    ['q', false],
    ['QQ', false],
    ['', false],
    ['é', false],
  ])('tools:changed takes one upper-case letter or digit as a tool key: %j', (rect, valid) => {
    const tools = { ...captureBegin.tools, toolKeys: { ...toolKeys, rect } };
    expect(eventGuards['tools:changed'](tools)).toBe(valid);
  });

  it('capture:begin rejects nested drift', () => {
    const guard = eventGuards['capture:begin'];
    expect(guard({ ...captureBegin, platform: 'linux' })).toBe(false);
    expect(guard({ ...captureBegin, captureId: -1 })).toBe(false);
    expect(guard({ ...captureBegin, frame: { width: 1, height: 1, encoding: 'jpeg' } })).toBe(
      false,
    );
    expect(guard({ ...captureBegin, tools: { ...captureBegin.tools, color: 'gold' } })).toBe(false);
    expect(guard({ ...captureBegin, tools: { ...captureBegin.tools, tool: 'crop' } })).toBe(false);
    for (const wrong of [{ arrowStyle: 'wavy' }, { mosaicMode: 'frosted' }]) {
      expect(guard({ ...captureBegin, tools: { ...captureBegin.tools, ...wrong } })).toBe(false);
    }
    expect(
      guard({
        ...captureBegin,
        tools: { ...captureBegin.tools, toolKeys: without(toolKeys, 'step') },
      }),
    ).toBe(false);
    expect(guard({ ...captureBegin, monitor: { ...monitor, scale: 0 } })).toBe(false);
    expect(guard({ ...captureBegin, monitor: without(monitor, 'logical') })).toBe(false);
  });

  it('capture:begin names one of the two intents', () => {
    const guard = eventGuards['capture:begin'];
    expect(guard({ ...captureBegin, intent: 'text' })).toBe(true);
    expect(guard({ ...captureBegin, intent: 'ocr' })).toBe(false);
    expect(guard(without(captureBegin, 'intent'))).toBe(false);
  });

  it('capture:begin accepts up to 256 window rects and nothing but rects', () => {
    const guard = eventGuards['capture:begin'];
    const [window = {}] = captureBegin.windows;
    expect(guard({ ...captureBegin, windows: [] })).toBe(true);
    expect(guard({ ...captureBegin, windows: Array(256).fill(window) })).toBe(true);
    expect(guard({ ...captureBegin, windows: Array(257).fill(window) })).toBe(false);
    expect(guard({ ...captureBegin, mode: 'area' })).toBe(false);
    expect(guard(without(captureBegin, 'windows'))).toBe(false);
    for (const change of [{ title: 'Inbox' }, { x: -1 }, { y: 0.5 }, { width: 0 }, { height: 0 }]) {
      const windows = [{ ...window, ...change }];
      expect(guard({ ...captureBegin, windows }), JSON.stringify(change)).toBe(false);
    }
  });
});

describe('command result guards', () => {
  it.each(Object.entries(validResults))('%s accepts its wire result', (name, result) => {
    expect(commandResultGuards[name as CommandName](result)).toBe(true);
  });

  it('unit results accept only null', () => {
    expect(commandResultGuards.overlay_ready(undefined)).toBe(false);
    expect(commandResultGuards.overlay_ready({})).toBe(false);
  });

  it('quick_card_action accepts a card or null', () => {
    expect(commandResultGuards.quick_card_action(quickCard)).toBe(true);
  });
});

describe('dto guards', () => {
  it('QuickCardView matches the Rust wire shape exactly', () => {
    expect(isQuickCardView({ ...quickCard, status: { kind: 'copied' } })).toBe(true);
    expect(isQuickCardView({ ...quickCard, status: { kind: 'plain' } })).toBe(true);
    expect(isQuickCardView({ ...quickCard, status: { kind: 'saved' } })).toBe(false);
    expect(isQuickCardView({ ...quickCard, status: { kind: 'copied', fileName: 'a' } })).toBe(
      false,
    );
    expect(isQuickCardView({ ...quickCard, status: { kind: 'Saved', fileName: 'a' } })).toBe(false);
    expect(isQuickCardView(without(quickCard, 'shotId'))).toBe(false);
    expect(isQuickCardView({ ...quickCard, shotId: '3' })).toBe(false);
    expect(isQuickCardView({ ...quickCard, width: 1.5 })).toBe(false);
  });

  it('an excluded app may hold keys of a newer version but needs its id and name', () => {
    const withApp = (app: object) => ({
      ...settingsView,
      settings: {
        ...settingsView.settings,
        clipboard: { ...settingsView.settings.clipboard, excludedApps: [app] },
      },
    });
    const app = { id: 'com.example', name: 'Example' };
    expect(isSettingsView(withApp({ ...app, since: 2027 }))).toBe(true);
    expect(isSettingsView(withApp({ id: 'com.example' }))).toBe(false);
  });

  it('FinishMetaView matches the strict Rust header shape', () => {
    const rect = { x: 400, y: 210, width: 1120, height: 680 };
    const meta = {
      capture: 4,
      monitor: 1,
      width: 1120,
      height: 680,
      action: 'copy',
      rect,
      source: 'area',
    };
    expect(isFinishMetaView({ ...meta, source: 'window' })).toBe(true);
    expect(isFinishMetaView({ ...meta, source: 'full' })).toBe(false);
    expect(isFinishMetaView(without(meta, 'source'))).toBe(false);
    expect(isFinishMetaView(without(meta, 'rect'))).toBe(false);
    for (const change of [{ x: -1 }, { y: 0.5 }, { width: 0 }, { title: 'Inbox' }]) {
      const invalid = { ...meta, rect: { ...rect, ...change } };
      expect(isFinishMetaView(invalid), JSON.stringify(change)).toBe(false);
    }
    for (const action of ['done', 'copy', 'save', 'pin']) {
      expect(isFinishMetaView({ ...meta, action }), action).toBe(true);
    }
    expect(isFinishMetaView({ ...meta, action: 'delete' })).toBe(false);
    expect(isFinishMetaView({ ...meta, path: '../../etc/passwd' })).toBe(false);
    expect(isFinishMetaView({ ...meta, width: 0 })).toBe(false);
    expect(isFinishMetaView({ ...meta, height: 16385 })).toBe(false);
    expect(isFinishMetaView({ ...meta, monitor: 1.5 })).toBe(false);
    expect(isFinishMetaView(without(meta, 'action'))).toBe(false);
  });

  it('EditorView is exact and carries the tool defaults', () => {
    expect(isEditorView(editorView)).toBe(true);
    expect(isEditorView({ ...editorView, scale: 1.5 })).toBe(true);
    expect(isEditorView({ ...editorView, path: '/Users/me/a.png' })).toBe(false);
    expect(isEditorView(without(editorView, 'title'))).toBe(false);
    for (const change of [
      { editorId: -1 },
      { shotId: 1.5 },
      { width: 0 },
      { height: 0 },
      { scale: 0 },
      { scale: Number.NaN },
      { title: 7 },
      { platform: 'linux' },
      { tools: { ...captureBegin.tools, color: 'gold' } },
    ]) {
      expect(isEditorView({ ...editorView, ...change }), JSON.stringify(change)).toBe(false);
    }
  });

  it('EditorExportView is copied or saved with its flags', () => {
    expect(isEditorExportView({ kind: 'copied' })).toBe(true);
    expect(isEditorExportView(editorSaved)).toBe(true);
    expect(isEditorExportView({ kind: 'copied', fileName: 'a.png' })).toBe(false);
    expect(isEditorExportView({ ...editorSaved, kind: 'pinned' })).toBe(false);
    expect(isEditorExportView({ ...editorSaved, clean: 1 })).toBe(false);
    expect(isEditorExportView({ ...editorSaved, path: '/Users/me/a.png' })).toBe(false);
    for (const key of ['fileName', 'clean', 'close']) {
      expect(isEditorExportView(without(editorSaved, key)), key).toBe(false);
    }
  });

  it('EditorExportMetaView matches the strict Rust header shape', () => {
    expect(isEditorExportMetaView(editorExportMeta)).toBe(true);
    for (const action of ['copy', 'save']) {
      expect(isEditorExportMetaView({ ...editorExportMeta, action })).toBe(true);
    }
    for (const change of [
      { action: 'pin' },
      { width: 0 },
      { height: 16385 },
      { scale: 0 },
      { scale: Number.POSITIVE_INFINITY },
      { revision: -1 },
      { revision: 1.5 },
      { thenClose: 'yes' },
      { path: '../../etc/passwd' },
    ]) {
      const invalid = { ...editorExportMeta, ...change };
      expect(isEditorExportMetaView(invalid), JSON.stringify(change)).toBe(false);
    }
    for (const key of Object.keys(editorExportMeta)) {
      expect(isEditorExportMetaView(without(editorExportMeta, key)), key).toBe(false);
    }
  });

  it('PinView and PinZoomView are exact and take positive sizes and scales only', () => {
    expect(isPinView(pinView)).toBe(true);
    expect(isPinView({ ...pinView, path: '/Users/me/a.png' })).toBe(false);
    for (const key of Object.keys(pinView))
      expect(isPinView(without(pinView, key)), key).toBe(false);
    for (const key of ['logicalWidth', 'logicalHeight', 'scale', 'minScale', 'maxScale']) {
      for (const value of [0, -1, Number.NaN, '1']) {
        expect(isPinView({ ...pinView, [key]: value }), `${key} ${value}`).toBe(false);
      }
    }
    expect(isPinView({ ...pinView, shotId: 1.5 })).toBe(false);
    expect(isPinView({ ...pinView, title: 7 })).toBe(false);
    expect(isPinZoomView({ scale: 0.1 })).toBe(true);
    for (const invalid of [{ scale: 0 }, { scale: null }, {}, { scale: 1, shotId: 7 }]) {
      expect(isPinZoomView(invalid), JSON.stringify(invalid)).toBe(false);
    }
  });

  it('CommandErrorView requires a known code and string params', () => {
    for (const code of ['save-target-invalid', 'limit-reached', 'drag-failed']) {
      expect(isCommandErrorView({ code, messageKey: `error.${code}`, params: {} })).toBe(true);
    }
    const error = { code: 'save-failed', messageKey: 'error.save-failed', params: { folder: 'x' } };
    expect(isCommandErrorView(error)).toBe(true);
    expect(isCommandErrorView({ ...error, code: 'boom' })).toBe(false);
    expect(isCommandErrorView({ ...error, params: { n: 1 } })).toBe(false);
    expect(isCommandErrorView(without(error, 'params'))).toBe(false);
  });

  it('ToastView and ToastResultView follow their unions', () => {
    expect(isToastView({ ...toast, action: null })).toBe(true);
    for (const key of [
      'toast.tooManyEditors',
      'toast.tooManyPins',
      'toast.textCopied',
      'toast.noTextFound',
      'toast.ocrTooLarge',
      'toast.ocrTimeout',
      'toast.ocrNoEngine',
      'toast.ocrBusy',
      'toast.ocrFailed',
      'error.generic',
    ]) {
      expect(isToastView({ ...toast, key, action: null }), key).toBe(true);
    }
    expect(isToastView({ ...toast, key: 'toast.unknown' })).toBe(false);
    expect(isToastView({ ...toast, action: { id: 'chooseFolder' } })).toBe(false);
    const openPane = { id: 'openAccessibility', labelKey: 'toast.action.openAccessibility' };
    expect(isToastView({ ...toast, action: openPane })).toBe(true);
    for (const action of [
      { ...openPane, id: 'deleteAll' },
      { ...openPane, id: 'chooseFolder' },
    ]) {
      expect(isToastView({ ...toast, action }), action.id).toBe(false);
    }
    expect(isToastResultView({ kind: 'cancelled' })).toBe(true);
    expect(isToastResultView({ kind: 'opened' })).toBe(true);
    expect(isToastResultView({ kind: 'cancelled', fileName: 'a' })).toBe(false);
  });

  it('SettingsJsonV1 validates known fields and keeps unknown keys', () => {
    expect(isSettingsJsonV1({ ...settingsJson, future: { x: 1 } })).toBe(true);
    expect(isSettingsJsonV1({ ...settingsJson, version: -1 })).toBe(false);
    expect(
      isSettingsJsonV1({
        ...settingsJson,
        general: { ...settingsJson.general, launchAtLogin: 'yes' },
      }),
    ).toBe(false);
    expect(
      isSettingsJsonV1({
        ...settingsJson,
        clipboard: { ...settingsJson.clipboard, retentionDays: null },
      }),
    ).toBe(true);
    expect(
      isSettingsJsonV1({
        ...settingsJson,
        editor: { ...settingsJson.editor, fontSizePt: 97 },
      }),
    ).toBe(false);
    expect(
      isSettingsJsonV1({
        ...settingsJson,
        shortcuts: { ...settingsJson.shortcuts, captureArea: { mac: 1, win: null } },
      }),
    ).toBe(false);
    expect(isSettingsJsonV1(without(settingsJson, 'editor'))).toBe(false);
  });

  it('SettingsJsonV1 takes both update switches as booleans and keeps unknown keys', () => {
    const accepts = (updates: unknown): boolean => isSettingsJsonV1({ ...settingsJson, updates });
    expect(accepts({ autoCheck: false, autoDownload: false, channel: 'beta' })).toBe(true);
    expect(accepts({ autoCheck: 'false', autoDownload: true })).toBe(false);
    expect(accepts({ autoCheck: true, autoDownload: 1 })).toBe(false);
    expect(accepts({ autoDownload: true })).toBe(false);
  });

  it('SettingsView, PermissionView, AppInfoView and FinishOutcomeView are exact', () => {
    expect(
      isSettingsView({
        ...settingsView,
        launchError: {
          code: 'autostart-failed',
          messageKey: 'settings.general.launchError',
          params: {},
        },
      }),
    ).toBe(true);
    expect(isSettingsView({ ...settingsView, resolvedLocale: 'de' })).toBe(false);
    expect(isPermissionView({ ...permission, screenRecording: 'denied' })).toBe(false);
    expect(isAppInfoView({ ...(validResults.app_info as object), platform: 'linux' })).toBe(false);
    expect(isAppInfoView({ ...(validResults.app_info as object), license: 'MIT' })).toBe(true);
    expect(isAppInfoView({ ...(validResults.app_info as object), links: 'no' })).toBe(false);
    expect(isFinishOutcomeView({ kind: 'shot', shotId: -3 })).toBe(false);
  });

  it('an updater view has a known state, activity and problem, and a whole percentage', () => {
    for (const invalid of [
      { ...updaterView, state: 'installing' },
      { ...updaterView, activity: 'ready' },
      { ...updaterView, installsOnQuit: null },
      { ...updaterView, version: 4 },
      { ...updaterView, percent: 101 },
      { ...updaterView, percent: 4.5 },
      { ...updaterView, problem: 'unknown' },
      { ...updaterView, lastCheck: -1 },
      without(updaterView, 'problemVersion'),
    ]) {
      expect(isUpdaterView(invalid), JSON.stringify(invalid)).toBe(false);
    }
  });

  it('a finish is a shot or the state of a text, never the text itself', () => {
    const text = { kind: 'text', status: 'copied', chars: 12 };
    expect(isFinishOutcomeView(text)).toBe(true);
    for (const invalid of [
      { shotId: 3 },
      { ...text, kind: 'shot' },
      { ...text, status: 'done' },
      { ...text, chars: -1 },
      { ...text, text: 'Invoice' },
      without(text, 'status'),
    ]) {
      expect(isFinishOutcomeView(invalid), JSON.stringify(invalid)).toBe(false);
    }
  });
});
