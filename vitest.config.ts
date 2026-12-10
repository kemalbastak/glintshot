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
          passWithNoTests: true,
          browser: {
            enabled: true,
            headless: true,
            provider: playwright(),
            instances: [{ browser: 'webkit' }],
          },
        },
      },
    ],
  },
});
