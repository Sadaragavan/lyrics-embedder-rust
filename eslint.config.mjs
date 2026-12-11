import js from '@eslint/js';
import { defineConfig, globalIgnores } from 'eslint/config';
import reactHooks from 'eslint-plugin-react-hooks';
import tseslint from 'typescript-eslint';

export default defineConfig([
  globalIgnores([
    'node_modules/**',
    'dist/**',
    'src-tauri/**',
    'coverage/**',
    'test-results/**',
    'playwright-report/**',
  ]),
  js.configs.recommended,
  ...tseslint.configs.recommended,
  {
    files: ['src/renderer/**/*.{ts,tsx}'],
    ...reactHooks.configs['recommended-latest'],
  },
  {
    files: ['src/renderer/**/*.tsx'],
    rules: {
      'no-restricted-syntax': [
        'error',
        {
          selector:
            'Literal[value=/(#[0-9a-fA-F]{3,8}\\b|\\b(?:rgb|rgba|hsl|hsla)\\s*\\()/i]',
          message:
            'Color literals are forbidden in renderer .tsx files; use CSS tokens from src/renderer/src/styles/theme.css.',
        },
        {
          selector:
            'TemplateElement[value.raw=/(#[0-9a-fA-F]{3,8}\\b|\\b(?:rgb|rgba|hsl|hsla)\\s*\\()/i]',
          message:
            'Color literals are forbidden in renderer .tsx templates; use CSS tokens from src/renderer/src/styles/theme.css.',
        },
      ],
    },
  },
]);
