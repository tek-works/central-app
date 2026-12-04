import js from '@eslint/js'
import reactHooks from 'eslint-plugin-react-hooks'
import globals from 'globals'
import tseslint from 'typescript-eslint'

const noNetwork = 'No network in the webview: HTTP goes through Rust.'

export default tseslint.config(
    { ignores: ['dist', 'node_modules', 'src-tauri', 'scripts'] },
    {
        files: ['src/**/*.{ts,tsx}'],
        extends: [js.configs.recommended, ...tseslint.configs.recommendedTypeChecked],
        languageOptions: {
            globals: globals.browser,
            parserOptions: {
                project: ['./tsconfig.json'],
                tsconfigRootDir: import.meta.dirname,
            },
        },
        plugins: { 'react-hooks': reactHooks },
        rules: {
            ...reactHooks.configs.recommended.rules,
            '@typescript-eslint/no-explicit-any': 'error',
            '@typescript-eslint/no-floating-promises': 'error',
            '@typescript-eslint/no-misused-promises': [
                'error',
                { checksVoidReturn: { attributes: false } },
            ],
            '@typescript-eslint/no-unused-vars': [
                'error',
                { argsIgnorePattern: '^_', varsIgnorePattern: '^_' },
            ],
            'no-restricted-globals': [
                'error',
                { name: 'fetch', message: noNetwork },
                { name: 'XMLHttpRequest', message: noNetwork },
                { name: 'WebSocket', message: noNetwork },
            ],
            'no-restricted-properties': [
                'error',
                { object: 'window', property: 'fetch', message: noNetwork },
            ],
            'no-restricted-syntax': [
                'error',
                {
                    selector: 'JSXOpeningElement[name.name="select"]',
                    message: 'No native <select>: use the controls in components/ui.',
                },
            ],
            'no-restricted-imports': [
                'error',
                {
                    paths: [
                        {
                            name: '@tauri-apps/api/core',
                            message: 'Use ~/lib/ipc, which parses every response.',
                        },
                    ],
                },
            ],
        },
    },
    {
        // The IPC layer is the one place `invoke` is allowed.
        files: ['src/lib/ipc/index.ts'],
        rules: { 'no-restricted-imports': 'off' },
    }
)
