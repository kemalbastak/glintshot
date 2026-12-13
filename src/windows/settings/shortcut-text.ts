import { useI18n } from 'vue-i18n';
import { heldLabel, type HeldKeys } from '../../i18n/shortcuts';
import type { CommandErrorView, ShortcutName, ToolShortcutName } from '../../ipc/types';
import { usePlatform } from '../platform';
import type { RecorderState } from './recorder';

const SHORTCUT_KEYS = {
  captureArea: 'tray.captureArea',
  captureWindow: 'tray.captureWindow',
  captureFull: 'tray.captureFull',
  recaptureLast: 'tray.recaptureLast',
  captureText: 'shortcuts.captureText',
  clipboardHistory: 'tray.clipboardHistory',
  openRecent: 'shortcuts.openRecent',
  pasteNextQueued: 'shortcuts.pasteNextQueued',
} as const satisfies Record<ShortcutName, string>;

const TOOL_LABELS = {
  arrow: 'tool.arrow',
  rect: 'tool.rect',
  ellipse: 'tool.ellipse',
  line: 'tool.line',
  pen: 'tool.pen',
  text: 'tool.text',
  mosaic: 'tool.mosaic',
  highlight: 'tool.highlighter',
  step: 'tool.step',
  crop: 'tool.crop',
  select: 'tool.select',
  image: 'tool.image',
} as const satisfies Record<ToolShortcutName, string>;

const AVAILABLE_FROM: Partial<Record<ShortcutName, string>> = {
  captureText: '0.3',
  clipboardHistory: '0.4',
  pasteNextQueued: '0.4',
};

const META: HeldKeys = { meta: true, ctrl: false, alt: false, shift: false };

export const SHORTCUT_ROWS = Object.keys(SHORTCUT_KEYS) as ShortcutName[];
export const TOOL_ROWS = Object.keys(TOOL_LABELS) as ToolShortcutName[];

const isShortcut = (name: string | undefined): name is ShortcutName =>
  name !== undefined && Object.hasOwn(SHORTCUT_KEYS, name);
const isTool = (name: string | undefined): name is ToolShortcutName =>
  name !== undefined && Object.hasOwn(TOOL_LABELS, name);

export function useShortcutText() {
  const { t } = useI18n();
  const platform = usePlatform();

  const shortcutName = (id: ShortcutName): string => t(SHORTCUT_KEYS[id]);
  const toolName = (tool: ToolShortcutName): string => t(TOOL_LABELS[tool]);

  function note(id: ShortcutName): string | undefined {
    const version = AVAILABLE_FROM[id];
    if (version !== undefined) return t('shortcuts.activeIn', { version });
    return id === 'openRecent' ? t('shortcuts.notActive') : undefined;
  }

  function commandErrorText({ messageKey, params }: CommandErrorView): string {
    const { id, tool } = params;
    const named = {
      ...params,
      meta: heldLabel(META, platform),
      ...(isShortcut(id) && { name: shortcutName(id) }),
      ...(isTool(tool) && { name: toolName(tool) }),
    };
    return t(messageKey, named);
  }

  const errorText = (state: RecorderState): string | undefined =>
    state.kind === 'error' ? commandErrorText(state) : undefined;

  return { shortcutName, toolName, note, commandErrorText, errorText };
}
