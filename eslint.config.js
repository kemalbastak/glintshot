import js from '@eslint/js';
import tseslint from 'typescript-eslint';
import pluginVue from 'eslint-plugin-vue';
import vueParser from 'vue-eslint-parser';
import prettier from 'eslint-config-prettier';
import globals from 'globals';

const caseCallOnNonLiteral = (name) => ({
  selector: `CallExpression[callee.property.name='${name}']:not([callee.object.type='Literal']):not([callee.object.type='TemplateLiteral'])`,
  message: `${name}() on a non-literal is locale-sensitive in intent; use an explicit locale-independent helper.`,
});

const caseRules = [caseCallOnNonLiteral('toLowerCase'), caseCallOnNonLiteral('toUpperCase')];

const filterNames = '/^(filters?|(webkit)?backdropFilter|(-webkit-)?backdrop-filter)$/i';
const filterRules = [
  "MemberExpression[object.name='Konva'][property.name='Filters']",
  'ImportDeclaration[source.value=/konva.*filters/]',
  "CallExpression[callee.property.name='filters']",
  `AssignmentExpression[left.property.name=${filterNames}]`,
  `CallExpression[callee.property.name='setProperty'][arguments.0.value=${filterNames}]`,
  `Property[key.name=${filterNames}]`,
  `Property[key.value=${filterNames}]`,
].map((selector) => ({
  selector,
  message: 'A filter keeps the original pixels under a mosaic; paint it with composeBase.',
}));

export default tseslint.config(
  {
    ignores: [
      'dist/**',
      'target/**',
      'node_modules/**',
      'coverage/**',
      '.agent-docs/**',
      'src-tauri/gen/**',
      'src-tauri/icons/**',
      'tests/config/fixtures/**',
    ],
  },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  ...pluginVue.configs['flat/recommended'],
  {
    files: ['**/*.vue'],
    languageOptions: {
      parser: vueParser,
      parserOptions: { parser: tseslint.parser, sourceType: 'module' },
    },
  },
  {
    files: ['src/**/*.{ts,vue}', 'tests/**/*.ts', '*.ts'],
    languageOptions: { globals: { ...globals.browser } },
  },
  {
    files: ['scripts/**/*.mjs', 'e2e/**/*.mjs', '*.js', '*.ts', 'tests/config/**/*.ts'],
    languageOptions: { globals: { ...globals.node } },
  },
  {
    rules: {
      'vue/no-v-html': 'error',
      'no-restricted-syntax': ['error', ...caseRules],
    },
  },
  {
    files: ['src/annotation/**', 'src/windows/**', 'tests/config/fixtures/planted-filter.ts'],
    rules: {
      'no-restricted-syntax': ['error', ...caseRules, ...filterRules],
    },
  },
  {
    files: ['src/components/**/*.vue'],
    rules: {
      'vue/multi-word-component-names': [
        'error',
        { ignores: ['Button', 'Icon', 'Segmented', 'Select', 'Toast', 'Toggle'] },
      ],
    },
  },
  {
    files: ['src/annotation/**'],
    rules: {
      'no-restricted-imports': [
        'error',
        {
          patterns: [
            { group: ['vue', 'vue/*'], message: 'The annotation engine is framework-free.' },
            { group: ['pinia', 'pinia/*'], message: 'The annotation engine is framework-free.' },
            {
              group: ['vue-i18n', 'vue-i18n/*'],
              message: 'The annotation engine is framework-free.',
            },
            {
              group: ['@tauri-apps/*'],
              message: 'The annotation engine must not depend on Tauri.',
            },
          ],
        },
      ],
    },
  },
  prettier,
);
