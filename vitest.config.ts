import { fileURLToPath } from 'node:url';
import { configDefaults, defineConfig } from 'vitest/config';
import vue from '@vitejs/plugin-vue';
import { defineBrowserCommand, playwright } from '@vitest/browser-playwright';
import { perfMode } from './tests/setup/perf';

const root = fileURLToPath(new URL('.', import.meta.url));
const reduceMotion = defineBrowserCommand<[isReduced: boolean]>(({ page }, isReduced) =>
  page.emulateMedia({ reducedMotion: isReduced ? 'reduce' : 'no-preference' }),
);
const realLayoutUnitTest = 'tests/unit/i18n/pseudo-locale.test.ts';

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
          exclude: [...configDefaults.exclude, realLayoutUnitTest],
          setupFiles: ['tests/setup/unit.ts'],
          passWithNoTests: true,
        },
      },
      {
        extends: true,
        root,
        test: {
          name: 'canvas',
          include: ['tests/canvas/**/*.test.ts', realLayoutUnitTest],
          setupFiles: ['tests/setup/canvas.ts'],
          passWithNoTests: true,
          testTimeout: 60_000,
          env: { GLINTSHOT_PERF: perfMode(process.env) },
          browser: {
            enabled: true,
            headless: true,
            commands: { reduceMotion },
            provider: playwright({ contextOptions: { deviceScaleFactor: 2 } }),
            instances: [{ browser: 'webkit' }],
          },
        },
      },
    ],
  },
});
