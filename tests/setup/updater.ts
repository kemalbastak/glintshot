import type { AppInfoView, UpdaterView } from '../../src/ipc/types';

export function updaterView(over: Partial<UpdaterView> = {}): UpdaterView {
  return {
    state: 'idle',
    activity: null,
    installsOnQuit: false,
    version: null,
    notes: null,
    percent: null,
    problem: null,
    problemVersion: null,
    lastCheck: null,
    ...over,
  };
}

export function appInfo(over: Partial<AppInfoView> = {}): AppInfoView {
  return {
    version: '0.2.0',
    platform: 'macos',
    locale: 'en',
    windowLabel: 'settings',
    license: null,
    links: false,
    ...over,
  };
}
