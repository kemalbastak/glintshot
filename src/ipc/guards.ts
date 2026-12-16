import { STROKE_PT } from '../annotation/style';
import type {
  AppInfoView,
  AppRefView,
  BuiltInSection,
  CaptureBeginEvent,
  CaptureEndEvent,
  CaptureReadingEvent,
  CardStatusView,
  ClipboardOverview,
  CommandErrorView,
  CommandName,
  CommandResult,
  EditorExportMetaView,
  EditorExportView,
  EditorSaveRequestedEvent,
  EditorSavedEvent,
  EditorView,
  ErrorCode,
  EventName,
  EventPayload,
  FinishMetaView,
  FinishOutcomeView,
  FrameMetaView,
  HistoryStateView,
  HistoryTextEvent,
  LastToolId,
  LogicalRectView,
  MonitorView,
  PasteCause,
  PasteResult,
  PermissionView,
  PicturePreview,
  PinView,
  PinZoomView,
  PixelRectView,
  QuickCardHideEvent,
  QuickCardView,
  RangeView,
  SelectionClaimedEvent,
  SettingsJsonV1,
  SettingsShowTabEvent,
  SettingsView,
  ShelfCursor,
  ShelfEditResult,
  ShelfFileStatus,
  ShelfFrameView,
  ShelfHideEvent,
  ShelfItem,
  ShelfItemsView,
  ShelfPage,
  ShelfPosition,
  ShelfPreview,
  ShelfRevealView,
  ShelfSection,
  ShelfSectionView,
  ShelfShowEvent,
  ShelfView,
  ShortcutPairJson,
  ShortcutPressedEvent,
  TextStatus,
  ToastActionView,
  ToastHideEvent,
  ToastKey,
  ToastResultView,
  ToastView,
  ToolDefaultsView,
  ToolId,
  ToolStateView,
  UpdaterView,
  UserSection,
  WindowRectView,
} from './types';

export type Guard<T> = (value: unknown) => value is T;
type Shape<T> = { [K in keyof T]-?: Guard<T[K]> };

const MAX_EXPORT_DIM = 16_384;
const MAX_WINDOWS = 256;
const MAX_SHELF_PAGE = 100;
const MAX_SECTIONS = 20;
const MAX_QUEUED = 100;
const MAX_FILE_STATUSES = 50;
const MAX_PREVIEW_CHARS = 20_000;
const MAX_RUNNING_APPS = 10_000;
export const MAX_EXCLUDED_APPS = 500;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function fields<T>(shape: Shape<T>, value: Record<string, unknown>): boolean {
  return Object.entries(shape).every(([key, guard]) =>
    (guard as Guard<unknown>)(Object.hasOwn(value, key) ? value[key] : undefined),
  );
}

function exact<T>(shape: Shape<T>): Guard<T> {
  const keys = Object.keys(shape);
  return (value): value is T =>
    isRecord(value) &&
    Object.keys(value).length === keys.length &&
    Object.keys(value).every((key) => Object.hasOwn(shape, key)) &&
    fields(shape, value);
}

function open<T>(shape: Shape<T>): Guard<T> {
  return (value): value is T => isRecord(value) && fields(shape, value);
}

function literal<const T extends string>(...allowed: readonly T[]): Guard<T> {
  return (value): value is T =>
    typeof value === 'string' && (allowed as readonly string[]).includes(value);
}

function nullable<T>(guard: Guard<T>): Guard<T | null> {
  return (value): value is T | null => value === null || guard(value);
}

function oneOf<T>(...guards: ReadonlyArray<Guard<T>>): Guard<T> {
  return (value): value is T => guards.some((guard) => guard(value));
}

function arrayOf<T>(guard: Guard<T>, max: number): Guard<T[]> {
  return (value): value is T[] => Array.isArray(value) && value.length <= max && value.every(guard);
}

function intIn(min: number, max: number): Guard<number> {
  return (value): value is number =>
    Number.isSafeInteger(value) && (value as number) >= min && (value as number) <= max;
}

function matching(pattern: RegExp): Guard<string> {
  return (value): value is string => typeof value === 'string' && pattern.test(value);
}

function textUpTo(maxChars: number): Guard<string> {
  return (value): value is string =>
    typeof value === 'string' &&
    (value.length <= maxChars || (value.length <= 2 * maxChars && [...value].length <= maxChars));
}

const isString: Guard<string> = (value): value is string => typeof value === 'string';
const isBool: Guard<boolean> = (value): value is boolean => typeof value === 'boolean';
const isNull: Guard<null> = (value): value is null => value === null;
const isRawBytes: Guard<ArrayBuffer> = (value): value is ArrayBuffer =>
  value instanceof ArrayBuffer;
const isFiniteNumber: Guard<number> = (value): value is number => Number.isFinite(value);
const isPositive: Guard<number> = (value): value is number =>
  Number.isFinite(value) && (value as number) > 0;
const isUint = intIn(0, Number.MAX_SAFE_INTEGER);
const isPixelCount = intIn(1, Number.MAX_SAFE_INTEGER);
const isHexColor = matching(/^#[0-9A-Fa-f]{6}$/);
const isToolKey = matching(/^[0-9A-Z]$/);

const isStringMap: Guard<Record<string, string>> = (value): value is Record<string, string> =>
  isRecord(value) && Object.values(value).every(isString);

export const isErrorCode = literal<ErrorCode>(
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
);
const isLastTool = literal<LastToolId>(
  'rect',
  'ellipse',
  'line',
  'arrow',
  'pen',
  'highlighter',
  'mosaic',
  'text',
  'step',
  'select',
);
const isStroke = intIn(STROKE_PT.min, STROKE_PT.max);
const isPlatform = literal('macos', 'windows');
const isLocale = literal('en', 'tr');

export const isCommandErrorView = exact<CommandErrorView>({
  code: isErrorCode,
  messageKey: isString,
  params: isStringMap,
});

const isLogicalRect = exact<LogicalRectView>({
  x: isFiniteNumber,
  y: isFiniteNumber,
  width: isFiniteNumber,
  height: isFiniteNumber,
});
const isMonitorView = exact<MonitorView>({
  id: isUint,
  logical: isLogicalRect,
  physicalWidth: isUint,
  physicalHeight: isUint,
  scale: isPositive,
});
const isFrameMeta = exact<FrameMetaView>({
  width: isUint,
  height: isUint,
  encoding: literal('rgba8', 'png'),
});
const isToolKeys = exact<Record<ToolId, string>>({
  rect: isToolKey,
  ellipse: isToolKey,
  line: isToolKey,
  arrow: isToolKey,
  pen: isToolKey,
  highlighter: isToolKey,
  mosaic: isToolKey,
  text: isToolKey,
  step: isToolKey,
  select: isToolKey,
  image: isToolKey,
  crop: isToolKey,
});
const isArrowStyle = literal('straight', 'curved', 'double');
const isMosaicMode = literal('pixelate', 'blur', 'solid');
export const isToolDefaults = exact<ToolDefaultsView>({
  tool: nullable(isLastTool),
  color: isHexColor,
  stroke: isStroke,
  fontSizePt: intIn(8, 96),
  mosaicIntensity: intIn(1, 10),
  mosaicMode: isMosaicMode,
  arrowStyle: isArrowStyle,
  toolKeys: isToolKeys,
  rememberLastTool: isBool,
  saveRetina2x: isBool,
});

const pixelRect = { x: isUint, y: isUint, width: isPixelCount, height: isPixelCount };
const isPixelRect = exact<PixelRectView>(pixelRect);
const isWindowRect = exact<WindowRectView>({ id: isUint, ...pixelRect });

export const isCaptureBeginEvent = exact<CaptureBeginEvent>({
  captureId: isUint,
  monitor: isMonitorView,
  frame: isFrameMeta,
  tools: isToolDefaults,
  platform: isPlatform,
  cursorHere: isBool,
  intent: literal('capture', 'text'),
  windows: arrayOf(isWindowRect, MAX_WINDOWS),
});
export const isCaptureEndEvent = exact<CaptureEndEvent>({
  captureId: isUint,
  reason: literal(
    'finished',
    'cancelled',
    'displayChanged',
    'failed',
    'paintTimeout',
    'read-timeout',
  ),
});
export const isCaptureReadingEvent = exact<CaptureReadingEvent>({ captureId: isUint });
export const isSelectionClaimedEvent = exact<SelectionClaimedEvent>({
  captureId: isUint,
  monitorId: isUint,
});
export const isFinishMetaView = exact<FinishMetaView>({
  capture: isUint,
  monitor: isUint,
  width: intIn(1, MAX_EXPORT_DIM),
  height: intIn(1, MAX_EXPORT_DIM),
  action: literal('done', 'copy', 'save', 'pin', 'ocr'),
  rect: isPixelRect,
  source: literal('area', 'window'),
});
const isTextStatus = literal<TextStatus>(
  'copied',
  'no-text',
  'too-large',
  'no-engine',
  'busy',
  'failed',
  'clipboard-failed',
  'timed-out',
  'cancelled',
);
export const isFinishOutcomeView = oneOf<FinishOutcomeView>(
  exact<{ kind: 'shot'; shotId: number }>({ kind: literal('shot'), shotId: isUint }),
  exact<{ kind: 'text'; status: TextStatus; chars: number }>({
    kind: literal('text'),
    status: isTextStatus,
    chars: isUint,
  }),
);
export const isEditorView = exact<EditorView>({
  editorId: isUint,
  shotId: isUint,
  width: isPixelCount,
  height: isPixelCount,
  scale: isPositive,
  title: isString,
  tools: isToolDefaults,
  platform: isPlatform,
});
export const isEditorExportView = oneOf<EditorExportView>(
  exact({ kind: literal('copied') }),
  exact({ kind: literal('saved'), fileName: isString, clean: isBool, close: isBool }),
);
export const isEditorExportMetaView = exact<EditorExportMetaView>({
  width: intIn(1, MAX_EXPORT_DIM),
  height: intIn(1, MAX_EXPORT_DIM),
  scale: isPositive,
  revision: isUint,
  action: literal('copy', 'save', 'saveAs'),
  thenClose: isBool,
});
export const isEditorSaveRequestedEvent = exact<EditorSaveRequestedEvent>({ thenClose: isBool });
export const isEditorSavedEvent = exact<EditorSavedEvent>({
  revision: isUint,
  fileName: isString,
  clean: isBool,
  close: isBool,
});
export const isPinView = exact<PinView>({
  shotId: isUint,
  logicalWidth: isPositive,
  logicalHeight: isPositive,
  scale: isPositive,
  minScale: isPositive,
  maxScale: isPositive,
  title: isString,
});
export const isPinZoomView = exact<PinZoomView>({ scale: isPositive });
export const isToolStateView = exact<ToolStateView>({
  tool: nullable(isLastTool),
  color: isHexColor,
  stroke: isStroke,
});

const isCardStatus = oneOf<CardStatusView>(
  exact<{ kind: 'copied' }>({ kind: literal('copied') }),
  exact<{ kind: 'saved'; fileName: string }>({ kind: literal('saved'), fileName: isString }),
  exact<{ kind: 'plain' }>({ kind: literal('plain') }),
);
export const isQuickCardView = exact<QuickCardView>({
  shotId: isUint,
  width: isUint,
  height: isUint,
  status: isCardStatus,
});
export const isQuickCardHideEvent = exact<QuickCardHideEvent>({ shotId: isUint });

const isToastKey = literal<ToastKey>(
  'toast.captureFailed',
  'toast.displayChanged',
  'toast.tooLarge',
  'toast.clipboardFailed',
  'toast.saveFailed',
  'toast.saveFolderFallback',
  'toast.settingsReset',
  'toast.imageInvalid',
  'toast.tooManyEditors',
  'toast.tooManyPins',
  'toast.textCopied',
  'toast.noTextFound',
  'toast.ocrTooLarge',
  'toast.ocrTimeout',
  'toast.ocrNoEngine',
  'toast.ocrBusy',
  'toast.ocrFailed',
  'toast.copiedPressPaste',
  'toast.pasteTruncated',
  'toast.historyLowDisk',
  'toast.historyImagesFull',
  'toast.historyReset',
  'toast.historyNewer',
  'error.generic',
);
export const isToastView = exact<ToastView>({
  id: isUint,
  key: isToastKey,
  params: isStringMap,
  action: nullable(
    oneOf<ToastActionView>(
      exact<Extract<ToastActionView, { id: 'chooseFolder' }>>({
        id: literal('chooseFolder'),
        labelKey: literal('toast.action.chooseFolder'),
      }),
      exact<Extract<ToastActionView, { id: 'openAccessibility' }>>({
        id: literal('openAccessibility'),
        labelKey: literal('toast.action.openAccessibility'),
      }),
    ),
  ),
});
export const isToastHideEvent = exact<ToastHideEvent>({ id: isUint });
export const isToastResultView = oneOf<ToastResultView>(
  exact<{ kind: 'saved'; fileName: string }>({ kind: literal('saved'), fileName: isString }),
  exact<{ kind: 'cancelled' }>({ kind: literal('cancelled') }),
  exact<{ kind: 'opened' }>({ kind: literal('opened') }),
);
export const isPermissionView = exact<PermissionView>({
  screenRecording: literal('granted', 'notGranted', 'notRequired'),
  requestedThisSession: isBool,
});

const isShelfPosition = literal<ShelfPosition>('bottom', 'top', 'left', 'right');
const isShortcutPair = open<ShortcutPairJson>({
  mac: nullable(isString),
  win: nullable(isString),
});
const appRefShape: Shape<AppRefView> = { id: isString, name: isString };
export const isRunningApps = arrayOf(exact<AppRefView>(appRefShape), MAX_RUNNING_APPS);
type Settings = SettingsJsonV1;

export const isSettingsJsonV1 = open<Settings>({
  version: isUint,
  general: open<Settings['general']>({
    language: isString,
    launchAtLogin: isBool,
    afterCapture: open<Settings['general']['afterCapture']>({
      copyToClipboard: isBool,
      showQuickCard: isBool,
      playSound: isBool,
      shutterEffect: isBool,
    }),
    save: open<Settings['general']['save']>({
      folder: isString,
      format: literal('png', 'jpg', 'webp'),
      filenamePattern: isString,
    }),
  }),
  shortcuts: open<Settings['shortcuts']>({
    captureArea: isShortcutPair,
    captureFull: isShortcutPair,
    recaptureLast: isShortcutPair,
    captureText: isShortcutPair,
    clipboardHistory: isShortcutPair,
    openRecent: isShortcutPair,
    pasteNextQueued: isShortcutPair,
    tools: open<Settings['shortcuts']['tools']>({
      arrow: isToolKey,
      rect: isToolKey,
      ellipse: isToolKey,
      line: isToolKey,
      pen: isToolKey,
      text: isToolKey,
      mosaic: isToolKey,
      highlight: isToolKey,
      step: isToolKey,
      crop: isToolKey,
      select: isToolKey,
      image: isToolKey,
    }),
  }),
  editor: open<Settings['editor']>({
    defaultColor: isHexColor,
    strokeWidth: isStroke,
    fontSizePt: intIn(8, 96),
    arrowStyle: isArrowStyle,
    mosaic: open<Settings['editor']['mosaic']>({
      mode: isMosaicMode,
      intensity: intIn(1, 10),
    }),
    rememberLastTool: isBool,
    closeAfterSave: isBool,
    saveRetina2x: isBool,
  }),
  clipboard: open<Settings['clipboard']>({
    enabled: isBool,
    retentionDays: nullable(intIn(1, 3650)),
    shelf: open<Settings['clipboard']['shelf']>({
      position: isShelfPosition,
      horizontalHeight: intIn(120, 2000),
      verticalWidth: intIn(240, 2000),
    }),
    types: open<Settings['clipboard']['types']>({
      text: isBool,
      image: isBool,
      link: isBool,
      file: isBool,
      color: isBool,
    }),
    ocrImages: isBool,
    copySound: isBool,
    maskSensitive: isBool,
    skipPasswordManagers: isBool,
    excludedApps: arrayOf(open<AppRefView>(appRefShape), MAX_EXCLUDED_APPS),
  }),
  updates: open<Settings['updates']>({ autoCheck: isBool, autoDownload: isBool }),
});

export const isSettingsView = exact<SettingsView>({
  settings: isSettingsJsonV1,
  resolvedLocale: isLocale,
  systemLanguageName: isString,
  saveFolderParent: isString,
  saveFolderName: isString,
  permission: isPermissionView,
  launchError: nullable(isCommandErrorView),
});
export const isSettingsShowTabEvent = exact<SettingsShowTabEvent>({
  tab: literal('general', 'shortcuts', 'editor', 'clipboard', 'about'),
});
export const isShortcutPressedEvent = exact<ShortcutPressedEvent>({
  id: literal(
    'captureArea',
    'captureFull',
    'recaptureLast',
    'captureText',
    'clipboardHistory',
    'openRecent',
    'pasteNextQueued',
  ),
});
export const isAppInfoView = exact<AppInfoView>({
  version: isString,
  platform: isPlatform,
  locale: isLocale,
  windowLabel: isString,
  license: nullable(isString),
  links: isBool,
});
export const isUpdaterView = exact<UpdaterView>({
  state: literal(
    'unconfigured',
    'idle',
    'checking',
    'available',
    'downloading',
    'ready',
    'manual-only',
    'check-failed',
    'signature-invalid',
    'install-failed',
  ),
  activity: nullable(literal('checking', 'downloading', 'installing')),
  installsOnQuit: isBool,
  version: nullable(isString),
  notes: nullable(isString),
  percent: nullable(intIn(0, 100)),
  problem: nullable(literal('offline', 'server', 'invalid', 'download', 'signature')),
  problemVersion: nullable(isString),
  lastCheck: nullable(isUint),
});
const historyStateShape: Shape<HistoryStateView> = {
  total: isUint,
  pinned: isUint,
  kept: isUint,
  oldCopy: isBool,
  readDenied: isBool,
};
export const isHistoryStateView = exact<HistoryStateView>(historyStateShape);
const isRange = exact<RangeView>({ min: isPositive, max: isPositive });
export const isClipboardOverview = exact<ClipboardOverview>({
  ...historyStateShape,
  horizontal: isRange,
  vertical: isRange,
});

const shelfFrameShape: Shape<ShelfFrameView> = {
  position: isShelfPosition,
  size: isPositive,
  min: isPositive,
  max: isPositive,
};
const isRowId = intIn(1, Number.MAX_SAFE_INTEGER);
const isShelfItem = exact<ShelfItem>({
  id: isUint,
  kind: literal('text', 'richText', 'link', 'image', 'screenshot', 'file', 'color', 'code'),
  sensitive: nullable(literal('card', 'iban', 'accessKey', 'token', 'privateKey', 'secret')),
  masked: isBool,
  tail: nullable(isString),
  preview: nullable(isString),
  title: nullable(isString),
  app: nullable(isString),
  usedAt: isUint,
  pinned: isBool,
  truncated: isBool,
  reduced: isBool,
  width: nullable(isUint),
  height: nullable(isUint),
  chars: nullable(isUint),
  bytes: nullable(isUint),
  fileCount: nullable(isUint),
  plain: isBool,
  section: nullable(isRowId),
});
export const isShelfSection = oneOf<ShelfSection>(
  literal<BuiltInSection>('all', 'pinned', 'screenshots', 'links', 'code'),
  exact<UserSection>({ user: isRowId }),
);
export const isShelfSections = arrayOf(
  exact<ShelfSectionView>({ id: isRowId, name: isString }),
  MAX_SECTIONS,
);
const isQueue = arrayOf(isRowId, MAX_QUEUED);
const shelfPageShape = {
  items: arrayOf(isShelfItem, MAX_SHELF_PAGE),
  total: isUint,
  next: nullable(exact<ShelfCursor>({ usedAt: isUint, id: isUint })),
};
export const isShelfPage = exact<ShelfPage>(shelfPageShape);
export const isShelfItemsView = exact<ShelfItemsView>({ ...shelfPageShape, queue: isQueue });
export const isShelfFrameView = exact<ShelfFrameView>(shelfFrameShape);
export const isShelfView = exact<ShelfView>({
  ...shelfFrameShape,
  generation: isUint,
  saving: isBool,
  savingAny: isBool,
  savingImages: isBool,
  maskSensitive: isBool,
  page: nullable(isShelfPage),
  sections: isShelfSections,
  queue: isQueue,
  hasQueueShortcut: isBool,
});
export const isHistoryTextEvent = exact<HistoryTextEvent>({ id: isUint });
export const isShelfShowEvent = exact<ShelfShowEvent>({ generation: isUint });
export const isShelfHideEvent = exact<ShelfHideEvent>({ generation: isUint, animate: isBool });
export const isShelfFileStatuses = arrayOf(
  exact<ShelfFileStatus>({ id: isUint, missing: isBool, bytes: nullable(isUint) }),
  MAX_FILE_STATUSES,
);
export const isPasteResult = oneOf<PasteResult>(
  exact<Extract<PasteResult, { kind: 'pasted' }>>({ kind: literal('pasted') }),
  exact<Extract<PasteResult, { kind: 'copied' }>>({
    kind: literal('copied'),
    cause: literal<PasteCause>('accessibility', 'secureInput', 'targetGone', 'elevated', 'failed'),
  }),
);
export const isShelfEditResult = exact<ShelfEditResult>({ kind: literal('opened', 'limit') });
export const isShelfRevealView = exact<ShelfRevealView>({ text: isString });

const isPreviewText = nullable(textUpTo(MAX_PREVIEW_CHARS));
export const isShelfPreview = exact<ShelfPreview>({
  item: isShelfItem,
  createdAt: isUint,
  text: isPreviewText,
  textCut: isBool,
  picture: nullable(
    exact<PicturePreview>({
      state: literal('reading', 'done', 'empty', 'failed', 'off', 'hidden'),
      text: isPreviewText,
    }),
  ),
});

export const eventGuards: { [E in EventName]: Guard<EventPayload[E]> } = {
  'capture:begin': isCaptureBeginEvent,
  'capture:reading': isCaptureReadingEvent,
  'capture:end': isCaptureEndEvent,
  'overlay:selection-claimed': isSelectionClaimedEvent,
  'quick-card:show': isQuickCardView,
  'quick-card:hide': isQuickCardHideEvent,
  'toast:show': isToastView,
  'toast:hide': isToastHideEvent,
  'settings:changed': isSettingsView,
  'permission:changed': isPermissionView,
  'editor:save-requested': isEditorSaveRequestedEvent,
  'editor:saved': isEditorSavedEvent,
  'tools:changed': isToolDefaults,
  'settings:show-tab': isSettingsShowTabEvent,
  'shortcut:pressed': isShortcutPressedEvent,
  'updater:changed': isUpdaterView,
  'history:changed': isHistoryStateView,
  'history:text': isHistoryTextEvent,
  'shelf:show': isShelfShowEvent,
  'shelf:hide': isShelfHideEvent,
  'shelf:moved': isShelfFrameView,
};

export const commandResultGuards: { [K in CommandName]: Guard<CommandResult[K]> } = {
  overlay_ready: isNull,
  overlay_painted: isNull,
  overlay_cancel: isNull,
  overlay_claim_selection: isNull,
  overlay_finish: isFinishOutcomeView,
  insert_image_pick: isRawBytes,
  remember_tool_state: isNull,
  quick_card_ready: isNull,
  quick_card_action: nullable(isQuickCardView),
  quick_card_hover: isNull,
  quick_card_layout: isNull,
  quick_card_hide: isNull,
  quick_card_drag: isNull,
  toast_action: isToastResultView,
  toast_dismiss: isNull,
  settings_get: isSettingsView,
  settings_update: isSettingsView,
  pick_save_folder: isSettingsView,
  permission_status: isPermissionView,
  request_screen_recording: isPermissionView,
  open_screen_recording_settings: isNull,
  onboarding_close: isNull,
  onboarding_restart: isNull,
  app_info: isAppInfoView,
  open_link: isNull,
  report_frontend_error: isNull,
  editor_open: isEditorView,
  editor_painted: isNull,
  editor_dirty: isNull,
  editor_export: isEditorExportView,
  editor_close: isNull,
  pin_open: isPinView,
  pin_drag_start: isNull,
  pin_zoom: isPinZoomView,
  pin_menu: isNull,
  pin_action: isNull,
  shortcut_recording: isNull,
  updater_state: isUpdaterView,
  updater_check: isUpdaterView,
  updater_download: isUpdaterView,
  updater_install: isNull,
  clipboard_overview: isClipboardOverview,
  clipboard_clear: isClipboardOverview,
  running_apps: isRunningApps,
  pick_excluded_app: isSettingsView,
  open_pasteboard_settings: isNull,
  shelf_ready: nullable(isShelfView),
  shelf_close: isNull,
  shelf_open_settings: isNull,
  shelf_painted: isNull,
  shelf_hidden: isNull,
  shelf_items: isShelfItemsView,
  shelf_file_status: isShelfFileStatuses,
  shelf_paste: isPasteResult,
  shelf_pin: isNull,
  shelf_delete: isNull,
  shelf_reveal: isShelfRevealView,
  shelf_preview: isShelfPreview,
  shelf_preview_frame: isShelfFrameView,
  shelf_copy_text: isNull,
  shelf_edit: isShelfEditResult,
  shelf_resize: isShelfFrameView,
  shelf_set_position: isShelfFrameView,
  shelf_section_create: isShelfSections,
  shelf_section_rename: isShelfSections,
  shelf_section_delete: isShelfSections,
  shelf_section_move: isShelfSections,
  shelf_set_section: isNull,
  shelf_queue_toggle: isQueue,
  shelf_queue_clear: isQueue,
  shelf_queue_paste: nullable(isPasteResult),
};
