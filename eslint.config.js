// @ts-check
// TypeScript rules from docs/ENGINEERING_STANDARDS.md, section 4.
import js from '@eslint/js';
import { defineConfig } from 'eslint/config';
import globals from 'globals';
import tseslint from 'typescript-eslint';

import noRecursion from './tools/eslint-rules/no-recursion.js';

/**
 * What FDC3 3.0 removed, and what to use instead. TypeScript catches the calls it changed, such as
 * `open('Chart')`.
 */
const REMOVED_FROM_FDC3 = {
  getSystemChannels: 'getUserChannels()',
  joinChannel: 'joinUserChannel()',
  onAddContextListener: "addEventListener('addContextListener', …)",
  onUnsubscribe: "addEventListener('unsubscribe', …)",
  onDisconnect: "addEventListener('disconnect', …)",
};

const ONLY_PROTOCOL_TALKS_TO_TAURI = {
  group: ['@tauri-apps/*'],
  message: 'Only @qordia/protocol may talk to Tauri.',
};

export default defineConfig(
  {
    ignores: [
      '**/node_modules/**',
      '**/dist/**',
      '**/generated/**',
      'packages/testing/wasm/**',
      'target/**',
      'coverage/**',
      'docs/api/**',
      'apps/shell/src-tauri/**',
    ],
  },
  js.configs.recommended,
  tseslint.configs.strictTypeChecked,
  {
    languageOptions: {
      parserOptions: { projectService: true, tsconfigRootDir: import.meta.dirname },
      globals: { ...globals.browser },
    },
    plugins: { qordia: { rules: { 'no-recursion': noRecursion } } },
    rules: {
      '@typescript-eslint/no-explicit-any': 'error',
      '@typescript-eslint/no-floating-promises': 'error',
      'max-lines-per-function': ['error', { max: 60, skipBlankLines: true, skipComments: true }],
      'max-params': ['error', 7],
      complexity: ['error', 10],
      'max-depth': ['error', 4],
      'qordia/no-recursion': 'error',
      'no-restricted-properties': [
        'error',
        ...Object.entries(REMOVED_FROM_FDC3).map(([property, instead]) => ({
          property,
          message: `FDC3 3.0 removed it. Use ${instead}.`,
        })),
      ],
      'no-restricted-imports': ['error', { patterns: [ONLY_PROTOCOL_TALKS_TO_TAURI] }],
    },
  },
  {
    files: ['packages/protocol/**'],
    rules: { 'no-restricted-imports': 'off' },
  },
  {
    // Qordia's own modules use only what a third party's can, as does the example module.
    files: ['modules/**', 'examples/modules/**'],
    rules: {
      'no-restricted-imports': [
        'error',
        {
          patterns: [
            ONLY_PROTOCOL_TALKS_TO_TAURI,
            {
              group: ['@qordia/*/**', '../../**'],
              message: "A module imports only Qordia packages' public entries, as any module can.",
            },
          ],
        },
      ],
    },
  },
  {
    // The example apps in plain JavaScript, as a page loads them.
    files: ['examples/**/*.js'],
    extends: [tseslint.configs.disableTypeChecked],
  },
  {
    // Scripts, and the packages of storage services, which run on Node.js.
    files: ['*.{js,ts}', 'tools/**', 'packages/storage-*/**'],
    languageOptions: { globals: { ...globals.node } },
  },
);
