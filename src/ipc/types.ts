export type Platform = 'macos' | 'windows';
export type ToolId =
  | 'rect'
  | 'ellipse'
  | 'line'
  | 'arrow'
  | 'pen'
  | 'highlighter'
  | 'mosaic'
  | 'text'
  | 'step'
  | 'select'
  | 'image'
  | 'crop';
export type LastToolId = Exclude<ToolId, 'image' | 'crop'>;

export type ErrorCode =
  | 'invalid-input'
  | 'not-found'
  | 'capture-inactive'
  | 'permission-denied'
  | 'capture-failed'
  | 'too-large'
  | 'display-changed'
  | 'clipboard-failed'
  | 'clipboard-busy'
  | 'save-failed'
  | 'save-folder-invalid'
  | 'settings-invalid'
  | 'autostart-failed'
  | 'dialog-cancelled'
  | 'unsupported'
  | 'image-invalid'
  | 'save-target-invalid'
  | 'limit-reached'
  | 'drag-failed'
  | 'shortcut-needs-modifier'
  | 'shortcut-duplicate'
  | 'shortcut-reserved'
  | 'shortcut-in-use'
  | 'tool-key-invalid'
  | 'tool-key-duplicate'
  | 'updater-busy'
  | 'updater-unconfigured'
  | 'history-failed'
  | 'internal';
export interface CommandErrorView {
  code: ErrorCode;
  messageKey: string;
  params: Record<string, string>;
}
export interface LogicalRectView {
  x: number;
  y: number;
  width: number;
  height: number;
}
export interface MonitorView {
  id: number;
  logical: LogicalRectView;
  physicalWidth: number;
  physicalHeight: number;
  scale: number;
}
export interface FrameMetaView {
  width: number;
  height: number;
  encoding: 'rgba8' | 'png';
}
export interface ToolDefaultsView {
  tool: LastToolId | null;
  color: string;
  stroke: number;
  fontSizePt: number;
  mosaicIntensity: number;
  mosaicMode: MosaicMode;
  arrowStyle: ArrowStyle;
  toolKeys: Record<ToolId, string>;
  rememberLastTool: boolean;
  saveRetina2x: boolean;
}
export type CaptureIntent = 'capture' | 'text';
export interface PixelRectView {
  x: number;
  y: number;
  width: number;
  height: number;
}
export interface WindowRectView extends PixelRectView {
  id: number;
}
export interface CaptureBeginEvent {
  captureId: number;
  monitor: MonitorView;
  frame: FrameMetaView;
  tools: ToolDefaultsView;
  platform: Platform;
  cursorHere: boolean;
  intent: CaptureIntent;
  windows: WindowRectView[];
}
export type CloseReasonView =
  'finished' | 'cancelled' | 'displayChanged' | 'failed' | 'paintTimeout' | 'read-timeout';
export interface CaptureEndEvent {
  captureId: number;
  reason: CloseReasonView;
}
export interface CaptureReadingEvent {
  captureId: number;
}
export interface SelectionClaimedEvent {
  captureId: number;
  monitorId: number;
}
export type FinishAction = 'done' | 'copy' | 'save' | 'pin' | 'ocr';
export type FinishSource = 'area' | 'window';
export interface FinishMetaView {
  capture: number;
  monitor: number;
  width: number;
  height: number;
  action: FinishAction;
  rect: PixelRectView;
  source: FinishSource;
}
export type TextStatus =
  | 'copied'
  | 'no-text'
  | 'too-large'
  | 'no-engine'
  | 'busy'
  | 'failed'
  | 'clipboard-failed'
  | 'timed-out'
  | 'cancelled';
export type FinishOutcomeView =
  { kind: 'shot'; shotId: number } | { kind: 'text'; status: TextStatus; chars: number };
export interface EditorView {
  editorId: number;
  shotId: number;
  width: number;
  height: number;
  scale: number;
  title: string;
  tools: ToolDefaultsView;
  platform: Platform;
}
export type EditorExportView =
  { kind: 'copied' } | { kind: 'saved'; fileName: string; clean: boolean; close: boolean };
export type EditorExportAction = 'copy' | 'save' | 'saveAs';
export interface EditorExportMetaView {
  width: number;
  height: number;
  scale: number;
  revision: number;
  action: EditorExportAction;
  thenClose: boolean;
}
export interface EditorSaveRequestedEvent {
  thenClose: boolean;
}
export interface EditorSavedEvent {
  revision: number;
  fileName: string;
  clean: boolean;
  close: boolean;
}
export interface PinView {
  shotId: number;
  logicalWidth: number;
  logicalHeight: number;
  scale: number;
  minScale: number;
  maxScale: number;
  title: string;
}
export interface PinZoomView {
  scale: number;
}
export type PinAction = 'copy' | 'save' | 'edit' | 'close';
export interface ToolStateView {
  tool: LastToolId | null;
  color: string;
  stroke: number;
}
export type CardStatusView =
  { kind: 'copied' } | { kind: 'saved'; fileName: string } | { kind: 'plain' };
export interface QuickCardView {
  shotId: number;
  width: number;
  height: number;
  status: CardStatusView;
}
export type ToastKey =
  | 'toast.captureFailed'
  | 'toast.displayChanged'
  | 'toast.tooLarge'
  | 'toast.clipboardFailed'
  | 'toast.saveFailed'
  | 'toast.saveFolderFallback'
  | 'toast.settingsReset'
  | 'toast.imageInvalid'
  | 'toast.tooManyEditors'
  | 'toast.tooManyPins'
  | 'toast.textCopied'
  | 'toast.noTextFound'
  | 'toast.ocrTooLarge'
  | 'toast.ocrTimeout'
  | 'toast.ocrNoEngine'
  | 'toast.ocrBusy'
  | 'toast.ocrFailed'
  | 'toast.copiedPressPaste'
  | 'toast.pasteTruncated'
  | 'toast.historyLowDisk'
  | 'toast.historyImagesFull'
  | 'toast.historyReset'
  | 'toast.historyNewer'
  | 'error.generic';
export type ToastActionView =
  | { id: 'chooseFolder'; labelKey: 'toast.action.chooseFolder' }
  | { id: 'openAccessibility'; labelKey: 'toast.action.openAccessibility' };
export type ToastActionId = ToastActionView['id'];
export interface ToastView {
  id: number;
  key: ToastKey;
  params: Record<string, string>;
  action: null | ToastActionView;
}
export type ToastResultView =
  { kind: 'saved'; fileName: string } | { kind: 'cancelled' } | { kind: 'opened' };
export interface PermissionView {
  screenRecording: 'granted' | 'notGranted' | 'notRequired';
  requestedThisSession: boolean;
}
export interface SettingsView {
  settings: SettingsJsonV1;
  resolvedLocale: 'en' | 'tr';
  systemLanguageName: string;
  saveFolderParent: string;
  saveFolderName: string;
  permission: PermissionView;
  launchError: CommandErrorView | null;
}
export type SaveFormat = 'png' | 'jpg' | 'webp';
export type LanguageChoice = 'system' | 'en' | 'tr';
export type SettingsPatchView =
  | { op: 'setCopyToClipboard'; value: boolean }
  | { op: 'setShowQuickCard'; value: boolean }
  | { op: 'setPlaySound'; value: boolean }
  | { op: 'setShutterEffect'; value: boolean }
  | { op: 'setFormat'; value: SaveFormat }
  | { op: 'setFilenamePattern'; value: string }
  | { op: 'setLanguage'; value: LanguageChoice }
  | { op: 'setLaunchAtLogin'; value: boolean }
  | {
      op: 'setShortcut';
      value: { id: ShortcutName; accelerator: string | null; acceptReserved: boolean };
    }
  | { op: 'setToolKey'; value: { tool: ToolShortcutName; key: string } }
  | { op: 'resetShortcuts' }
  | { op: 'restoreShortcuts'; value: SettingsJsonV1['shortcuts'] }
  | { op: 'setDefaultColor'; value: string }
  | { op: 'setStrokeWidth'; value: number }
  | { op: 'setFontSize'; value: FontSizePt }
  | { op: 'setArrowStyle'; value: ArrowStyle }
  | { op: 'setMosaicMode'; value: MosaicMode }
  | { op: 'setMosaicIntensity'; value: number }
  | { op: 'setRememberLastTool'; value: boolean }
  | { op: 'setCloseAfterSave'; value: boolean }
  | { op: 'setSaveRetina2x'; value: boolean }
  | { op: 'setAutoCheck'; value: boolean }
  | { op: 'setAutoDownload'; value: boolean }
  | { op: 'setClipboardEnabled'; value: boolean }
  | { op: 'setRetentionDays'; value: number | null }
  | { op: 'setShelfPosition'; value: ShelfPosition }
  | { op: 'setShelfHeight'; value: number }
  | { op: 'setShelfWidth'; value: number }
  | { op: 'setClipboardType'; value: { kind: ClipboardTypeKey; on: boolean } }
  | { op: 'setOcrImages'; value: boolean }
  | { op: 'setCopySound'; value: boolean }
  | { op: 'setMaskSensitive'; value: boolean }
  | { op: 'setSkipPasswordManagers'; value: boolean }
  | { op: 'addExcludedApp'; value: AppRefView }
  | { op: 'removeExcludedApp'; value: { id: string } };
export type ClipboardTypeKey = 'text' | 'image' | 'link' | 'file' | 'color';
export interface AppRefView {
  id: string;
  name: string;
}
export type FontSizePt = 14 | 18 | 24 | 32;
export type SettingsTab = 'general' | 'shortcuts' | 'editor' | 'clipboard' | 'about';
export interface SettingsShowTabEvent {
  tab: SettingsTab;
}
export interface ShortcutPressedEvent {
  id: ShortcutName;
}
export interface AppInfoView {
  version: string;
  platform: Platform;
  locale: 'en' | 'tr';
  windowLabel: string;
  license: string | null;
  links: boolean;
}
export type LinkId = 'source' | 'issues' | 'translate' | 'release';
export type UpdaterStateName =
  | 'unconfigured'
  | 'idle'
  | 'checking'
  | 'available'
  | 'downloading'
  | 'ready'
  | 'manual-only'
  | 'check-failed'
  | 'signature-invalid'
  | 'install-failed';
export type UpdaterActivity = 'checking' | 'downloading' | 'installing';
export type UpdaterProblem = 'offline' | 'server' | 'invalid' | 'download' | 'signature';
export interface UpdaterView {
  state: UpdaterStateName;
  activity: UpdaterActivity | null;
  installsOnQuit: boolean;
  version: string | null;
  notes: string | null;
  percent: number | null;
  problem: UpdaterProblem | null;
  problemVersion: string | null;
  lastCheck: number | null;
}
export type FrontendContext =
  'overlay' | 'quick-card' | 'settings' | 'onboarding' | 'editor' | 'pin' | 'shelf';
export interface QuickCardHideEvent {
  shotId: number;
}
export interface ToastHideEvent {
  id: number;
}

export interface ShortcutPairJson {
  mac: string | null;
  win: string | null;
}
export type ShortcutName =
  | 'captureArea'
  | 'captureFull'
  | 'recaptureLast'
  | 'captureText'
  | 'clipboardHistory'
  | 'openRecent'
  | 'pasteNextQueued';
export type ToolShortcutName =
  | 'arrow'
  | 'rect'
  | 'ellipse'
  | 'line'
  | 'pen'
  | 'text'
  | 'mosaic'
  | 'highlight'
  | 'step'
  | 'crop'
  | 'select'
  | 'image';
export type ArrowStyle = 'straight' | 'curved' | 'double';
export type MosaicMode = 'pixelate' | 'blur' | 'solid';
export type ShelfPosition = 'bottom' | 'top' | 'left' | 'right';
export interface SettingsJsonV1 {
  version: number;
  general: {
    language: string;
    launchAtLogin: boolean;
    afterCapture: {
      copyToClipboard: boolean;
      showQuickCard: boolean;
      playSound: boolean;
      shutterEffect: boolean;
    };
    save: { folder: string; format: SaveFormat; filenamePattern: string };
  };
  shortcuts: Record<ShortcutName, ShortcutPairJson> & { tools: Record<ToolShortcutName, string> };
  editor: {
    defaultColor: string;
    strokeWidth: number;
    fontSizePt: number;
    arrowStyle: ArrowStyle;
    mosaic: { mode: MosaicMode; intensity: number };
    rememberLastTool: boolean;
    closeAfterSave: boolean;
    saveRetina2x: boolean;
  };
  clipboard: {
    enabled: boolean;
    retentionDays: number | null;
    shelf: { position: ShelfPosition; horizontalHeight: number; verticalWidth: number };
    types: Record<ClipboardTypeKey, boolean>;
    ocrImages: boolean;
    copySound: boolean;
    maskSensitive: boolean;
    skipPasswordManagers: boolean;
    excludedApps: AppRefView[];
  };
  updates: { autoCheck: boolean; autoDownload: boolean };
}

export interface HistoryStateView {
  total: number;
  pinned: number;
  kept: number;
  oldCopy: boolean;
  readDenied: boolean;
}
export interface RangeView {
  min: number;
  max: number;
}
export interface ClipboardOverview extends HistoryStateView {
  horizontal: RangeView;
  vertical: RangeView;
}

export type ShelfItemKind =
  'text' | 'richText' | 'link' | 'image' | 'screenshot' | 'file' | 'color' | 'code';
export type SensitiveName = 'card' | 'iban' | 'accessKey' | 'token' | 'privateKey' | 'secret';
export interface ShelfItem {
  id: number;
  kind: ShelfItemKind;
  sensitive: SensitiveName | null;
  masked: boolean;
  tail: string | null;
  preview: string | null;
  title: string | null;
  app: string | null;
  usedAt: number;
  pinned: boolean;
  truncated: boolean;
  reduced: boolean;
  width: number | null;
  height: number | null;
  chars: number | null;
  bytes: number | null;
  fileCount: number | null;
  plain: boolean;
  section: number | null;
}
export interface ShelfSectionView {
  id: number;
  name: string;
}
export interface ShelfCursor {
  usedAt: number;
  id: number;
}
export interface ShelfPage {
  items: ShelfItem[];
  total: number;
  next: ShelfCursor | null;
}
export interface ShelfItemsView extends ShelfPage {
  queue: number[];
}
export interface ShelfFrameView {
  position: ShelfPosition;
  size: number;
  min: number;
  max: number;
}
export interface ShelfView extends ShelfFrameView {
  generation: number;
  saving: boolean;
  savingAny: boolean;
  savingImages: boolean;
  maskSensitive: boolean;
  page: ShelfPage | null;
  sections: ShelfSectionView[];
  queue: number[];
  hasQueueShortcut: boolean;
}
export type ShelfSettingsTab = Extract<SettingsTab, 'clipboard' | 'shortcuts'>;
export interface HistoryTextEvent {
  id: number;
}
export interface ShelfShowEvent {
  generation: number;
}
export interface ShelfHideEvent {
  generation: number;
  animate: boolean;
}
export type BuiltInSection = 'all' | 'pinned' | 'screenshots' | 'links' | 'code';
export interface UserSection {
  user: number;
}
export type ShelfSection = BuiltInSection | UserSection;
export interface ShelfQuery {
  section: ShelfSection;
  text: string;
  after: ShelfCursor | null;
  limit: number;
}
export interface ShelfFileStatus {
  id: number;
  missing: boolean;
  bytes: number | null;
}
export type PasteCause = 'accessibility' | 'secureInput' | 'targetGone' | 'elevated' | 'failed';
export type PasteResult = { kind: 'pasted' } | { kind: 'copied'; cause: PasteCause };
export interface ShelfEditResult {
  kind: 'opened' | 'limit';
}
export interface ShelfRevealView {
  text: string;
}
export type PictureState = 'reading' | 'done' | 'empty' | 'failed' | 'off' | 'hidden';
export interface PicturePreview {
  state: PictureState;
  text: string | null;
}
export interface ShelfPreview {
  item: ShelfItem;
  createdAt: number;
  text: string | null;
  textCut: boolean;
  picture: PicturePreview | null;
}

type NoArgs = Record<string, never>;

export interface CommandSpec {
  overlay_ready: { args: { monitorId: number }; result: null };
  overlay_painted: { args: { captureId: number; monitorId: number }; result: null };
  overlay_cancel: { args: { captureId: number }; result: null };
  overlay_claim_selection: { args: { captureId: number; monitorId: number }; result: null };
  overlay_finish: { args: never; result: FinishOutcomeView };
  insert_image_pick: { args: NoArgs; result: ArrayBuffer };
  remember_tool_state: { args: { toolState: ToolStateView }; result: null };
  quick_card_ready: { args: NoArgs; result: null };
  quick_card_action: {
    args: { shotId: number; action: 'save' | 'copy' | 'close' | 'edit' | 'pin' };
    result: QuickCardView | null;
  };
  quick_card_hover: { args: { shotId: number; hovering: boolean }; result: null };
  quick_card_layout: { args: { width: number; height: number }; result: null };
  quick_card_hide: { args: NoArgs; result: null };
  quick_card_drag: { args: { shotId: number; x: number; y: number }; result: null };
  toast_action: { args: { toastId: number; action: ToastActionId }; result: ToastResultView };
  toast_dismiss: { args: { toastId: number }; result: null };
  settings_get: { args: NoArgs; result: SettingsView };
  settings_update: { args: { patch: SettingsPatchView }; result: SettingsView };
  pick_save_folder: { args: NoArgs; result: SettingsView };
  permission_status: { args: NoArgs; result: PermissionView };
  request_screen_recording: { args: NoArgs; result: PermissionView };
  open_screen_recording_settings: { args: NoArgs; result: null };
  onboarding_close: { args: NoArgs; result: null };
  onboarding_restart: { args: NoArgs; result: null };
  app_info: { args: NoArgs; result: AppInfoView };
  open_link: { args: { id: LinkId }; result: null };
  report_frontend_error: { args: { code: string; where: FrontendContext }; result: null };
  editor_open: { args: NoArgs; result: EditorView };
  editor_painted: { args: NoArgs; result: null };
  editor_dirty: { args: { revision: number; dirty: boolean }; result: null };
  editor_export: { args: never; result: EditorExportView };
  editor_close: { args: NoArgs; result: null };
  pin_open: { args: NoArgs; result: PinView };
  pin_drag_start: { args: NoArgs; result: null };
  pin_zoom: { args: { scale: number; anchorX: number; anchorY: number }; result: PinZoomView };
  pin_menu: { args: NoArgs; result: null };
  pin_action: { args: { action: PinAction }; result: null };
  shortcut_recording: { args: { active: boolean }; result: null };
  updater_state: { args: NoArgs; result: UpdaterView };
  updater_check: { args: NoArgs; result: UpdaterView };
  updater_download: { args: NoArgs; result: UpdaterView };
  updater_install: { args: NoArgs; result: null };
  clipboard_overview: { args: NoArgs; result: ClipboardOverview };
  clipboard_clear: { args: { keepPinned: boolean }; result: ClipboardOverview };
  running_apps: { args: NoArgs; result: AppRefView[] };
  pick_excluded_app: { args: NoArgs; result: SettingsView };
  open_pasteboard_settings: { args: NoArgs; result: null };
  shelf_ready: { args: NoArgs; result: ShelfView | null };
  shelf_close: { args: NoArgs; result: null };
  shelf_open_settings: { args: { tab: ShelfSettingsTab }; result: null };
  shelf_painted: { args: { generation: number }; result: null };
  shelf_hidden: { args: { generation: number }; result: null };
  shelf_items: { args: { query: ShelfQuery }; result: ShelfItemsView };
  shelf_file_status: { args: { ids: number[] }; result: ShelfFileStatus[] };
  shelf_paste: { args: { id: number; plain: boolean }; result: PasteResult };
  shelf_pin: { args: { id: number; pinned: boolean }; result: null };
  shelf_delete: { args: { id: number }; result: null };
  shelf_reveal: { args: { id: number }; result: ShelfRevealView };
  shelf_preview: { args: { id: number }; result: ShelfPreview };
  shelf_preview_frame: { args: { open: boolean }; result: ShelfFrameView };
  shelf_copy_text: { args: { id: number }; result: null };
  shelf_edit: { args: { id: number }; result: ShelfEditResult };
  shelf_resize: { args: { size: number; commit: boolean }; result: ShelfFrameView };
  shelf_set_position: { args: { position: ShelfPosition }; result: ShelfFrameView };
  shelf_section_create: { args: { name: string }; result: ShelfSectionView[] };
  shelf_section_rename: { args: { id: number; name: string }; result: ShelfSectionView[] };
  shelf_section_delete: { args: { id: number }; result: ShelfSectionView[] };
  shelf_section_move: { args: { id: number; index: number }; result: ShelfSectionView[] };
  shelf_set_section: { args: { id: number; section: number | null }; result: null };
  shelf_queue_toggle: { args: { id: number }; result: number[] };
  shelf_queue_clear: { args: NoArgs; result: number[] };
  shelf_queue_paste: { args: NoArgs; result: PasteResult | null };
}
export type CommandName = keyof CommandSpec;
export type CommandArgs = { [K in CommandName]: CommandSpec[K]['args'] };
export type CommandResult = { [K in CommandName]: CommandSpec[K]['result'] };

export interface EventSpec {
  'capture:begin': CaptureBeginEvent;
  'capture:reading': CaptureReadingEvent;
  'capture:end': CaptureEndEvent;
  'overlay:selection-claimed': SelectionClaimedEvent;
  'quick-card:show': QuickCardView;
  'quick-card:hide': QuickCardHideEvent;
  'toast:show': ToastView;
  'toast:hide': ToastHideEvent;
  'settings:changed': SettingsView;
  'permission:changed': PermissionView;
  'editor:save-requested': EditorSaveRequestedEvent;
  'editor:saved': EditorSavedEvent;
  'tools:changed': ToolDefaultsView;
  'settings:show-tab': SettingsShowTabEvent;
  'shortcut:pressed': ShortcutPressedEvent;
  'updater:changed': UpdaterView;
  'history:changed': HistoryStateView;
  'history:text': HistoryTextEvent;
  'shelf:show': ShelfShowEvent;
  'shelf:hide': ShelfHideEvent;
  'shelf:moved': ShelfFrameView;
}
export type EventName = keyof EventSpec;
export type EventPayload = EventSpec;
