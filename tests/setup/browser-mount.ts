import { createApp, type App, type Component, type Plugin } from 'vue';
import { afterEach } from 'vitest';

const mounted: App[] = [];

afterEach(() => {
  for (const app of mounted.splice(0)) app.unmount();
});

export function mountInBrowser(
  component: Component,
  props: Record<string, unknown>,
  plugins: readonly Plugin[],
  parent: HTMLElement = document.body,
): HTMLElement {
  const host = document.createElement('div');
  parent.append(host);
  const app = createApp(component, props);
  for (const plugin of plugins) app.use(plugin);
  app.mount(host);
  mounted.push(app);
  return host;
}
