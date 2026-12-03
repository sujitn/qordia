// @ts-check
// TypeScript rules from docs/ENGINEERING_STANDARDS.md, section 4.
import js from '@eslint/js';
import { defineConfig } from 'eslint/config';
import globals from 'globals';
import tseslint from 'typescript-eslint';

import noRecursion from './tools/eslint-rules/no-recursion.js';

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
      'no-restricted-imports': [
        'error',
        {
          patterns: [
            { group: ['@tauri-apps/*'], message: 'Only @qordia/protocol may talk to Tauri.' },
          ],
        },
      ],
    },
  },
  {
    files: ['packages/protocol/**'],
    rules: { 'no-restricted-imports': 'off' },
  },
  {
    files: ['*.{js,ts}', 'tools/**'],
    languageOptions: { globals: { ...globals.node } },
  },
);
