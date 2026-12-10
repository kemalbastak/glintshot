import { readdirSync, existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';
import { defineConfig } from 'vite';
import vue from '@vitejs/plugin-vue';

const srcRoot = fileURLToPath(new URL('./src', import.meta.url));
const windowsDir = resolve(srcRoot, 'windows');

function discoverInputs(): Record<string, string> {
  const inputs: Record<string, string> = {};
  if (!existsSync(windowsDir)) return inputs;
  for (const entry of readdirSync(windowsDir, { withFileTypes: true })) {
    const html = resolve(windowsDir, entry.name, 'index.html');
    if (entry.isDirectory() && existsSync(html)) inputs[entry.name] = html;
  }
  return inputs;
}

export default defineConfig({
  root: srcRoot,
  base: './',
  plugins: [vue()],
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: {
    outDir: '../dist',
    emptyOutDir: true,
    rollupOptions: { input: discoverInputs() },
  },
});
