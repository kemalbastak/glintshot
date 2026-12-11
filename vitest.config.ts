import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vitest/config';
import vue from '@vitejs/plugin-vue';
import { playwright } from '@vitest/browser-playwright';

const root = fileURLToPath(new URL('.', import.meta.url));

export default defineConfig({
  plugins: [vue()],
  test: {
    passWithNoTests: true,
    coverage: {
      provider: 'v8',
      include: ['src/annotation/**'],
      thresholds: { lines: 80 },
    },
    projects: [
      {
        extends: true,
        root,
        test: {
          name: 'unit',
          environment: 'happy-dom',
          include: ['tests/unit/**/*.test.ts', 'tests/config/**/*.test.ts'],
          setupFiles: ['tests/setup/unit.ts'],
          passWithNoTests: true,
        },
      },
      {
        extends: true,
        root,
        test: {
          name: 'canvas',
          include: ['tests/canvas/**/*.test.ts'],
          setupFiles: ['tests/setup/canvas.ts'],
          passWithNoTests: true,
          testTimeout: 60_000,
          browser: {
            enabled: true,
            headless: true,
            provider: playwright({ contextOptions: { deviceScaleFactor: 2 } }),
            instances: [{ browser: 'webkit' }],
          },
        },
      },
    ],
  },
});
