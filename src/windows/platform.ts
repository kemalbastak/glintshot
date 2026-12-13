import { inject, type InjectionKey, type Plugin } from 'vue';
import type { Platform } from '../ipc/types';

const platformKey: InjectionKey<Platform> = Symbol('platform');

export function providePlatform(platform: Platform): Plugin {
  return (app) => void app.provide(platformKey, platform);
}

export function usePlatform(): Platform {
  const platform = inject(platformKey, null);
  if (platform === null) throw new Error('no platform was provided to this window');
  return platform;
}
