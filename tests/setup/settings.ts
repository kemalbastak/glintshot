import type { ClipboardOverview, SettingsJsonV1, SettingsView } from '../../src/ipc/types';

type General = SettingsJsonV1['general'];
type Shortcuts = SettingsJsonV1['shortcuts'];
type Editor = SettingsJsonV1['editor'];
type Clipboard = SettingsJsonV1['clipboard'];
type Updates = SettingsJsonV1['updates'];
interface Changes {
  general?: Partial<General>;
  shortcuts?: Partial<Shortcuts>;
  editor?: Partial<Editor>;
  clipboard?: Partial<Clipboard>;
  updates?: Partial<Updates>;
}

const unbound = { mac: null, win: null };

function settingsJson({ general, shortcuts, editor, clipboard, updates }: Changes): SettingsJsonV1 {
  return {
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
        folder: '/Users/someone/Pictures/Glintshot',
        format: 'png',
        filenamePattern: 'Glintshot {date} {time}',
      },
      ...general,
    },
    shortcuts: {
      captureArea: { mac: 'Cmd+Shift+D', win: null },
      captureFull: unbound,
      recaptureLast: unbound,
      captureText: unbound,
      clipboardHistory: unbound,
      openRecent: unbound,
      pasteNextQueued: unbound,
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
      ...shortcuts,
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
      ...editor,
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
      excludedApps: [],
      ...clipboard,
    },
    updates: { autoCheck: true, autoDownload: true, ...updates },
  };
}

export function settingsView(
  over: Partial<Omit<SettingsView, 'settings'>> & Changes = {},
): SettingsView {
  const { general, shortcuts, editor, clipboard, updates, ...view } = over;
  return {
    settings: settingsJson({ general, shortcuts, editor, clipboard, updates }),
    resolvedLocale: 'en',
    systemLanguageName: 'English',
    saveFolderParent: '~/Pictures/',
    saveFolderName: 'Glintshot',
    permission: { screenRecording: 'granted', requestedThisSession: false },
    launchError: null,
    ...view,
  };
}

export const clipboardOverview = (over: Partial<ClipboardOverview> = {}): ClipboardOverview => ({
  total: 12,
  pinned: 2,
  kept: 2,
  oldCopy: false,
  readDenied: false,
  horizontal: { min: 220, max: 640 },
  vertical: { min: 300, max: 860 },
  ...over,
});
