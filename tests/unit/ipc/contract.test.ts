import { readFileSync, readdirSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { isDeepStrictEqual } from 'node:util';
import { describe, expect, it } from 'vitest';
import { STROKE_PT } from '../../../src/annotation/style';
import {
  commandResultGuards,
  isAppInfoView,
  isCaptureBeginEvent,
  isCaptureEndEvent,
  isCaptureReadingEvent,
  isClipboardOverview,
  isCommandErrorView,
  isEditorExportMetaView,
  isEditorExportView,
  isEditorSaveRequestedEvent,
  isEditorSavedEvent,
  isEditorView,
  isErrorCode,
  isFinishMetaView,
  isFinishOutcomeView,
  isHistoryStateView,
  isHistoryTextEvent,
  isPasteResult,
  isPermissionView,
  isPinView,
  isPinZoomView,
  isQuickCardHideEvent,
  isQuickCardView,
  isRunningApps,
  isSelectionClaimedEvent,
  isSettingsShowTabEvent,
  isSettingsView,
  isShelfEditResult,
  isShelfFileStatuses,
  isShelfFrameView,
  isShelfHideEvent,
  isShelfItemsView,
  isShelfPage,
  isShelfPreview,
  isShelfRevealView,
  isShelfSections,
  isShelfShowEvent,
  isShelfView,
  isShortcutPressedEvent,
  isToastHideEvent,
  isToastResultView,
  isToastView,
  isToolDefaults,
  isToolStateView,
  isUpdaterView,
  type Guard,
} from '../../../src/ipc/guards';
import type {
  CommandArgs,
  CommandName,
  ErrorCode,
  PictureState,
  SensitiveName,
  SettingsPatchView,
  ShelfItem,
  ShelfItemKind,
  ShelfPreview,
  ShelfView,
  ToastKey,
} from '../../../src/ipc/types';

const fixtureDir = resolve(import.meta.dirname, '..', '..', '..', 'src-tauri/tests/fixtures/ipc');

const PATCH_OPS = [
  'setCopyToClipboard',
  'setShowQuickCard',
  'setPlaySound',
  'setShutterEffect',
  'setFormat',
  'setFilenamePattern',
  'setLanguage',
  'setLaunchAtLogin',
  'setShortcut',
  'setToolKey',
  'resetShortcuts',
  'restoreShortcuts',
  'setDefaultColor',
  'setStrokeWidth',
  'setFontSize',
  'setArrowStyle',
  'setMosaicMode',
  'setMosaicIntensity',
  'setRememberLastTool',
  'setCloseAfterSave',
  'setSaveRetina2x',
  'setAutoCheck',
  'setAutoDownload',
  'setClipboardEnabled',
  'setRetentionDays',
  'setShelfPosition',
  'setShelfHeight',
  'setShelfWidth',
  'setClipboardType',
  'setOcrImages',
  'setCopySound',
  'setMaskSensitive',
  'setSkipPasswordManagers',
  'addExcludedApp',
  'removeExcludedApp',
] as const satisfies ReadonlyArray<SettingsPatchView['op']>;

const TOAST_KEYS: Record<ToastKey, true> = {
  'toast.captureFailed': true,
  'toast.displayChanged': true,
  'toast.tooLarge': true,
  'toast.clipboardFailed': true,
  'toast.saveFailed': true,
  'toast.saveFolderFallback': true,
  'toast.settingsReset': true,
  'toast.imageInvalid': true,
  'toast.tooManyEditors': true,
  'toast.tooManyPins': true,
  'toast.textCopied': true,
  'toast.noTextFound': true,
  'toast.ocrTooLarge': true,
  'toast.ocrTimeout': true,
  'toast.ocrNoEngine': true,
  'toast.ocrBusy': true,
  'toast.ocrFailed': true,
  'toast.copiedPressPaste': true,
  'toast.pasteTruncated': true,
  'toast.historyLowDisk': true,
  'toast.historyImagesFull': true,
  'toast.historyReset': true,
  'toast.historyNewer': true,
  'error.generic': true,
};

const PICTURE_STATES: Record<PictureState, true> = {
  reading: true,
  done: true,
  empty: true,
  failed: true,
  off: true,
  hidden: true,
};
const SHELF_KINDS: Record<ShelfItemKind, true> = {
  text: true,
  richText: true,
  link: true,
  image: true,
  screenshot: true,
  file: true,
  color: true,
  code: true,
};
const SENSITIVE_NAMES: Record<SensitiveName, true> = {
  card: true,
  iban: true,
  accessKey: true,
  token: true,
  privateKey: true,
  secret: true,
};

const isSettingsPatchView: Guard<SettingsPatchView> = (value): value is SettingsPatchView => {
  if (typeof value !== 'object' || value === null) return false;
  const record = value as Record<string, unknown>;
  const keys = record.op === 'resetShortcuts' ? ['op'] : ['op', 'value'];
  return (
    (PATCH_OPS as readonly unknown[]).includes(record.op) &&
    JSON.stringify(Object.keys(record).sort()) === JSON.stringify(keys)
  );
};

type ShelfCommand = Extract<CommandName, `shelf_${string}`>;
type ShelfCall = { [K in ShelfCommand]: { command: K; args: CommandArgs[K] } }[ShelfCommand];

const SHELF_CALLS: ShelfCall[] = [
  { command: 'shelf_ready', args: {} },
  { command: 'shelf_close', args: {} },
  { command: 'shelf_open_settings', args: { tab: 'clipboard' } },
  { command: 'shelf_open_settings', args: { tab: 'shortcuts' } },
  { command: 'shelf_painted', args: { generation: 3 } },
  { command: 'shelf_hidden', args: { generation: 3 } },
  {
    command: 'shelf_items',
    args: { query: { section: 'all', text: '', after: null, limit: 50 } },
  },
  {
    command: 'shelf_items',
    args: {
      query: {
        section: 'pinned',
        text: 'report',
        after: { usedAt: 1_765_500_002_000, id: 8 },
        limit: 100,
      },
    },
  },
  {
    command: 'shelf_items',
    args: { query: { section: 'screenshots', text: '', after: null, limit: 1 } },
  },
  {
    command: 'shelf_items',
    args: { query: { section: 'links', text: '', after: null, limit: 1 } },
  },
  {
    command: 'shelf_items',
    args: { query: { section: 'code', text: '', after: null, limit: 1 } },
  },
  {
    command: 'shelf_items',
    args: { query: { section: { user: 3 }, text: '', after: null, limit: 1 } },
  },
  { command: 'shelf_file_status', args: { ids: [] } },
  { command: 'shelf_paste', args: { id: 21, plain: true } },
  { command: 'shelf_pin', args: { id: 21, pinned: true } },
  { command: 'shelf_delete', args: { id: 21 } },
  { command: 'shelf_reveal', args: { id: 21 } },
  { command: 'shelf_preview', args: { id: 21 } },
  { command: 'shelf_preview_frame', args: { open: true } },
  { command: 'shelf_copy_text', args: { id: 21 } },
  { command: 'shelf_edit', args: { id: 21 } },
  { command: 'shelf_resize', args: { size: 380.5, commit: false } },
  { command: 'shelf_set_position', args: { position: 'left' } },
  { command: 'shelf_section_create', args: { name: 'Work' } },
  { command: 'shelf_section_rename', args: { id: 3, name: 'Job' } },
  { command: 'shelf_section_delete', args: { id: 3 } },
  { command: 'shelf_section_move', args: { id: 3, index: 1 } },
  { command: 'shelf_set_section', args: { id: 21, section: 3 } },
  { command: 'shelf_set_section', args: { id: 21, section: null } },
  { command: 'shelf_queue_toggle', args: { id: 21 } },
  { command: 'shelf_queue_clear', args: {} },
  { command: 'shelf_queue_paste', args: {} },
];
const isShelfCall: Guard<ShelfCall> = (value): value is ShelfCall =>
  SHELF_CALLS.some((call) => isDeepStrictEqual(call, value));

const guards: Record<string, Guard<unknown>> = {
  app_info_view: isAppInfoView,
  capture_begin_event: isCaptureBeginEvent,
  capture_end_event: isCaptureEndEvent,
  capture_reading_event: isCaptureReadingEvent,
  clipboard_overview: isClipboardOverview,
  command_error_view: isCommandErrorView,
  editor_export_meta_view: isEditorExportMetaView,
  editor_export_view: isEditorExportView,
  editor_save_requested_event: isEditorSaveRequestedEvent,
  editor_saved_event: isEditorSavedEvent,
  editor_view: isEditorView,
  finish_meta_view: isFinishMetaView,
  finish_outcome_view: isFinishOutcomeView,
  history_state: isHistoryStateView,
  history_text_event: isHistoryTextEvent,
  permission_view: isPermissionView,
  pin_view: isPinView,
  pin_zoom_view: isPinZoomView,
  quick_card_hide_event: isQuickCardHideEvent,
  quick_card_view: isQuickCardView,
  running_apps: isRunningApps,
  selection_claimed_event: isSelectionClaimedEvent,
  settings_patch_view: isSettingsPatchView,
  settings_show_tab_event: isSettingsShowTabEvent,
  settings_view: isSettingsView,
  shelf_args: isShelfCall,
  shelf_edit_result: isShelfEditResult,
  shelf_file_status: isShelfFileStatuses,
  shelf_frame: isShelfFrameView,
  shelf_hide: isShelfHideEvent,
  shelf_items: isShelfItemsView,
  shelf_page: isShelfPage,
  shelf_paste_result: isPasteResult,
  shelf_preview: isShelfPreview,
  shelf_reveal: isShelfRevealView,
  shelf_sections: isShelfSections,
  shelf_show: isShelfShowEvent,
  shelf_view: isShelfView,
  shortcut_pressed_event: isShortcutPressedEvent,
  toast_hide_event: isToastHideEvent,
  toast_result_view: isToastResultView,
  toast_view: isToastView,
  tool_state_view: isToolStateView,
  tools_changed_event: isToolDefaults,
  updater_view: isUpdaterView,
};

function fixture(name: string): unknown[] {
  const parsed: unknown = JSON.parse(readFileSync(join(fixtureDir, `${name}.json`), 'utf8'));
  if (!Array.isArray(parsed)) throw new TypeError(`${name}.json is not an array`);
  return parsed;
}

describe('Rust DTO contract fixtures', () => {
  it('the stroke range is the one of the core', () => {
    const views = fixture('settings_view').filter(isSettingsView);
    const { min, max, default: initial } = STROKE_PT;
    const widths = views.map((view) => view.settings.editor.strokeWidth);
    expect(widths).toEqual([initial, initial, min, max]);
    const [view] = views;
    if (!view) throw new Error('no sample');
    for (const strokeWidth of [min - 1, max + 1, 4.5, 'medium']) {
      const { settings } = view;
      const editor = { ...settings.editor, strokeWidth };
      expect(isSettingsView({ ...view, settings: { ...settings, editor } })).toBe(false);
    }
  });

  it('has a TS guard for every generated fixture file', () => {
    const files = readdirSync(fixtureDir)
      .filter((file) => file.endsWith('.json'))
      .map((file) => file.slice(0, -'.json'.length))
      .sort();
    expect(files).toEqual(Object.keys(guards).sort());
  });

  it.each(Object.entries(guards))('%s parses with its TS guard', (name, guard) => {
    const samples = fixture(name);
    expect(samples.length).toBeGreaterThan(0);
    for (const sample of samples) expect(guard(sample), JSON.stringify(sample)).toBe(true);
  });

  it('covers all 29 error codes in TS order', () => {
    const codes = fixture('command_error_view')
      .slice(0, 29)
      .map((sample) => (sample as { code: ErrorCode }).code);
    expect(codes.every(isErrorCode)).toBe(true);
    expect(new Set(codes).size).toBe(29);
    expect(codes.slice(7, 9)).toEqual(['clipboard-failed', 'clipboard-busy']);
    expect(codes.slice(15)).toEqual([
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
    ]);
  });

  it('covers every toast key of the TS type', () => {
    const keys = fixture('toast_view').map((sample) => (sample as { key: string }).key);
    expect([...new Set(keys)].sort()).toEqual(Object.keys(TOAST_KEYS).sort());
  });

  it('covers every item kind and every sensitive name of a shelf item', () => {
    const items = fixture('shelf_view').flatMap(
      (sample): ShelfItem[] => (sample as ShelfView).page?.items ?? [],
    );
    const kinds = new Set(items.map((item) => item.kind));
    expect([...kinds].sort()).toEqual(Object.keys(SHELF_KINDS).sort());
    const names = new Set(items.flatMap((item) => item.sensitive ?? []));
    expect([...names].sort()).toEqual(Object.keys(SENSITIVE_NAMES).sort());
  });

  it('covers every state of the text in a picture', () => {
    const states = fixture('shelf_preview').flatMap(
      (sample) => (sample as ShelfPreview).picture?.state ?? [],
    );
    expect([...new Set(states)].sort()).toEqual(Object.keys(PICTURE_STATES).sort());
  });

  it('covers the arguments of every shelf command', () => {
    expect(fixture('shelf_args')).toEqual(SHELF_CALLS);
    const named = new Set<string>(SHELF_CALLS.map((call) => call.command));
    const declared = Object.keys(commandResultGuards).filter((name) => name.startsWith('shelf_'));
    expect([...named].sort()).toEqual(declared.sort());
  });

  it('covers every settings patch op', () => {
    const ops = fixture('settings_patch_view').map((sample) => (sample as { op: string }).op);
    expect([...new Set(ops)]).toEqual([...PATCH_OPS]);
  });

  it('rejects a fixture with an extra field', () => {
    const [card] = fixture('quick_card_view');
    expect(isQuickCardView({ ...(card as object), thumbUrl: 'x' })).toBe(false);
  });
});
